use crate::files;
use crate::locale::{localized, tr};
use cpui::{Key, Response, Ui};
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const NAME_DIALOG: &str = "library-name";
const TRASH_DIALOG: &str = "library-trash";

#[derive(Clone, Copy)]
pub enum Command {
    NewFile,
    NewFolder,
    NewWindow,
    DefaultApp,
    Reveal,
    Cut,
    Copy,
    Paste,
    Path,
    Relative,
    Name,
    Rename,
    Trash,
    RefreshFolder,
    RemoveFolder,
}

#[derive(Clone, Copy)]
pub enum MenuTarget {
    Root,
    Entry { relative: bool },
}

impl MenuTarget {
    pub fn entry(relative_to: Option<&Path>, path: &Path) -> Self {
        Self::Entry {
            relative: relative_to.is_some_and(|root| path.starts_with(root) && path != root),
        }
    }
}

pub struct Item {
    pub path: PathBuf,
    pub folder: bool,
}

pub enum Event {
    Refresh(PathBuf),
    Created(PathBuf),
    Renamed(PathBuf, PathBuf),
    Trashed(PathBuf),
}

struct Clipboard {
    path: PathBuf,
    cut: bool,
}

enum Named {
    File(PathBuf),
    Folder(PathBuf),
    Rename(PathBuf),
}

#[derive(Default)]
pub struct Actions {
    clipboard: Option<Clipboard>,
    name: Option<(Named, String)>,
    trash: Option<PathBuf>,
    working: Option<Receiver<io::Result<Event>>>,
    error: String,
}

