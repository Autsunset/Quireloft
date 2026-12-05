use crate::locale::tr;
use cpui::Ui;
use std::path::{Path, PathBuf};

pub enum Selection {
    Files(Vec<PathBuf>),
    Folder(PathBuf),
}

#[derive(Default)]
pub struct Picker {
    #[cfg(windows)]
    pending: Option<std::sync::mpsc::Receiver<Option<Selection>>>,
    #[cfg(not(windows))]
    folder_path: String,
    #[cfg(not(windows))]
    focus_path: bool,
}

#[cfg(not(windows))]
impl Picker {
    pub fn files(&mut self, ui: &mut Ui<'_>) {
        ui.show_file_dialog("open", cpui::FileDialog::open_files().title(tr("打开文件")));
    }

    pub fn folder(&mut self, ui: &mut Ui<'_>, initial: Option<&Path>) {
        self.folder_path = initial
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.focus_path = true;
        ui.open_dialog("open-folder");
    }

    pub fn receive(&mut self, ui: &mut Ui<'_>) -> Option<Selection> {
        if let Some(paths) = ui.file_dialog_result("open") {
            return Some(Selection::Files(paths.to_vec()));
        }
        if let Some([path]) = ui.file_dialog_result("browse-folders") {
            let path = path.clone();
            ui.close_dialog("open-folder");
            return Some(Selection::Folder(path));
        }
        let mut selection = None;
        ui.dialog("open-folder")
            .title(tr("打开文件夹"))
            .children(|ui| {
                let path = ui
                    .text_input(&mut self.folder_path)
                    .placeholder(tr("输入或粘贴文件夹路径"))
                    .aria_label(tr("文件夹路径"))
                    .w_fill()
                    .response();
                if std::mem::take(&mut self.focus_path) {
                    ui.focus(&path);
                }
                ui.row().w_fill().gap(6).children(|ui| {
                    if ui.button(tr("浏览…")).outline().clicked() {
                        let mut dialog = cpui::FileDialog::open_folder().title(tr("打开文件夹"));
                        if !self.folder_path.is_empty() {
                            dialog = dialog.directory(&self.folder_path);
                        }
                        ui.show_file_dialog("browse-folders", dialog);
                    }
                    ui.spacer();
                    if ui.button(tr("取消")).ghost().clicked() {
                        ui.close_dialog("open-folder");
                    }
                    let open = ui
                        .button(tr("打开"))
                        .primary()
                        .disabled(self.folder_path.is_empty())
                        .clicked();
                    if !self.folder_path.is_empty() && (path.submitted() || open) {
                        selection = Some(Selection::Folder(PathBuf::from(&self.folder_path)));
                        ui.close_dialog("open-folder");
                    }
                });
            });
        selection
    }
}

#[cfg(windows)]
impl Picker {
    pub fn files(&mut self, ui: &Ui<'_>) {
        self.open(ui, false, None);
    }

    pub fn folder(&mut self, ui: &Ui<'_>, initial: Option<&Path>) {
        self.open(ui, true, initial);
    }

    fn open(&mut self, ui: &Ui<'_>, folder: bool, initial: Option<&Path>) {
        if self.pending.is_some() {
            return;
        }
        let mut dialog = rfd::FileDialog::new().set_title(if folder {
            tr("打开文件夹")
        } else {
            tr("打开文件")
        });
        if let Some(path) = initial {
            dialog = dialog.set_directory(path);
        }
        let window = crate::windows_window::main_window() as isize;
        let (send, receive) = std::sync::mpsc::channel();
        self.pending = Some(receive);
        let wake = ui.waker();
        std::thread::spawn(move || {
            let parent = crate::windows_window::DialogParent::new(window);
            if let Some(parent) = &parent {
                dialog = dialog.set_parent(parent);
            }
            let selection = if folder {
                dialog.pick_folder().map(Selection::Folder)
            } else {
                dialog.pick_files().map(Selection::Files)
            };
            drop(parent);
            let _ = send.send(selection);
            wake.wake();
        });
    }

    pub fn receive(&mut self, _ui: &mut Ui<'_>) -> Option<Selection> {
        let result = self.pending.as_ref()?.try_recv();
        if matches!(result, Err(std::sync::mpsc::TryRecvError::Empty)) {
            return None;
        }
        self.pending = None;
        result.ok().flatten()
    }
}
