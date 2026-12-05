use crate::locale::{localized, tr};
use cpui::{Font, IconName, Response, Side, Ui};

use crate::library_actions::{self, Actions, Command, Event, Item};
use crate::picker::Picker;
use crate::theme::{file_icon, icon_action};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

pub const SIDEBAR_WIDTH: f32 = 244.0;
const MAX_RECENT: usize = 30;

#[derive(Clone, Deserialize, Serialize)]
struct Recent {
    path: PathBuf,
    folder: bool,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct LibraryState {
    folder: Option<PathBuf>,
    recent: Vec<Recent>,
}

impl LibraryState {
    pub fn forget_folder(&mut self) {
        self.folder = None;
    }

    pub fn from_legacy(directory: &Path, folder: Option<PathBuf>) -> Self {
        let mut state = fs::File::open(directory.join("recent.json"))
            .ok()
            .and_then(|file| Self::read_legacy(file.take(1024 * 1024)).ok())
            .unwrap_or_default();
        state.folder = folder.filter(|path| path.is_absolute());
        state
    }

    fn read_legacy(source: impl Read) -> serde_json::Result<Self> {
        Ok(Self {
            folder: None,
            recent: serde_json::from_reader(source)?,
        })
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    Folder,
    #[default]
    Recent,
}

#[derive(Default)]
pub struct Library {
    state: LibraryState,
    mode: Mode,
    path_input: String,
    directory: Option<Directory>,
    pending: Option<Scan>,
    filter: String,
    filter_visible: bool,
    breadcrumb: Option<BreadcrumbDirectory>,
    filtered: Vec<usize>,
    error: String,
    opening_file: Option<PathBuf>,
    list_revision: u64,
    actions: Actions,
    pub sidebar_requested: bool,
}

struct Directory {
    path: PathBuf,
    entries: Vec<Child>,
}

struct Child {
    name: OsString,
    folder: bool,
}

struct Scan {
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<Directory, String>>,
    remember: bool,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

enum Action {
    Pick,
    Browse(PathBuf, bool),
    Open(PathBuf),
    Forget(usize),
    Clear,
    Manage(library_actions::Command, Item, PathBuf),
}

pub struct Sidebar {
    pub width: f32,
    pub visible: bool,
}

pub enum BreadcrumbAction {
    Open(PathBuf),
    Browse(PathBuf),
}

struct BreadcrumbDirectory {
    folder: PathBuf,
    scan: Option<Scan>,
    entries: Option<Directory>,
    error: String,
}

impl BreadcrumbDirectory {
    fn new(ui: &Ui<'_>, folder: PathBuf) -> Self {
        let scan = start_scan(ui, folder.clone(), false);
        Self {
            folder,
            scan: Some(scan),
            entries: None,
            error: String::new(),
        }
    }

