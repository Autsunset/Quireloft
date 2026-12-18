use crate::locale::{localized, tr};
use cpui::{CursorIcon, Font, IconName, Response, Side, Ui};

use crate::library_actions::{Actions, Command, Event, Item, MenuTarget};
use crate::picker::Picker;
use crate::theme::{file_icon, icon_action};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

const DEFAULT_SIDEBAR_WIDTH: f32 = 245.0;
const MIN_SIDEBAR_WIDTH: f32 = 190.0;
const SIDEBAR_DIVIDER_WIDTH: f32 = 6.0;
const MAX_RECENT: usize = 30;

#[derive(Clone, Deserialize, Serialize)]
struct Recent {
    path: PathBuf,
    folder: bool,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct LibraryState {
    folders: Vec<Folder>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    expanded: BTreeSet<PathBuf>,
    #[serde(skip_serializing)]
    folder: Option<PathBuf>,
    recent: Vec<Recent>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Folder {
    path: PathBuf,
    expanded: bool,
}

impl LibraryState {
    pub fn forget_folders(&mut self) {
        self.folders.clear();
        self.expanded.clear();
        self.folder = None;
    }

    pub fn from_legacy(directory: &Path, folder: Option<PathBuf>) -> Self {
        let mut state = fs::File::open(directory.join("recent.json"))
            .ok()
            .and_then(|file| Self::read_legacy(file.take(1024 * 1024)).ok())
            .unwrap_or_default();
        state.folders.extend(
            folder
                .filter(|path| path.is_absolute() && path.to_str().is_some())
                .map(|path| Folder {
                    path,
                    expanded: true,
                }),
        );
        state
    }

    fn read_legacy(source: impl Read) -> serde_json::Result<Self> {
        Ok(Self {
            recent: serde_json::from_reader(source)?,
            ..Self::default()
        })
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Folder,
    Recent,
}

#[derive(Default)]
pub struct Library {
    state: LibraryState,
    mode: Mode,
    listings: HashMap<PathBuf, Listing>,
    adding: VecDeque<(PathBuf, Scan)>,
    rows: Vec<FolderRow>,
    rows_changed: bool,
    filter: String,
    filter_visible: bool,
    breadcrumb: Option<BreadcrumbDirectory>,
    error: String,
    opening_file: Option<PathBuf>,
    list_revision: u64,
    actions: Actions,
    sidebar_width: Option<f32>,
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
}

impl Scan {
    fn poll(&self) -> Option<Result<Directory, String>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(tr("文件夹读取中断。").into())),
        }
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

enum Action {
    PickFile,
    PickFolder,
    AddFolder(PathBuf),
    ToggleRoot(usize),
    ToggleFolder(PathBuf),
    Open(PathBuf),
    Forget(usize),
    Clear,
    Manage(Command, Item, PathBuf),
}

#[derive(Default)]
struct Listing {
    directory: Option<Arc<Directory>>,
    pending: Option<Scan>,
    error: Option<String>,
}

enum FolderRow {
    Root(usize),
    Entry {
        root: usize,
        directory: Arc<Directory>,
        child: usize,
        depth: usize,
        branch: Arc<Path>,
    },
    Notice {
        text: String,
        depth: usize,
    },
}

struct FolderTree<'a> {
    root: usize,
    query: &'a str,
    ancestors: Vec<PathBuf>,
    rows: &'a mut Vec<FolderRow>,
    missing: &'a mut Vec<PathBuf>,
}

impl FolderTree<'_> {
    fn append(&mut self, library: &Library, path: &Path) {
        let depth = self.ancestors.len() + 1;
        let Some(listing) = library.listings.get(path) else {
            self.missing.push(path.to_owned());
            self.notice(tr("正在读取文件夹…"), depth);
            return;
        };
        if let Some(error) = &listing.error {
            self.notice(error, depth);
        }
        let Some(directory) = &listing.directory else {
            if listing.pending.is_some() {
                self.notice(tr("正在读取文件夹…"), depth);
            }
            return;
        };
        if self
            .ancestors
            .iter()
            .any(|parent| same_path(parent, &directory.path))
        {
            self.notice(tr("此链接指向上级文件夹"), depth);
            return;
        }
        if directory.entries.is_empty() {
            self.notice(tr("空文件夹"), depth);
            return;
        }
        self.ancestors.push(directory.path.clone());
        let branch: Arc<Path> = Arc::from(path);
        let start = self.rows.len();
        for (index, child) in directory.entries.iter().enumerate() {
            let subfolder = (child.folder && !library.state.expanded.is_empty())
                .then(|| path.join(&child.name))
                .filter(|path| library.state.expanded.contains(path));
            if self.query.is_empty()
                || subfolder.is_some()
                || child
                    .name
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(self.query)
            {
                self.rows.push(FolderRow::Entry {
                    root: self.root,
                    directory: Arc::clone(directory),
                    child: index,
                    depth,
                    branch: Arc::clone(&branch),
                });
                if let Some(subfolder) = subfolder {
                    self.append(library, &subfolder);
                }
            }
        }
        self.ancestors.pop();
        if self.rows.len() == start {
            self.notice(tr("没有匹配的项目"), depth);
        }
    }

