use cpui::{IconName, Ui};

use crate::library_actions::{self, Actions, Event, Item};
use crate::picker::Picker;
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

impl Library {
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
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let (tx, result) = mpsc::channel();
        let wake = ui.waker();
        std::thread::spawn(move || {
            let result = scan(&path, &worker_cancel)
                .map_err(|error| format!("无法读取文件夹 {} · {error}", display_path(&path)));
            if !worker_cancel.load(Ordering::Relaxed) {
                let _ = tx.send(result);
                wake.wake();
            }
        });
        self.pending = Some(Scan {
            cancel,
            result,
            remember,
        });
        ui.request_repaint();
    }

    fn poll(&mut self) {
        let Some(pending) = &self.pending else {
            return;
        };
        let result = match pending.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("文件夹读取中断。".into()),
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
        let mode = ui.row().w_fill().gap(6).children(|ui| {
            let changed = ui
                .tabs(
                    &mut self.mode,
                    &[(Mode::Folder, "文件夹"), (Mode::Recent, "最近打开")],
                )
                .line()
                .aria_label("文件栏视图")
                .changed();
            ui.spacer();
            let pick = ui
                .button("打开文件夹")
                .small()
                .ghost()
                .icon(IconName::FolderOpen)
                .icon_only()
                .tooltip("打开文件夹 (Ctrl+Shift+O)")
                .clicked();
            (changed, pick)
        });
        if mode.0 {
            self.error.clear();
            ui.request_repaint();
        }
        if mode.1 {
            return Some(Action::Pick);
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
                .placeholder("文件夹路径")
                .aria_label("文件夹路径")
                .response();
            let go = ui.button("前往").small().outline().clicked();
            if (input.submitted() || go) && !self.path_input.is_empty() {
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
            ui.text("正在读取文件夹…").muted();
            return action;
        }
        if !self.error.is_empty() {
            ui.text(&self.error).w_fill().text_sm().muted();
        }
        let Some(directory) = directory else {
            if self.error.is_empty() {
                ui.text("选择文件夹，或输入路径。").muted();
            }
            return action;
        };
        let parent = directory.path.parent();
        let (navigation, commands) = ui.row().w_fill().gap(6).children_with_response(|ui| {
            let up = ui
                .button("上一级")
                .small()
                .outline()
                .disabled(parent.is_none())
                .clicked();
            let refresh = ui.button("刷新").small().ghost().clicked();
            ui.text(format!("{} 项", directory.entries.len()))
                .text_sm()
                .muted();
            if up {
                parent.map(|path| Action::Browse(path.to_owned(), false))
            } else if refresh {
                Some(Action::Browse(directory.path.clone(), false))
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
        if ui
            .text_input(&mut self.filter)
            .placeholder("筛选此文件夹")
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
                "空文件夹"
            } else {
                "没有匹配的项目"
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
                    let response =
                        entry_button(ui, &child.name.to_string_lossy(), child.folder, current);
                    if response.clicked() {
                        selected = Some(index);
                    }
                    let path = directory.path.join(&child.name);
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
            ui.text("暂无打开记录").muted();
            return None;
        }
        let clear = ui.row().w_fill().children(|ui| {
            ui.text(format!("{} 项", recent.len())).text_sm().muted();
            ui.spacer();
            ui.button("清空记录").ghost().small().clicked()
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
                            let response = entry_button(ui, &name, item.folder, current);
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
                            .button("移除")
                            .small()
                            .ghost()
                            .aria_label(format!("移除 {name} 的打开记录"))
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

fn entry_button(ui: &mut Ui<'_>, name: &str, folder: bool, current: bool) -> cpui::Response {
    let icon = if folder {
        IconName::Folder
    } else {
        IconName::FileText
    };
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
            .aria_label(name)
            .response();
        ui.row().w_fill().h(26).px(8).gap(7).children(|ui| {
            ui.icon(icon).size(15).text_color(if current {
                theme.accent
            } else {
                theme.muted_foreground
            });
            let label = ui.text(name).w_fill().text_sm().truncate();
            if current {
                label.font_semibold();
            }
        });
        button
    })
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