    fn show(&mut self, ui: &mut Ui<'_>, active: Option<&Path>) -> Option<BreadcrumbAction> {
        if let Some(scan) = &self.scan {
            match scan.result.try_recv() {
                Ok(result) => {
                    self.scan = None;
                    match result {
                        Ok(directory) => self.entries = Some(directory),
                        Err(error) => self.error = error,
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.scan = None;
                    self.error = tr("文件夹读取中断。").into();
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let parent = self.folder.parent();
        let (up, browse) = ui.row().w_fill().gap(4).children(|ui| {
            let up = icon_action(ui, IconName::ArrowUp, tr("上一级"), parent.is_some()).clicked();
            let label = ui
                .text(display_path(&self.folder))
                .text_sm()
                .muted()
                .truncate()
                .w_fill()
                .response();
            if label.hovered() {
                ui.tooltip(&label, display_path(&self.folder));
            }
            let browse = icon_action(
                ui,
                IconName::FolderOpen,
                tr("在文件栏中打开此文件夹"),
                self.entries.is_some(),
            )
            .clicked();
            (up, browse)
        });
        if up {
            if let Some(parent) = parent {
                *self = Self::new(ui, parent.to_owned());
                ui.request_repaint();
                return None;
            }
        }
        if browse {
            ui.close_popover();
            return Some(BreadcrumbAction::Browse(self.folder.clone()));
        }
        if self.scan.is_some() {
            ui.text(tr("正在读取文件夹…")).text_sm().muted();
        } else if !self.error.is_empty() {
            ui.text(&self.error).w_fill().text_sm().muted();
        }
        let directory = self.entries.as_ref()?;
        if directory.entries.is_empty() {
            ui.text(tr("空文件夹")).text_sm().muted();
            return None;
        }
        let mut clicked = None;
        let max_height = (ui.window_size().1 - 140.0).clamp(96.0, 440.0);
        let height = (directory.entries.len() as f32 * 28.0).min(max_height);
        ui.key(&directory.path, |ui| {
            ui.list(directory.entries.len())
                .row_height(28)
                .h(height)
                .show(|ui, index| {
                    let child = &directory.entries[index];
                    let path = directory.path.join(&child.name);
                    let current = active.is_some_and(|active| same_path(&path, active));
                    if entry_button(ui, &path, child.folder, current).clicked() {
                        clicked = Some((path, child.folder));
                    }
                });
        });
        match clicked {
            Some((path, true)) => {
                *self = Self::new(ui, path);
                ui.request_repaint();
                None
            }
            Some((path, false)) => {
                ui.close_popover();
                Some(BreadcrumbAction::Open(path))
            }
            None => None,
        }
    }
}

impl Library {
    pub fn breadcrumbs(
        &mut self,
        ui: &mut Ui<'_>,
        active: Option<&Path>,
    ) -> Option<BreadcrumbAction> {
        let folder = active
            .and_then(Path::parent)
            .filter(|path| !path.as_os_str().is_empty())
            .or_else(|| self.folder());
        let folder = folder.map(Path::to_owned);
        let Some(folder) = folder else {
            self.breadcrumb = None;
            return None;
        };
        let action = ui.row().gap(1).children(|ui| {
            let dir = crumb(ui, &folder, 106.0);
            let mut action = self.crumb_menu(ui, &dir, &folder, active);
            if let Some(path) = active {
                let muted = ui.theme().muted_foreground;
                ui.icon(IconName::ChevronRight).size(12).text_color(muted);
                let file = crumb(ui, path, 180.0);
                action = self.crumb_menu(ui, &file, &folder, active).or(action);
            }
            action
        });
        action
    }

    fn crumb_menu(
        &mut self,
        ui: &mut Ui<'_>,
        trigger: &Response,
        folder: &Path,
        active: Option<&Path>,
    ) -> Option<BreadcrumbAction> {
        ui.popover(trigger)
            .side(Side::Top)
            .w(308)
            .children(|ui| {
                if trigger.clicked() || self.breadcrumb.is_none() {
                    self.breadcrumb = Some(BreadcrumbDirectory::new(ui, folder.to_owned()));
                }
                self.breadcrumb
                    .as_mut()
                    .and_then(|menu| menu.show(ui, active))
            })
            .flatten()
    }

    pub fn restore(&mut self, mut state: LibraryState) {
        let mut recent = Vec::<Recent>::new();
        for item in state.recent.drain(..) {
            if item.path.is_absolute()
                && item.path.to_str().is_some()
                && !recent
                    .iter()
                    .any(|entry| same_path(&entry.path, &item.path))
            {
                recent.push(item);
            }
            if recent.len() == MAX_RECENT {
                break;
            }
        }
        state.recent = recent;
        if let Some(path) = &state.folder {
            self.path_input = display_path(path).to_string();
            self.mode = Mode::Folder;
        }
        self.state = state;
    }

    pub fn snapshot(&self) -> LibraryState {
        self.state.clone()
    }

    pub fn remember_file(&mut self, path: &Path) {
        self.remember(path, false);
    }

    fn remember(&mut self, path: &Path, folder: bool) {
        if !path.is_absolute() || path.to_str().is_none() {
            return;
        }
        self.state
            .recent
            .retain(|item| !same_path(&item.path, path));
        self.state.recent.insert(
            0,
            Recent {
                path: path.to_owned(),
                folder,
            },
        );
        self.state.recent.truncate(MAX_RECENT);
        self.list_revision = self.list_revision.wrapping_add(1);
    }

    pub fn browse_folder(&mut self, ui: &mut Ui<'_>, path: PathBuf) {
        self.sidebar_requested = true;
        self.load(ui, path, true);
    }

    pub fn open_failed(&mut self, _ui: &mut Ui<'_>, path: &Path, error: &str) {
        if self.opening_file.as_deref() == Some(path) {
            self.opening_file = None;
            self.error = error.to_owned();
            self.sidebar_requested = true;
        }
    }

    pub fn open_succeeded(&mut self, path: &Path) {
        if self.opening_file.as_deref() == Some(path) {
            self.opening_file = None;
        }
    }

    pub fn folder(&self) -> Option<&Path> {
        self.directory
            .as_ref()
            .map(|dir| dir.path.as_path())
            .or(self.state.folder.as_deref())
    }

    fn load(&mut self, ui: &mut Ui<'_>, path: PathBuf, remember: bool) {
        self.mode = Mode::Folder;
        self.path_input = display_path(&path).to_string();
        self.error.clear();
        self.pending = Some(start_scan(ui, path, remember));
        ui.request_repaint();
    }

    fn poll(&mut self) {
        let Some(pending) = &self.pending else {
            return;
        };
        let result = match pending.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(tr("文件夹读取中断。").into()),
        };
        let remember = pending.remember;
        self.pending = None;
        match result {
            Ok(directory) => {
                self.path_input = display_path(&directory.path).to_string();
                self.state.folder = directory
                    .path
                    .to_str()
                    .is_some()
                    .then(|| directory.path.clone());
                if remember {
                    self.remember(&directory.path, true);
                }
                self.directory = Some(directory);
                self.filter.clear();
                self.filtered.clear();
                self.list_revision = self.list_revision.wrapping_add(1);
            }
            Err(error) => self.error = error,
        }
    }

    pub fn show_sidebar(
        &mut self,
        ui: &mut Ui<'_>,
        active: Option<&Path>,
        sidebar: Sidebar,
        picker: &mut Picker,
        protected: impl Fn(&Path) -> bool,
    ) -> Option<PathBuf> {
        self.poll();
        if !sidebar.visible {
            self.actions.cancel_dialogs(ui);
        }
        if sidebar.width <= 0. && !self.actions.busy() {
            return None;
        }
        if self.mode == Mode::Folder
            && self.directory.is_none()
            && self.pending.is_none()
            && self.error.is_empty()
        {
            if let Some(path) = self.state.folder.clone() {
                self.load(ui, path, false);
            }
        }
        let theme = ui.theme();
        let panel = SIDEBAR_WIDTH + 1.;
        let action = ui
            .stack()
            .w(sidebar.width)
            .h_fill()
            .overflow_hidden()
            .children(|ui| {
                ui.row()
                    .w(panel)
                    .h_fill()
                    .justify_self_start()
                    .offset(sidebar.width - panel, 0.)
                    .disabled(!sidebar.visible)
                    .children(|ui| {
                        let action = ui
                            .column()
                            .w(SIDEBAR_WIDTH)
                            .h_fill()
                            .p(10)
                            .gap(8)
                            .bg(theme.muted)
                            .children(|ui| {
                                let event = self.actions.show(ui);
                                if let Some(event) = event {
                                    match &event {
                                        Event::Renamed(from, to) => {
                                            for item in &mut self.state.recent {
                                                if let Ok(relative) = item.path.strip_prefix(from) {
                                                    item.path = if relative.as_os_str().is_empty() {
                                                        to.clone()
                                                    } else {
                                                        to.join(relative)
                                                    };
                                                }
                                            }
                                        }
                                        Event::Trashed(path) => {
                                            self.state
                                                .recent
                                                .retain(|item| !item.path.starts_with(path));
                                        }
                                        _ => {}
                                    }
                                    if let Some(path) =
                                        self.directory.as_ref().map(|dir| dir.path.clone())
                                    {
                                        if self.mode == Mode::Folder && self.pending.is_none() {
                                            self.load(ui, path, false);
                                        }
                                    }
                                    if let Event::Created(path) = event {
                                        return Some(Action::Open(path));
                                    }
                                }
                                if sidebar.width > 0. {
                                    self.panel(ui, active, &protected)
                                } else {
                                    None
                                }
                            });
                        ui.row().w(1).h_fill().bg(theme.border).children(|_| {});
                        action
                    })
            });
        if let Some(action) = action {
            match action {
                Action::Pick => picker.folder(ui, self.folder()),
                Action::Browse(path, remember) => self.load(ui, path, remember),
                Action::Open(path) => {
                    self.error.clear();
                    self.opening_file = Some(path.clone());
                    return Some(path);
                }
                Action::Forget(index) => {
                    self.state.recent.remove(index);
                    self.list_revision = self.list_revision.wrapping_add(1);
                }
                Action::Clear => {
                    self.state.recent.clear();
                    self.list_revision = self.list_revision.wrapping_add(1);
                }
                Action::Manage(command, item, root) => {
                    self.actions.perform(ui, command, item, &root)
                }
            }
            ui.request_repaint();
        }
        None
    }

    fn panel(
        &mut self,
        ui: &mut Ui<'_>,
        active: Option<&Path>,
        protected: &impl Fn(&Path) -> bool,
    ) -> Option<Action> {
        let theme = ui.theme();
        let (mode, pick, filter) = ui.row().w_fill().gap(3).children(|ui| {
            let mut mode = self.mode;
            for (value, icon, label) in [
                (Mode::Folder, IconName::Folders, tr("文件夹")),
                (Mode::Recent, IconName::History, tr("最近打开")),
            ] {
                if ui
                    .row()
                    .rounded(6)
                    .bg(if self.mode == value {
                        theme.secondary
                    } else {
                        theme.muted
                    })
                    .children(|ui| icon_action(ui, icon, label, true).clicked())
                {
                    mode = value;
                }
            }
            ui.spacer();
            let filter = self.mode == Mode::Folder
                && self.directory.is_some()
                && icon_action(ui, IconName::Search, tr("筛选此文件夹"), true).clicked();
            let pick = icon_action(
                ui,
                IconName::FolderOpen,
                tr("打开文件夹 (Ctrl+Shift+O)"),
                true,
            )
            .clicked();
            (mode, pick, filter)
        });
        if mode != self.mode {
            self.mode = mode;
            self.error.clear();
            ui.request_repaint();
        }
        if pick {
            return Some(Action::Pick);
        }
        if filter {
            self.filter_visible = !self.filter_visible;
            if !self.filter_visible {
                self.filter.clear();
                self.filtered.clear();
                self.list_revision = self.list_revision.wrapping_add(1);
            }
            ui.request_repaint();
        }
        match self.mode {
            Mode::Folder => self.folders(ui, active, protected),
            Mode::Recent => self.recents(ui, active, protected),
        }
    }

    fn folders(
        &mut self,
        ui: &mut Ui<'_>,
        active: Option<&Path>,
        protected: &impl Fn(&Path) -> bool,
    ) -> Option<Action> {
        let directory = self.directory.as_ref();
        let mut action = ui.row().w_fill().gap(6).children(|ui| {
            let input = ui
                .text_input(&mut self.path_input)
                .w_fill()
                .small()
                .placeholder(tr("文件夹路径"))
                .aria_label(tr("文件夹路径"))
                .response();
            if input.submitted() && !self.path_input.is_empty() {
                let path = PathBuf::from(&self.path_input);
                let path = match directory {
                    Some(dir) if path.is_relative() => dir.path.join(path),
                    _ => path,
                };
                Some(Action::Browse(path, true))
            } else {
                None
            }
        });
        if self.pending.is_some() {
            ui.text(tr("正在读取文件夹…")).muted();
            return action;
        }
        if !self.error.is_empty() {
            ui.text(&self.error).w_fill().text_sm().muted();
        }
        let Some(directory) = directory else {
            if self.error.is_empty() {
                ui.text(tr("选择文件夹，或输入路径。")).muted();
            }
            return action;
        };
        let parent = directory.path.parent();
        let (navigation, commands) = ui.row().w_fill().gap(3).children_with_response(|ui| {
            let up = icon_action(ui, IconName::ArrowUp, tr("上一级"), parent.is_some()).clicked();
            let refresh = icon_action(ui, IconName::Refresh, tr("刷新"), true).clicked();
            ui.spacer();
            let idle = !self.actions.busy();
            let new_file = icon_action(ui, IconName::FilePlus, tr("新建文件"), idle).clicked();
            let new_folder =
                icon_action(ui, IconName::FolderPlus, tr("新建文件夹"), idle).clicked();
            if up {
                parent.map(|path| Action::Browse(path.to_owned(), false))
            } else if refresh {
                Some(Action::Browse(directory.path.clone(), false))
            } else if new_file || new_folder {
                let root = directory.path.clone();
                let command = if new_file {
                    Command::NewFile
                } else {
                    Command::NewFolder
                };
                Some(Action::Manage(
                    command,
                    Item {
                        path: root.clone(),
                        folder: true,
                    },
                    root,
                ))
            } else {
                None
            }
        });
        if action.is_none() {
            action = navigation;
        }
        if let Some(command) =
            self.actions
                .menu(ui, &commands, false, false, &directory.path, protected)
        {
            let root = directory.path.clone();
            action = Some(Action::Manage(
                command,
                Item {
                    path: root.clone(),
                    folder: true,
                },
                root,
            ));
        }
        if self.filter_visible
            && ui
                .text_input(&mut self.filter)
                .small()
                .autofocus()
                .placeholder(tr("筛选此文件夹"))
                .clearable()
                .changed()
        {
            self.filtered.clear();
            if !self.filter.is_empty() {
                let query = self.filter.to_lowercase();
                self.filtered
                    .extend(
                        directory
                            .entries
                            .iter()
                            .enumerate()
                            .filter_map(|(index, child)| {
                                child
                                    .name
                                    .to_string_lossy()
                                    .to_lowercase()
                                    .contains(&query)
                                    .then_some(index)
                            }),
                    );
            }
            self.list_revision = self.list_revision.wrapping_add(1);
        }
        let unfiltered = self.filter.is_empty();
        let count = if unfiltered {
            directory.entries.len()
        } else {
            self.filtered.len()
        };
        if count == 0 {
            ui.text(if unfiltered {
                tr("空文件夹")
            } else {
                tr("没有匹配的项目")
            })
            .muted();
        }
        let ((row, menu), area) = ui.key(self.list_revision, |ui| {
            let mut selected = None;
            let mut menu = None;
            let (_, area) = ui.column().fill().children_with_response(|ui| {
                ui.list(count).row_height(30).fill().show(|ui, index| {
                    let index = if unfiltered {
                        index
                    } else {
                        self.filtered[index]
                    };
                    let child = &directory.entries[index];
                    let current = active.is_some_and(|path| {
                        path.parent() == Some(&directory.path)
                            && path.file_name() == Some(&child.name)
                    });
                    let path = directory.path.join(&child.name);
                    let response = entry_button(ui, &path, child.folder, current);
                    if response.clicked() {
                        selected = Some(index);
                    }
                    if let Some(command) = self
                        .actions
                        .menu(ui, &response, true, true, &path, protected)
                    {
                        menu = Some(Action::Manage(
                            command,
                            Item {
                                path,
                                folder: child.folder,
                            },
                            directory.path.clone(),
                        ));
                    }
                });
            });
            ((selected, menu), area)
        });
        let list_menu = self
            .actions
            .menu(ui, &area, false, false, &directory.path, protected)
            .map(|command| {
                Action::Manage(
                    command,
                    Item {
                        path: directory.path.clone(),
                        folder: true,
                    },
                    directory.path.clone(),
                )
            });
        action.or(menu).or(list_menu).or_else(|| {
            let child = &directory.entries[row?];
            let path = directory.path.join(&child.name);
            Some(if child.folder {
                Action::Browse(path, false)
            } else {
                Action::Open(path)
            })
        })
    }

    fn recents(
        &self,
        ui: &mut Ui<'_>,
        active: Option<&Path>,
        protected: &impl Fn(&Path) -> bool,
    ) -> Option<Action> {
        let recent = &self.state.recent;
        if !self.error.is_empty() {
            ui.text(&self.error).w_fill().text_sm().muted();
        }
        if recent.is_empty() {
            ui.text(tr("暂无打开记录")).muted();
            return None;
        }
        let clear = ui.row().w_fill().children(|ui| {
            ui.text(localized!("{} 项", "{} items", "{} 項", recent.len()))
                .text_sm()
                .muted();
            ui.spacer();
            icon_action(ui, IconName::Trash, tr("清空记录"), true).clicked()
        });
        let mut action = clear.then_some(Action::Clear);
        ui.key(self.list_revision, |ui| {
            ui.list(recent.len())
                .row_height(56)
                .fill()
                .show(|ui, index| {
                    let item = &recent[index];
                    let current = active.is_some_and(|path| same_path(path, &item.path));
                    let name = item
                        .path
                        .file_name()
                        .unwrap_or(item.path.as_os_str())
                        .to_string_lossy();
                    ui.row().w_fill().gap(4).children(|ui| {
                        ui.column().w_fill().children(|ui| {
                            let response = entry_button(ui, &item.path, item.folder, current);
                            if response.clicked() {
                                action = Some(if item.folder {
                                    Action::Browse(item.path.clone(), true)
                                } else {
                                    Action::Open(item.path.clone())
                                });
                            }
                            if response.hovered() {
                                ui.tooltip(&response, display_path(&item.path));
                            }
                            let root = self
                                .folder()
                                .unwrap_or_else(|| item.path.parent().unwrap_or(&item.path));
                            let relative = item.path.starts_with(root) && item.path != root;
                            if let Some(command) = self
                                .actions
                                .menu(ui, &response, true, relative, &item.path, protected)
                            {
                                action = Some(Action::Manage(
                                    command,
                                    Item {
                                        path: item.path.clone(),
                                        folder: item.folder,
                                    },
                                    root.to_owned(),
                                ));
                            }
                            let location = item.path.parent().unwrap_or(&item.path);
                            ui.row().w_fill().pl(30).children(|ui| {
                                ui.text(display_path(location))
                                    .w_fill()
                                    .truncate()
                                    .text_sm()
                                    .muted();
                            });
                        });
                        if ui
                            .button(tr("移除"))
                            .small()
                            .ghost()
                            .icon(IconName::Close)
                            .icon_only()
                            .tooltip(tr("移除打开记录"))
                            .aria_label(localized!(
                                "移除 {name} 的打开记录",
                                "Remove {name} from recent files",
                                "移除 {name} 的打開記錄"
                            ))
                            .clicked()
                        {
                            action = Some(Action::Forget(index));
                        }
                    });
                });
        });
        action
    }
}

fn crumb(ui: &mut Ui<'_>, path: &Path, max: f32) -> Response {
    let theme = ui.theme();
    let name = path_name(path);
    let width = (ui
        .font_system()
        .measure(Font::ui(theme.font_size_sm), &name)
        + 14.0)
        .min(max);
    ui.stack().w(width).h(26).children(|ui| {
        let hit = ui
            .button("")
            .small()
            .ghost()
            .w_fill()
            .aria_label(&*name)
            .response();
        ui.row().w_fill().h(26).px(7).children(|ui| {
            ui.text(&*name).text_sm().truncate().w_fill();
        });
        if hit.hovered() {
            ui.tooltip(&hit, display_path(path));
        }
        hit
    })
}

fn entry_button(ui: &mut Ui<'_>, path: &Path, folder: bool, current: bool) -> Response {
    let name = path_name(path);
    let theme = ui.theme();
    let mut row = ui.stack().w_fill().h(26).rounded(5);
    if current {
        row = row.bg(theme.selection);
    }
    row.children(|ui| {
        let button = ui
            .button("")
            .w_fill()
            .small()
            .ghost()
            .aria_label(&*name)
            .response();
        ui.row().w_fill().h(26).px(8).gap(7).children(|ui| {
            file_icon(ui, path, folder);
            let label = ui.text(&*name).w_fill().text_sm().truncate();
            if current {
                label.font_semibold();
                ui.icon(IconName::Check).size(13).text_color(theme.accent);
            }
        });
        button
    })
}

fn path_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .map_or_else(|| display_path(path), |name| name.to_string_lossy())
}

fn start_scan(ui: &Ui<'_>, path: PathBuf, remember: bool) -> Scan {
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let (tx, result) = mpsc::channel();
    let wake = ui.waker();
    std::thread::spawn(move || {
        let result = scan(&path, &worker_cancel).map_err(|error| {
            localized!(
                "无法读取文件夹 {} · {error}",
                "Could not read folder {} · {error}",
                "無法讀取資料夾 {} · {error}",
                display_path(&path)
            )
        });
        if !worker_cancel.load(Ordering::Relaxed) {
            let _ = tx.send(result);
            wake.wake();
        }
    });
    Scan {
        cancel,
        result,
        remember,
    }
}

fn scan(path: &Path, cancel: &AtomicBool) -> io::Result<Directory> {
    let path = path.canonicalize()?;
    let mut entries = Vec::new();
    for child in fs::read_dir(&path)? {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let child = child?;
        let Ok(mut kind) = child.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            let Ok(target) = fs::metadata(child.path()) else {
                continue;
            };
            kind = target.file_type();
        }
        if kind.is_dir() || kind.is_file() {
            entries.push(Child {
                name: child.file_name(),
                folder: kind.is_dir(),
            });
        }
    }
    entries.sort_unstable_by(|a, b| {
        b.folder.cmp(&a.folder).then_with(|| {
            a.name
                .as_encoded_bytes()
                .iter()
                .map(u8::to_ascii_lowercase)
                .cmp(b.name.as_encoded_bytes().iter().map(u8::to_ascii_lowercase))
                .then(a.name.cmp(&b.name))
        })
    });
    Ok(Directory { path, entries })
}

fn same_path(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        let key = |path: &Path| display_path(path).replace('/', "\\").to_lowercase();
        key(a) == key(b)
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

pub(crate) fn display_path(path: &Path) -> std::borrow::Cow<'_, str> {
    let shown = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(remote) = shown.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{remote}").into();
        }
        if let Some(local) = shown.strip_prefix(r"\\?\") {
            if local.as_bytes().get(1) == Some(&b':') {
                return local.to_owned().into();
            }
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_one_directory_level_and_keeps_folders_first() {
        let root = tempfile::tempdir().unwrap();
        let child = root.path().join("子目录");
        fs::create_dir(&child).unwrap();
        fs::write(child.join("子项.txt"), "内容").unwrap();
        fs::write(root.path().join("a.csv"), "头,内容").unwrap();
        fs::write(root.path().join("B.txt"), "内容").unwrap();
        let cancel = AtomicBool::new(false);
        let directory = scan(root.path(), &cancel).unwrap();
        assert_eq!(
            directory
                .entries
                .iter()
                .map(|e| (e.name.to_str().unwrap(), e.folder))
                .collect::<Vec<_>>(),
            [("子目录", true), ("a.csv", false), ("B.txt", false)]
        );
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(
            scan(root.path(), &cancel).err().unwrap().kind(),
            io::ErrorKind::Interrupted
        );
    }

    #[test]
    fn imports_the_legacy_schema_and_preserves_recent_history_order() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        let file = path.join("历史.txt");
        let content = serde_json::json!([
            {"path": path, "folder": true},
            {"path": file, "folder": false},
            {"path": file, "folder": false},
            {"path": "relative.txt", "folder": false}
        ]);
        let mut library = Library::default();
        library.restore(LibraryState::read_legacy(content.to_string().as_bytes()).unwrap());
        assert_eq!(library.state.recent.len(), 2);
        assert!(library.state.recent[0].folder);
        library.remember_file(&file);
        assert_eq!(library.state.recent[0].path, file);
        for i in 0..40 {
            library.remember_file(&path.join(format!("{i}.txt")));
        }
        assert_eq!(library.state.recent.len(), MAX_RECENT);
        let saved = serde_json::to_vec(&library.snapshot()).unwrap();
        let mut restarted = Library::default();
        restarted.restore(serde_json::from_slice(&saved).unwrap());
        assert_eq!(restarted.state.recent[0].path, path.join("39.txt"));
    }
}