    fn notice(&mut self, text: &str, depth: usize) {
        self.rows.push(FolderRow::Notice {
            text: text.to_owned(),
            depth,
        });
    }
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
        let scan = start_scan(ui, folder.clone());
        Self {
            folder,
            scan: Some(scan),
            entries: None,
            error: String::new(),
        }
    }

    fn show(&mut self, ui: &mut Ui<'_>, active: Option<&Path>) -> Option<BreadcrumbAction> {
        if let Some(result) = self.scan.as_ref().and_then(Scan::poll) {
            self.scan = None;
            match result {
                Ok(directory) => self.entries = Some(directory),
                Err(error) => self.error = error,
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
        state.folders.extend(state.folder.take().map(|path| Folder {
            path,
            expanded: true,
        }));
        let mut paths = HashSet::new();
        state.folders.retain(|folder| {
            folder.path.is_absolute()
                && folder.path.to_str().is_some()
                && paths.insert(path_key(&folder.path))
        });
        state.expanded.retain(|path| {
            state
                .folders
                .iter()
                .any(|folder| path.starts_with(&folder.path))
        });
        self.state = state;
        self.rows_changed = true;
    }

    pub fn snapshot(&self) -> LibraryState {
        let mut state = self.state.clone();
        state
            .folders
            .retain(|folder| folder.path.to_str().is_some());
        state.expanded.retain(|path| path.to_str().is_some());
        state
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
        self.mode = Mode::Folder;
        self.error.clear();
        if let Some(folder) = self
            .state
            .folders
            .iter_mut()
            .find(|folder| same_path(&folder.path, &path))
        {
            folder.expanded = true;
            let path = folder.path.clone();
            self.remember(&path, true);
            self.rows_changed = true;
        } else if !self
            .adding
            .iter()
            .any(|(pending, _)| same_path(pending, &path))
        {
            let scan = start_scan(ui, path.clone());
            self.adding.push_back((path, scan));
        }
        ui.request_repaint();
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
        self.state
            .folders
            .last()
            .map(|folder| folder.path.as_path())
    }

    fn load(&mut self, ui: &Ui<'_>, path: PathBuf) {
        let listing = self.listings.entry(path.clone()).or_default();
        listing.pending = Some(start_scan(ui, path));
        listing.error = None;
        self.rows_changed = true;
    }

    fn poll(&mut self) {
        while let Some(result) = self.adding.front().and_then(|(_, scan)| scan.poll()) {
            self.adding.pop_front();
            match result {
                Ok(directory) => {
                    let path = directory.path.clone();
                    if let Some(folder) = self
                        .state
                        .folders
                        .iter_mut()
                        .find(|folder| same_path(&folder.path, &path))
                    {
                        folder.expanded = true;
                        folder.path.clone_from(&path);
                    } else {
                        self.state.folders.push(Folder {
                            path: path.clone(),
                            expanded: true,
                        });
                    }
                    self.remember(&path, true);
                    self.listings.insert(
                        path,
                        Listing {
                            directory: Some(Arc::new(directory)),
                            ..Listing::default()
                        },
                    );
                    self.rows_changed = true;
                }
                Err(error) => self.error = error,
            }
        }
        for listing in self.listings.values_mut() {
            if let Some(result) = listing.pending.as_ref().and_then(Scan::poll) {
                listing.pending = None;
                match result {
                    Ok(directory) => listing.directory = Some(Arc::new(directory)),
                    Err(error) => {
                        listing.directory = None;
                        listing.error = Some(error);
                    }
                }
                self.rows_changed = true;
            }
        }
    }

    pub fn sidebar_width(&self, window_width: f32) -> f32 {
        Self::clamp_sidebar_width(
            self.sidebar_width.unwrap_or(DEFAULT_SIDEBAR_WIDTH),
            window_width,
        )
    }

    fn clamp_sidebar_width(width: f32, window_width: f32) -> f32 {
        width.clamp(
            MIN_SIDEBAR_WIDTH,
            (window_width / 2.).max(MIN_SIDEBAR_WIDTH),
        )
    }

    fn sidebar_divider(&mut self, ui: &mut Ui<'_>, panel_width: f32, enabled: bool) {
        let theme = ui.theme();
        let (_, divider) = ui
            .row()
            .w(SIDEBAR_DIVIDER_WIDTH)
            .h_fill()
            .justify_end()
            .bg(theme.muted)
            .hover(|style| style.bg(theme.muted.mix(theme.accent, 0.20)))
            .disabled(!enabled)
            .children_with_response(|ui| {
                ui.row().w(1).h_fill().bg(theme.border).children(|_| {});
            });
        if !enabled {
            return;
        }
        ui.grab(&divider);
        if divider.hovered() || divider.pressed() {
            ui.set_cursor(CursorIcon::ResizeHorizontal);
        }
        if let Some((x, _)) = ui.pointer().filter(|_| divider.pressed()) {
            let origin = ui.local("sidebar-resize-origin", || x - panel_width);
            let width = Self::clamp_sidebar_width(x - origin, ui.window_size().0);
            if width != panel_width {
                self.sidebar_width = Some(width);
                ui.request_repaint();
            }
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
        let theme = ui.theme();
        let panel = self.sidebar_width(ui.window_size().0);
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
                            .w(panel - SIDEBAR_DIVIDER_WIDTH)
                            .h_fill()
                            .p(10)
                            .gap(8)
                            .bg(theme.muted)
                            .children(|ui| {
                                let event = self.actions.show(ui);
                                if let Some(event) = event {
                                    self.file_changed(ui, &event);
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
                        self.sidebar_divider(ui, panel, sidebar.width >= panel - 0.5);
                        action
                    })
            });
        if let Some(action) = action {
            match action {
                Action::PickFile => picker.files(ui),
                Action::PickFolder => picker.folder(ui, self.folder()),
                Action::AddFolder(path) => self.browse_folder(ui, path),
                Action::ToggleRoot(index) => {
                    let root = &mut self.state.folders[index];
                    root.expanded = !root.expanded;
                    self.rows_changed = true;
                }
                Action::ToggleFolder(path) => {
                    if !self.state.expanded.remove(&path) {
                        self.state.expanded.insert(path);
                    }
                    self.rows_changed = true;
                }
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
                Action::Manage(Command::RefreshFolder, item, _) => {
                    for path in self
                        .listings
                        .keys()
                        .filter(|path| path.starts_with(&item.path))
                        .cloned()
                        .collect::<Vec<_>>()
                    {
                        self.load(ui, path);
                    }
                    if !self.listings.contains_key(&item.path) {
                        self.load(ui, item.path);
                    }
                }
                Action::Manage(Command::RemoveFolder, item, _) => {
                    self.state.folders.retain(|folder| folder.path != item.path);
                    self.prune_listings();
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
        let (mode, open, add, filter) = ui.row().w_fill().gap(3).children(|ui| {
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
                && !self.state.folders.is_empty()
                && icon_action(ui, IconName::Search, tr("筛选文件栏"), true).clicked();
            let open = icon_action(ui, IconName::FileOpen, tr("打开文件 (Ctrl+O)"), true).clicked();
            let add = icon_action(
                ui,
                IconName::FolderPlus,
                tr("添加文件夹 (Ctrl+Shift+O)"),
                true,
            )
            .clicked();
            (mode, open, add, filter)
        });
        if mode != self.mode {
            self.mode = mode;
            self.error.clear();
            ui.request_repaint();
        }
        if open {
            return Some(Action::PickFile);
        }
        if add {
            return Some(Action::PickFolder);
        }
        if filter {
            self.filter_visible = !self.filter_visible;
            if !self.filter_visible {
                self.filter.clear();
                self.rows_changed = true;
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
        if !self.adding.is_empty() {
            ui.text(tr("正在读取文件夹…")).text_sm().muted();
        }
        if !self.error.is_empty() {
            ui.text(&self.error).w_fill().text_sm().muted();
        }
        if self.state.folders.is_empty() {
            if self.adding.is_empty() && self.error.is_empty() {
                ui.text(tr("暂无文件夹")).text_sm().muted();
            }
            return None;
        }
        if self.filter_visible
            && ui
                .text_input(&mut self.filter)
                .small()
                .autofocus()
                .placeholder(tr("筛选文件栏"))
                .clearable()
                .changed()
        {
            self.rows_changed = true;
        }
        if self.rows_changed {
            self.rebuild_rows(ui);
        }
        let mut action = None;
        ui.key("folder-groups", |ui| {
            ui.list(self.rows.len())
                .row_height(29)
                .fill()
                .show(|ui, row| {
                    let action_in_row = match &self.rows[row] {
                        FolderRow::Root(root) => {
                            let folder = &self.state.folders[*root];
                            ui.key(&folder.path, |ui| {
                                let response = folder_header(ui, folder);
                                self.actions
                                    .menu(ui, &response, MenuTarget::Root, &folder.path, protected)
                                    .map(|command| {
                                        manage(command, folder.path.clone(), true, &folder.path)
                                    })
                                    .or_else(|| {
                                        response.clicked().then_some(Action::ToggleRoot(*root))
                                    })
                            })
                        }
                        FolderRow::Entry {
                            root,
                            directory,
                            child,
                            depth,
                            branch,
                        } => {
                            let child = &directory.entries[*child];
                            let path = branch.join(&child.name);
                            let disk_path = if branch.as_ref() == directory.path {
                                std::borrow::Cow::Borrowed(path.as_path())
                            } else {
                                std::borrow::Cow::Owned(directory.path.join(&child.name))
                            };
                            let current = active.is_some_and(|active| {
                                active.file_name() == Some(&child.name)
                                    && active.parent().is_some_and(|parent| {
                                        same_path(parent, branch)
                                            || same_path(parent, &directory.path)
                                    })
                            });
                            let expanded =
                                child.folder.then(|| self.state.expanded.contains(&path));
                            ui.key(&path, |ui| {
                                let response = file_row(
                                    ui,
                                    &path,
                                    child.folder,
                                    current,
                                    indent(*depth),
                                    expanded,
                                );
                                let root = &self.state.folders[*root].path;
                                self.actions
                                    .menu(
                                        ui,
                                        &response,
                                        MenuTarget::entry(Some(root), &disk_path),
                                        &disk_path,
                                        protected,
                                    )
                                    .map(|command| {
                                        manage(command, disk_path.to_path_buf(), child.folder, root)
                                    })
                                    .or_else(|| {
                                        response.clicked().then(|| {
                                            if child.folder {
                                                Action::ToggleFolder(path.clone())
                                            } else {
                                                Action::Open(disk_path.to_path_buf())
                                            }
                                        })
                                    })
                            })
                        }
                        FolderRow::Notice { text, depth } => {
                            ui.row()
                                .w_fill()
                                .h(26)
                                .pl(indent(*depth) + 8.0)
                                .children(|ui| {
                                    let notice = ui
                                        .text(text)
                                        .w_fill()
                                        .truncate()
                                        .text_sm()
                                        .muted()
                                        .response();
                                    if notice.hovered() {
                                        ui.tooltip(&notice, text);
                                    }
                                });
                            None
                        }
                    };
                    action = action_in_row.or(action.take());
                });
        });
        action
    }

    fn rebuild_rows(&mut self, ui: &Ui<'_>) {
        let mut rows = std::mem::take(&mut self.rows);
        rows.clear();
        let query = self.filter.trim().to_lowercase();
        let mut missing = Vec::new();
        for (index, folder) in self.state.folders.iter().enumerate() {
            rows.push(FolderRow::Root(index));
            if folder.expanded {
                let mut tree = FolderTree {
                    root: index,
                    query: &query,
                    ancestors: Vec::new(),
                    rows: &mut rows,
                    missing: &mut missing,
                };
                tree.append(self, &folder.path);
            }
        }
        for path in missing {
            if !self.listings.contains_key(&path) {
                self.load(ui, path);
            }
        }
        self.rows = rows;
        self.rows_changed = false;
    }

    fn prune_listings(&mut self) {
        let keep = |path: &Path| {
            self.state
                .folders
                .iter()
                .any(|folder| path.starts_with(&folder.path))
        };
        self.listings.retain(|path, _| keep(path));
        self.state.expanded.retain(|path| keep(path));
        self.rows_changed = true;
    }

    fn file_changed(&mut self, ui: &mut Ui<'_>, event: &Event) {
        let affected = match event {
            Event::Renamed(from, to) => {
                for path in self
                    .state
                    .folders
                    .iter_mut()
                    .map(|folder| &mut folder.path)
                    .chain(self.state.recent.iter_mut().map(|item| &mut item.path))
                {
                    if let Ok(relative) = path.strip_prefix(from) {
                        *path = if relative.as_os_str().is_empty() {
                            to.clone()
                        } else {
                            to.join(relative)
                        };
                    }
                }
                self.listings.retain(|path, _| !path.starts_with(from));
                self.state.expanded.retain(|path| !path.starts_with(from));
                vec![from.parent(), to.parent()]
            }
            Event::Trashed(path) => {
                self.state
                    .folders
                    .retain(|folder| !folder.path.starts_with(path));
                self.state
                    .recent
                    .retain(|item| !item.path.starts_with(path));
                self.listings
                    .retain(|listing, _| !listing.starts_with(path));
                self.state
                    .expanded
                    .retain(|folder| !folder.starts_with(path));
                vec![path.parent()]
            }
            Event::Created(path) => vec![path.parent()],
            Event::Refresh(path) => vec![Some(path.as_path())],
        };
        let reload: Vec<_> = self
            .listings
            .iter()
            .filter(|(path, listing)| {
                affected.iter().flatten().any(|parent| {
                    same_path(path, parent)
                        || listing
                            .directory
                            .as_ref()
                            .is_some_and(|dir| same_path(&dir.path, parent))
                })
            })
            .map(|(path, _)| path.clone())
            .collect();
        for path in reload {
            self.load(ui, path);
        }
        self.list_revision = self.list_revision.wrapping_add(1);
        self.rows_changed = true;
        ui.request_repaint();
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
                                    Action::AddFolder(item.path.clone())
                                } else {
                                    Action::Open(item.path.clone())
                                });
                            }
                            if response.hovered() {
                                ui.tooltip(&response, display_path(&item.path));
                            }
                            let root = self
                                .state
                                .folders
                                .iter()
                                .filter(|folder| item.path.starts_with(&folder.path))
                                .max_by_key(|folder| folder.path.as_os_str().len())
                                .map(|folder| folder.path.as_path());
                            if let Some(command) = self.actions.menu(
                                ui,
                                &response,
                                MenuTarget::entry(root, &item.path),
                                &item.path,
                                protected,
                            ) {
                                action = Some(Action::Manage(
                                    command,
                                    Item {
                                        path: item.path.clone(),
                                        folder: item.folder,
                                    },
                                    root.unwrap_or_else(|| {
                                        item.path.parent().unwrap_or(&item.path)
                                    })
                                    .to_owned(),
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
    file_row(ui, path, folder, current, 0., None)
}

fn file_row(
    ui: &mut Ui<'_>,
    path: &Path,
    folder: bool,
    current: bool,
    indent: f32,
    expanded: Option<bool>,
) -> Response {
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
        ui.row()
            .w_fill()
            .h(26)
            .pl(8.0 + indent)
            .pr(8)
            .gap(7)
            .children(|ui| {
                file_icon(ui, path, folder);
                let label = ui.text(&*name).w_fill().text_sm().truncate();
                if current {
                    label.font_semibold();
                } else {
                    label.response();
                }
                if let Some(expanded) = expanded {
                    chevron(ui, expanded);
                } else if current {
                    ui.icon(IconName::Check).size(13).text_color(theme.accent);
                }
            });
        button
    })
}

fn folder_header(ui: &mut Ui<'_>, folder: &Folder) -> Response {
    let theme = ui.theme();
    let name = path_name(&folder.path);
    let response = ui
        .stack()
        .w_fill()
        .h(26)
        .rounded(5)
        .bg(theme.secondary)
        .children(|ui| {
            let hit = ui
                .button("")
                .small()
                .ghost()
                .w_fill()
                .aria_label(&*name)
                .response();
            ui.row().w_fill().h(26).px(8).gap(7).children(|ui| {
                file_icon(ui, &folder.path, true);
                ui.text(&*name)
                    .w_fill()
                    .text_sm()
                    .font_semibold()
                    .truncate();
                chevron(ui, folder.expanded);
            });
            hit
        });
    if response.hovered() {
        ui.tooltip(&response, display_path(&folder.path));
    }
    response
}

fn chevron(ui: &mut Ui<'_>, expanded: bool) {
    let color = ui.theme().muted_foreground;
    let icon = if expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    ui.icon(icon).size(12).text_color(color);
}

fn indent(depth: usize) -> f32 {
    depth.min(10) as f32 * 12.
}

fn manage(command: Command, path: PathBuf, folder: bool, root: &Path) -> Action {
    Action::Manage(command, Item { path, folder }, root.to_owned())
}

fn path_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .map_or_else(|| display_path(path), |name| name.to_string_lossy())
}

fn start_scan(ui: &Ui<'_>, path: PathBuf) -> Scan {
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
    Scan { cancel, result }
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
    a == b || cfg!(windows) && path_key(a) == path_key(b)
}

fn path_key(path: &Path) -> PathBuf {
    #[cfg(windows)]
    return PathBuf::from(display_path(path).replace('/', "\\").to_lowercase());
    #[cfg(not(windows))]
    path.to_owned()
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