impl Actions {
    pub fn menu(
        &self,
        ui: &mut Ui<'_>,
        trigger: &Response,
        target: MenuTarget,
        path: &Path,
        protected: &impl Fn(&Path) -> bool,
    ) -> Option<Command> {
        let item = matches!(target, MenuTarget::Entry { .. });
        let mut picked = None;
        ui.context_menu(trigger).children(|ui| {
            let protected_item = item && protected(path);
            let paste = self
                .clipboard
                .as_ref()
                .is_some_and(|clip| !clip.cut || !protected(&clip.path));
            let mut group = |ui: &mut Ui<'_>, options: &[(Command, &str, bool)]| {
                for &(command, label, enabled) in options {
                    if ui.menu_item(label).disabled(!enabled).clicked() {
                        picked = Some(command);
                    }
                }
            };
            let idle = self.working.is_none();
            group(
                ui,
                &[
                    (Command::NewFile, tr("新建文件…"), idle),
                    (Command::NewFolder, tr("新建文件夹…"), idle),
                ],
            );
            ui.menu_separator();
            if item {
                group(
                    ui,
                    &[
                        (Command::NewWindow, tr("在新窗口中打开"), true),
                        (Command::DefaultApp, tr("用默认应用打开"), true),
                    ],
                );
            }
            group(ui, &[(Command::Reveal, tr("在文件管理器中显示"), true)]);
            ui.menu_separator();
            if item {
                group(
                    ui,
                    &[
                        (Command::Cut, tr("剪切"), idle && !protected_item),
                        (Command::Copy, tr("复制"), idle),
                    ],
                );
            }
            group(ui, &[(Command::Paste, tr("粘贴"), idle && paste)]);
            ui.menu_separator();
            group(ui, &[(Command::Path, tr("复制路径"), true)]);
            if item {
                if matches!(target, MenuTarget::Entry { relative: true }) {
                    group(ui, &[(Command::Relative, tr("复制相对路径"), true)]);
                }
                group(ui, &[(Command::Name, tr("复制文件名"), true)]);
                ui.menu_separator();
                group(
                    ui,
                    &[
                        (Command::Rename, tr("重命名…"), idle && !protected_item),
                        (Command::Trash, tr("移到回收站…"), idle && !protected_item),
                    ],
                );
            } else {
                ui.menu_separator();
                group(
                    ui,
                    &[
                        (Command::RefreshFolder, tr("刷新"), true),
                        (Command::RemoveFolder, tr("从文件栏移除文件夹"), true),
                    ],
                );
            }
        });
        if item && self.working.is_none() {
            let keyboard = if ui.key_pressed_on(trigger, Key::F2) {
                Some(Command::Rename)
            } else if ui.key_pressed_on(trigger, Key::Delete) {
                Some(Command::Trash)
            } else {
                None
            };
            if keyboard.is_some() && !protected(path) {
                picked = keyboard;
            }
        }
        picked
    }

    pub fn perform(&mut self, ui: &mut Ui<'_>, command: Command, item: Item, root: &Path) {
        let Item { path, folder } = item;
        let directory = if folder {
            path.clone()
        } else {
            path.parent().unwrap_or(root).to_owned()
        };
        let name = path.file_name().unwrap_or(path.as_os_str());
        self.error.clear();
        let result = match command {
            Command::NewFile | Command::NewFolder | Command::Rename => {
                self.name = Some(match command {
                    Command::NewFile => (Named::File(directory), String::new()),
                    Command::NewFolder => (Named::Folder(directory), String::new()),
                    _ => (
                        Named::Rename(path.clone()),
                        name.to_string_lossy().into_owned(),
                    ),
                });
                ui.open_dialog(NAME_DIALOG);
                Ok(())
            }
            Command::Trash => {
                self.trash = Some(path);
                ui.open_dialog(TRASH_DIALOG);
                Ok(())
            }
            Command::Cut | Command::Copy => {
                self.clipboard = Some(Clipboard {
                    path,
                    cut: matches!(command, Command::Cut),
                });
                Ok(())
            }
            Command::Paste => {
                if let Some(clip) = &self.clipboard {
                    let path = clip.path.clone();
                    let cut = clip.cut;
                    let target = directory.join(path.file_name().unwrap_or(path.as_os_str()));
                    self.start(ui, move || {
                        if cut {
                            move_new(&path, &target)?;
                            Ok(Event::Renamed(path, target))
                        } else {
                            copy_new(&path, &target)?;
                            Ok(Event::Refresh(directory))
                        }
                    });
                }
                Ok(())
            }
            Command::Name => {
                ui.copy_text(name.to_string_lossy().into_owned());
                Ok(())
            }
            Command::Path | Command::Relative => {
                let path = if matches!(command, Command::Relative) {
                    path.strip_prefix(root).unwrap_or(&path)
                } else {
                    &path
                };
                ui.copy_text(crate::library::display_path(path).to_string());
                Ok(())
            }
            Command::NewWindow => crate::launch::open_window(&path),
            Command::DefaultApp => crate::launch::open_external(path.as_os_str()),
            Command::Reveal => reveal(&path),
            Command::RefreshFolder | Command::RemoveFolder => unreachable!("sidebar commands"),
        };
        if let Err(error) = result {
            self.error = error.to_string();
        }
        ui.request_repaint();
    }

    pub fn show(&mut self, ui: &mut Ui<'_>) -> Option<Event> {
        let result = self
            .working
            .as_ref()
            .and_then(|worker| match worker.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err(io::Error::other(tr("文件操作已中断。"))))
                }
            });
        let mut event = None;
        if let Some(result) = result {
            self.working = None;
            match result {
                Ok(done) => {
                    self.error.clear();
                    if let Event::Renamed(old, _) | Event::Trashed(old) = &done {
                        if self
                            .clipboard
                            .as_ref()
                            .is_some_and(|clip| clip.path == *old)
                        {
                            self.clipboard = None;
                        }
                    }
                    event = Some(done);
                }
                Err(error) => {
                    self.error = localized!(
                        "文件操作失败 · {error}",
                        "File operation failed · {error}",
                        "文件操作失敗 · {error}"
                    )
                }
            }
        }
        if !self.error.is_empty() {
            ui.text(&self.error).text_sm().muted().w_fill();
        }
        if let Some((pending, name)) = &mut self.name {
            let title = match pending {
                Named::File(_) => tr("新建文件"),
                Named::Folder(_) => tr("新建文件夹"),
                Named::Rename(_) => tr("重命名"),
            };
            let submit = ui.dialog(NAME_DIALOG).title(title).children(|ui| {
                let input = ui
                    .text_input(name)
                    .w_fill()
                    .autofocus()
                    .aria_label(tr("名称"))
                    .response();
                let valid = leaf_name(name);
                ui.row().w_fill().justify_end().gap(8).children(|ui| {
                    if ui.button(tr("取消")).ghost().clicked() {
                        ui.close_dialog(NAME_DIALOG);
                    }
                    let confirm = ui.button(tr("确定")).primary().disabled(!valid).clicked();
                    valid && (confirm || input.submitted())
                })
            });
            if submit == Some(true) {
                ui.close_dialog(NAME_DIALOG);
                let (pending, name) = self.name.take().unwrap();
                self.start(ui, move || match pending {
                    Named::File(folder) => {
                        let path = folder.join(name);
                        files::write_new(&path, &[])?;
                        Ok(Event::Created(path))
                    }
                    Named::Folder(folder) => {
                        fs::create_dir(folder.join(name))?;
                        Ok(Event::Refresh(folder))
                    }
                    Named::Rename(old) => {
                        let new = old.with_file_name(name);
                        if old != new {
                            move_new(&old, &new)?;
                        }
                        Ok(Event::Renamed(old, new))
                    }
                });
            } else if !ui.is_dialog_open(NAME_DIALOG) {
                self.name = None;
            }
        }
        if let Some(path) = &self.trash {
            let label = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            if ui
                .alert_dialog(TRASH_DIALOG, tr("移到回收站？"))
                .description(label)
                .cancel(tr("取消"))
                .danger()
                .confirm(tr("移到回收站"))
                .confirmed()
            {
                let path = self.trash.take().unwrap();
                self.start(ui, move || {
                    trash(&path)?;
                    Ok(Event::Trashed(path))
                });
            } else if !ui.is_dialog_open(TRASH_DIALOG) {
                self.trash = None;
            }
        }
        event
    }

    pub fn cancel_dialogs(&mut self, ui: &mut Ui<'_>) {
        if self.name.take().is_some() {
            ui.close_dialog(NAME_DIALOG);
        }
        if self.trash.take().is_some() {
            ui.close_dialog(TRASH_DIALOG);
        }
    }

    pub fn busy(&self) -> bool {
        self.working.is_some()
    }

    fn start(&mut self, ui: &Ui<'_>, f: impl FnOnce() -> io::Result<Event> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        let wake = ui.waker();
        self.working = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(f());
            wake.wake();
        });
    }
}

fn leaf_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(leaf)) if leaf == OsStr::new(name))
        && parts.next().is_none()
        && !name.contains(['/', '\\', ':', '\0'])
        && !name.trim().is_empty()
}

fn target_available(source: &Path, destination: &Path) -> io::Result<()> {
    if destination.starts_with(source) {
        return Err(io::Error::other(tr("目标不能是原位置或其子文件夹。")));
    }
    match destination.symlink_metadata() {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            tr("目标已存在。"),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn move_new(source: &Path, destination: &Path) -> io::Result<()> {
    target_available(source, destination)?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        extern "C" {
            fn renameat2(
                old_fd: i32,
                old: *const std::ffi::c_char,
                new_fd: i32,
                new: *const std::ffi::c_char,
                flags: u32,
            ) -> i32;
        }
        let old = std::ffi::CString::new(source.as_os_str().as_bytes())?;
        let new = std::ffi::CString::new(destination.as_os_str().as_bytes())?;
        // AT_FDCWD with RENAME_NOREPLACE keeps a concurrently created file intact.
        if unsafe { renameat2(-100, old.as_ptr(), -100, new.as_ptr(), 1) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let old: Vec<_> = source.as_os_str().encode_wide().chain([0]).collect();
        let new: Vec<_> = destination.as_os_str().encode_wide().chain([0]).collect();
        if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(old.as_ptr(), new.as_ptr()) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    fs::rename(source, destination)
}

fn copy_new(source: &Path, destination: &Path) -> io::Result<()> {
    target_available(source, destination)?;
    let temp = tempfile::tempdir_in(
        destination
            .parent()
            .ok_or_else(|| io::Error::other(tr("缺少目标文件夹。")))?,
    )?;
    let content = temp.path().join("copy");
    copy_item(source, &content)?;
    move_new(&content, destination)
}

fn copy_item(source: &Path, destination: &Path) -> io::Result<()> {
    let meta = source.symlink_metadata()?;
    if meta.is_dir() {
        fs::create_dir(destination)?;
        for child in fs::read_dir(source)? {
            let child = child?;
            copy_item(&child.path(), &destination.join(child.file_name()))?;
        }
    } else if meta.is_file() {
        let mut output = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(destination)?;
        io::copy(&mut File::open(source)?, &mut output)?;
        output.set_permissions(meta.permissions())?;
    } else {
        return Err(io::Error::other(tr("复制文件夹时遇到符号链接或特殊文件。")));
    }
    Ok(())
}

#[cfg(windows)]
fn reveal(path: &Path) -> io::Result<()> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::os::windows::process::CommandExt;
    let mut arg: Vec<_> = OsStr::new("/select,\"").encode_wide().collect();
    arg.extend(path.as_os_str().encode_wide());
    arg.push(b'"' as u16);
    let mut child = std::process::Command::new("explorer.exe")
        .raw_arg(std::ffi::OsString::from_wide(&arg))
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(not(windows))]
fn reveal(path: &Path) -> io::Result<()> {
    crate::launch::open_external(path.parent().unwrap_or(path).as_os_str())
}

#[cfg(windows)]
fn trash(path: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW,
    };
    let path: Vec<_> = OsStr::new(crate::library::display_path(path).as_ref())
        .encode_wide()
        .chain([0, 0])
        .collect();
    let mut action = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: path.as_ptr(),
        fFlags: (FOF_ALLOWUNDO | FOF_WANTNUKEWARNING) as u16,
        ..Default::default()
    };
    let result = unsafe { SHFileOperationW(&mut action) };
    if result != 0 || action.fAnyOperationsAborted != 0 {
        return Err(io::Error::other(localized!(
            "无法移到回收站 · {result}",
            "Could not move to Trash · {result}",
            "無法移到回收站 · {result}"
        )));
    }
    Ok(())
}

#[cfg(not(windows))]
fn trash(path: &Path) -> io::Result<()> {
    let output = std::process::Command::new("gio")
        .arg("trash")
        .arg(path)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(())
}
