#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app_icon;
mod cad_document;
mod csv_document;
mod encoding;
mod files;
mod grid;
mod json_view;
mod launch;
mod library;
mod markdown;
mod math_view;
mod mermaid;
mod office_document;
mod paged_text;
mod pdf_export;
mod pdf_find;
mod pdf_merge;
mod pdf_pages;
mod pdf_source;
mod pdf_view;
mod preview;
mod print;
mod print_settings;
mod session;
mod sheet_document;
mod svg_view;
mod text_document;
mod text_find;
mod theme;
mod tiff_document;
mod update;
mod word_layout;
mod workbook;

use cad_document::CadDocument;
use cpui::{App, Bitmap, Color, FileDialog, Frame, IconName, Options, Rect, Shortcut, Ui, Window};
use csv_document::CsvDocument;
use files::{FileVersion, SaveTarget};
use library::Library;
use office_document::OfficeDocument;
use paged_text::PagedText;
use preview::Preview;
use session::{Changes, Checkpoints, Draft, Entry, Layout, Session, Store};
use sheet_document::SheetDocument;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use text_document::TextDocument;
use tiff_document::ScientificTiff;

const WINDOW_TITLE: &str = "页间 · Quireloft Native";

enum Document {
    Workbook(Box<SheetDocument>),
    Csv(Box<CsvDocument>),
    Office(Box<OfficeDocument>),
    Cad(Box<CadDocument>),
    Text(TextDocument),
    PagedText(PagedText),
    Preview(Preview),
    Tiff(Box<ScientificTiff>),
    Saving,
}

struct OpenDocument {
    path: PathBuf,
    untitled: bool,
    version: FileVersion,
    content: Document,
    saving: Option<Saving>,
}

struct Saving {
    result: Receiver<SaveResult>,
    destination: Option<PathBuf>,
}

struct SaveResult {
    content: SavedContent,
    version: FileVersion,
    result: Result<(), String>,
    destination: Option<PathBuf>,
}

enum SavedContent {
    Document(Box<Document>),
    Text(Option<text_document::TextSave>),
}

enum SaveWork {
    Document(Box<Document>),
    Text(text_document::TextSave),
    Copy,
}

impl Document {
    fn save(&mut self, target: SaveTarget<'_>, version: &mut FileVersion) -> Result<(), String> {
        match self {
            Self::Workbook(book) => book.save(target, version),
            Self::Csv(csv) => csv.save(target, version),
            Self::Office(office) => office.save(target, version),
            Self::PagedText(text) => text.save(target, version),
            Self::Text(_) | Self::Preview(_) | Self::Cad(_) | Self::Tiff(_) | Self::Saving => {
                Err("当前文件无法保存。".into())
            }
        }
    }
}

impl OpenDocument {
    fn new_note(path: PathBuf, draft: Option<&text_document::TextDraft>) -> Result<Self, String> {
        let mut text = TextDocument::new_markdown();
        if let Some(draft) = draft {
            text.restore(draft)?;
        }
        Ok(Self {
            path,
            untitled: true,
            version: FileVersion::default(),
            content: Document::Text(text),
            saving: None,
        })
    }

    fn load(path: PathBuf, entry: &Entry) -> Result<Self, String> {
        let draft = entry.draft.as_ref();
        let version = FileVersion::read(&path)?;
        let encoding = entry
            .text_encoding
            .or_else(|| match draft.map(|draft| &draft.changes) {
                Some(Changes::FormattedText(draft)) => Some(draft.source_encoding),
                Some(Changes::FormattedPagedText(draft)) => Some(draft.source_encoding),
                _ => None,
            });
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let legacy_csv = matches!(extension.as_str(), "csv" | "tsv" | "tab")
            .then(|| draft.map(|draft| &draft.changes))
            .flatten();
        let content = match extension.as_str() {
            "xlsx" | "xlsm" | "xltx" | "xltm" | "xlam" | "xls" | "xlt" | "xla" | "xlsb" | "ods"
            | "ots" | "et" | "ett" => {
                Document::Workbook(Box::new(SheetDocument::open(&path, &extension)?))
            }
            "csv" | "tsv" | "tab" => match legacy_csv {
                Some(Changes::Text(_) | Changes::FormattedText(_)) => {
                    Document::Text(TextDocument::open(&path, encoding)?)
                }
                Some(Changes::PagedText(_) | Changes::FormattedPagedText(_)) => {
                    Document::PagedText(PagedText::open_as(&path, encoding)?)
                }
                _ => Document::Csv(Box::new(CsvDocument::open(&path, &extension)?)),
            },
            "docx" | "docm" | "dotx" | "dotm" | "doc" | "dot" | "rtf" | "pptx" | "pptm"
            | "potx" | "potm" | "ppsx" | "ppsm" | "ppt" | "pot" | "pps" | "odt" | "ott" | "odm"
            | "odp" | "otp" | "odg" | "otg" | "odf" | "fodt" | "fodp" | "fodg" | "fods"
            | "epub" | "vsdx" | "vsdm" | "vstx" | "vstm" | "ofd" | "xps" | "oxps" | "wps"
            | "wpt" | "dps" | "dpt" => {
                Document::Office(Box::new(OfficeDocument::open(&path, &extension)?))
            }
            "tif" | "tiff" | "btf" | "tf2" | "tf8" => {
                Document::Tiff(Box::new(ScientificTiff::open(&path)?))
            }
            "pdf" | "png" | "jpg" | "jpeg" | "jpe" | "jfif" | "gif" | "webp" | "bmp" | "ico"
            | "pages" | "numbers" | "key" => Document::Preview(Preview::open(
                &path,
                &extension,
                version.clone(),
                entry.page.unwrap_or(0),
            )?),
            "dwg" | "dxf" => Document::Cad(Box::new(CadDocument::open(&path, &extension)?)),
            _ if version.length() > text_document::MAX_EDIT_BYTES
                || matches!(
                    draft.map(|draft| &draft.changes),
                    Some(Changes::PagedText(_) | Changes::FormattedPagedText(_))
                ) =>
            {
                Document::PagedText(PagedText::open_as(&path, encoding)?)
            }
            _ => Document::Text(TextDocument::open(&path, encoding)?),
        };
        version.check(&path)?;
        Ok(Self {
            path,
            untitled: false,
            version,
            content,
            saving: None,
        })
    }

    fn dirty(&self) -> bool {
        self.untitled
            || match &self.content {
                Document::Workbook(book) => book.dirty(),
                Document::Csv(csv) => csv.dirty(),
                Document::Office(office) => office.dirty(),
                Document::Text(text) => text.dirty(),
                Document::PagedText(text) => text.dirty(),
                Document::Preview(_) | Document::Cad(_) | Document::Tiff(_) => false,
                Document::Saving => true,
            }
    }

    fn start_save(&mut self, wake: cpui::Waker, destination: Option<PathBuf>) -> bool {
        if self.saving.is_some()
            || !self.can_save()
            || (destination.is_none()
                && (self.untitled || self.conversion_extension().is_some() || !self.dirty()))
        {
            return false;
        }
        let (send, receive) = mpsc::channel();
        let path = self.path.clone();
        let mut version = self.version.clone();
        let work = match &self.content {
            Document::Text(_) if !self.dirty() => SaveWork::Copy,
            Document::Text(text) => SaveWork::Text(text.save_job()),
            _ => SaveWork::Document(Box::new(std::mem::replace(
                &mut self.content,
                Document::Saving,
            ))),
        };
        self.saving = Some(Saving {
            result: receive,
            destination: destination.clone(),
        });
        std::thread::spawn(move || {
            let target = destination.as_deref().map_or_else(
                || SaveTarget::in_place(&path),
                |destination| SaveTarget {
                    source: &path,
                    destination: Some(destination),
                },
            );
            let (content, result) = match work {
                SaveWork::Document(mut content) => {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        content.save(target, &mut version)
                    }))
                    .unwrap_or_else(|_| Err("保存任务异常中断。".into()));
                    (SavedContent::Document(content), result)
                }
                SaveWork::Text(text) => match text.write(target, &mut version) {
                    Ok(text) => (SavedContent::Text(Some(text)), Ok(())),
                    Err(error) => (SavedContent::Text(None), Err(error)),
                },
                SaveWork::Copy => (SavedContent::Text(None), target.copy_source(&mut version)),
            };
            if send
                .send(SaveResult {
                    content,
                    version,
                    result,
                    destination,
                })
                .is_ok()
            {
                wake.wake();
            }
        });
        true
    }

    fn poll_save(&mut self) -> Option<Result<bool, String>> {
        let saved = match self.saving.as_ref()?.result.try_recv() {
            Ok(saved) => saved,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                self.saving = None;
                let hint = if matches!(self.content, Document::Saving) {
                    "保存任务没有返回文档。请重新打开文件。"
                } else {
                    "保存任务已中断。当前编辑仍保留。"
                };
                return Some(Err(hint.into()));
            }
        };
        self.saving = None;
        match saved.content {
            SavedContent::Document(document) => self.content = *document,
            SavedContent::Text(Some(text)) => {
                if let Document::Text(document) = &mut self.content {
                    document.saved(text);
                }
            }
            SavedContent::Text(None) => {}
        }
        self.version = saved.version;
        Some(saved.result.map(|()| {
            if let Some(path) = saved.destination {
                if self.untitled {
                    if let Document::Text(text) = &mut self.content {
                        text.saved_as(&path);
                    }
                    self.untitled = false;
                }
                self.path = path;
                true
            } else {
                false
            }
        }))
    }

    fn filename(&self) -> &std::ffi::OsStr {
        self.path.file_name().unwrap_or(self.path.as_os_str())
    }

    fn can_save(&self) -> bool {
        match &self.content {
            Document::Office(office) => office.can_save(),
            Document::Workbook(book) => book.can_save(),
            Document::Text(text) => text.editable(),
            Document::PagedText(text) => text.can_save(),
            Document::Csv(_) => true,
            Document::Preview(_) | Document::Cad(_) | Document::Tiff(_) | Document::Saving => false,
        }
    }

    fn conversion_extension(&self) -> Option<&'static str> {
        match &self.content {
            Document::Office(office) => office.conversion_extension(),
            Document::Workbook(book) => book.conversion_extension(),
            _ => None,
        }
    }

    fn snapshot(&self) -> Entry {
        let draft = (!self.untitled
            && self.saving.is_none()
            && !matches!(self.content, Document::Saving)
            && self.dirty())
        .then(|| {
            let changes = match &self.content {
                Document::Workbook(book) => Changes::Workbook(book.draft()),
                Document::Csv(csv) => Changes::Csv(csv.draft()),
                Document::Office(office) => Changes::FormattedWord(office.draft()),
                Document::Text(text) => Changes::FormattedText(text.draft()),
                Document::PagedText(text) => Changes::FormattedPagedText(text.formatted_draft()),
                _ => unreachable!("read-only documents cannot be dirty"),
            };
            Draft {
                version: self.version.clone(),
                changes,
            }
        });
        Entry {
            path: self.path.clone(),
            untitled: match &self.content {
                Document::Text(text) if self.untitled => Some(text.draft()),
                _ => None,
            },
            draft,
            page: match &self.content {
                Document::PagedText(text) => Some(text.current_page()),
                Document::Csv(csv) => Some(csv.current_page()),
                Document::Preview(preview) => Some(preview.page_number() - 1),
                Document::Tiff(tiff) => Some(tiff.page_index()),
                Document::Office(office) => Some(office.current_page()),
                _ => None,
            },
            text_encoding: match &self.content {
                Document::Text(text) if !text.read_failed() => Some(text.source_encoding()),
                Document::PagedText(text) if text.can_save() => Some(text.source_encoding()),
                _ => None,
            },
        }
    }

    fn print_job(&self) -> Option<print::Job> {
        if let Document::Tiff(tiff) = &self.content {
            return tiff.current_bitmap().map(|bitmap| print::Job::Image {
                title: self.filename().to_string_lossy().into_owned(),
                bitmap,
            });
        }
        let Document::Preview(preview) = &self.content else {
            return None;
        };
        preview.current_bitmap().map(|bitmap| print::Job::Image {
            title: self.filename().to_string_lossy().into_owned(),
            bitmap,
        })
    }

    fn can_export_pdf(&self) -> bool {
        matches!(&self.content, Document::Preview(preview) if preview.can_print_pdf_file())
    }

    fn print_pdf(&self) -> Option<pdf_source::PdfSource> {
        let Document::Preview(preview) = &self.content else {
            return None;
        };
        preview.pdf_source()
    }

    fn restore(&mut self, draft: &Draft) -> Result<(), String> {
        draft.version.check(&self.path)?;
        match (&mut self.content, &draft.changes) {
            (Document::Workbook(book), Changes::Workbook(edits)) => book.restore(edits),
            (Document::Workbook(book), Changes::Sheet(edits)) => {
                book.restore(&session::WorkbookEdits {
                    cells: edits.clone(),
                    ..Default::default()
                })
            }
            (Document::Office(office), Changes::Word(edits)) => {
                office.restore(&session::WordChanges {
                    text: edits.clone(),
                    ..Default::default()
                })
            }
            (Document::Office(office), Changes::FormattedWord(edits)) => office.restore(edits),
            (Document::Text(text), Changes::Text(value)) => {
                if !text.editable() {
                    return Err("原件无法按当前编码读取。".into());
                }
                text.text.clone_from(value);
                Ok(())
            }
            (Document::Text(text), Changes::FormattedText(draft)) => text.restore(draft),
            (Document::PagedText(text), Changes::PagedText(edits)) => {
                text.restore(&self.path, edits)
            }
            (Document::PagedText(text), Changes::FormattedPagedText(draft)) => {
                text.restore_format(&self.path, draft)
            }
            (Document::Csv(csv), Changes::Csv(edits)) => csv.restore(&self.path, edits),
            _ => Err("草稿与原件的格式不一致。".into()),
        }
    }
}

fn save_as_path(
    source: &Path,
    chosen: &Path,
    untitled: bool,
    conversion: Option<&str>,
) -> Result<PathBuf, String> {
    let mut name = chosen.file_name().ok_or("请输入文件名。")?.to_os_string();
    if untitled {
        match chosen.extension() {
            Some(ext) if ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("txt") => {}
            Some(_) => return Err("请输入 .md 或 .txt 文件名。".into()),
            None => name.push(".md"),
        }
    } else if let Some(extension) = conversion.map(std::ffi::OsStr::new).or(source.extension()) {
        if let Some(chosen_ext) = chosen.extension() {
            if !chosen_ext.eq_ignore_ascii_case(extension) {
                return Err(format!("请保留 .{} 扩展名。", extension.to_string_lossy()));
            }
        } else {
            name.push(".");
            name.push(extension);
        }
    } else if chosen.extension().is_some() {
        return Err("请选择不带扩展名的文件名。".into());
    }
    let parent = chosen.parent().ok_or("无法确定目标文件夹。")?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let path = parent
        .canonicalize()
        .map_err(|error| error.to_string())?
        .join(name);
    if path.try_exists().map_err(|error| error.to_string())? {
        return Err("目标文件已存在，请选择新的文件名。".into());
    }
    Ok(path)
}

#[derive(Clone, Copy)]
enum Close {
    Tab(usize),
    Window,
}

enum Opened {
    Directory(PathBuf),
    Existing(PathBuf),
    Document(Box<OpenDocument>),
}

fn open_entry(entry: &Entry, open_paths: &[PathBuf]) -> Result<Opened, String> {
    if let Some(draft) = &entry.untitled {
        return OpenDocument::new_note(entry.path.clone(), Some(draft))
            .map(|doc| Opened::Document(Box::new(doc)));
    }
    let path = entry
        .path
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let metadata = std::fs::metadata(&path).map_err(|error| error.to_string())?;
    if metadata.is_dir() && entry.draft.is_none() {
        return Ok(Opened::Directory(path));
    }
    if !metadata.is_file() {
        return Err("此路径不是普通文件。".into());
    }
    if entry.draft.is_none() && open_paths.contains(&path) {
        return Ok(Opened::Existing(path));
    }
    let mut document = OpenDocument::load(path, entry)?;
    if let Some(page) = entry.page {
        match &mut document.content {
            Document::PagedText(text) => {
                let _ = text.restore_page(&document.path, page);
            }
            Document::Csv(csv) => {
                let _ = csv.restore_page(&document.path, page);
            }
            Document::Tiff(tiff) => tiff.restore_page(page),
            Document::Office(office) => {
                let _ = office.restore_page(page);
            }
            _ => {}
        }
    }
    Ok(Opened::Document(Box::new(document)))
}

#[derive(Default)]
struct Quireloft {
    documents: Vec<OpenDocument>,
    current: usize,
    workspace_loaded: bool,
    loading_workspace: Option<Receiver<std::io::Result<(Session, Vec<String>)>>>,
    loading: Option<Receiver<(Entry, Result<Opened, String>)>>,
    restore_tabs: VecDeque<Entry>,
    restore_layout: Option<Layout>,
    recovery: Vec<Entry>,
    restore_errors: Vec<String>,
    store: Option<Arc<Store>>,
    checkpoints: Checkpoints,
    launch_inbox: Option<launch::Inbox>,
    library: Library,
    printing: Option<Receiver<Result<Option<&'static str>, String>>>,
    pending_print: Option<print::Job>,
    pdf_print: Option<print_settings::PrintSettings>,
    pdf_merge: Option<pdf_merge::MergeDialog>,
    pdf_export: Option<pdf_export::ExportDialog>,
    queued: VecDeque<PathBuf>,
    split: Option<usize>,
    split_width: f32,
    split_focus: bool,
    close: Option<Close>,
    open_confirmation: bool,
    session_write_failed: bool,
    status: String,
    next_note: u64,
    updater: update::Updater,
    restart: update::Restart,
    app_icon: app_icon::AppIcon,
    brand_icon: Option<Bitmap>,
    library_open: bool,
    restart_for_icon: Arc<AtomicBool>,
}

impl Quireloft {
    fn new_note(&mut self, ui: &mut Ui<'_>) {
        let path = loop {
            self.next_note += 1;
            let path = PathBuf::from(format!("未命名-{}.md", self.next_note));
            if !self.documents.iter().any(|doc| doc.path == path)
                && !self.restore_tabs.iter().any(|entry| entry.path == path)
            {
                break path;
            }
        };
        match OpenDocument::new_note(path, None) {
            Ok(doc) => {
                self.current = self.documents.len();
                self.documents.push(doc);
                self.split_focus = false;
                self.status.clear();
                self.checkpoints.expedite();
                ui.request_repaint();
            }
            Err(error) => self.status = error,
        }
    }

    fn start(queued: VecDeque<PathBuf>, store: Result<Option<Store>, std::io::Error>) -> Self {
        let mut app = Self {
            queued,
            updater: update::Updater::detect(),
            app_icon: app_icon::AppIcon::load(
                store
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .map(|store| store.directory().to_owned()),
            ),
            ..Self::default()
        };
        app.brand_icon = Some(app.app_icon.startup_bitmap());
        match store {
            Ok(Some(store)) => {
                app.launch_inbox = Some(launch::Inbox::new(store.directory()));
                app.store = Some(Arc::new(store));
            }
            Ok(None) => {}
            Err(error) => app.status = format!("无法保存工作区 · {error}"),
        }
        if let Ok(error) = std::env::var("QUIRELOFT_UPDATE_ERROR") {
            app.updater.report(error);
        }
        app
    }

    fn restore_workspace(&mut self, ui: &Ui<'_>) {
        let Some(store) = &self.store else { return };
        if self.loading_workspace.is_none() && !self.workspace_loaded {
            let store = Arc::clone(store);
            let (send, receive) = mpsc::channel();
            let wake = ui.waker();
            self.loading_workspace = Some(receive);
            self.status = "正在读取工作区…".into();
            std::thread::spawn(move || {
                if send.send(store.load_workspace()).is_ok() {
                    wake.wake();
                }
            });
        }
        let Some(receiver) = &self.loading_workspace else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(std::io::Error::other("工作区读取任务已中断")),
        };
        self.loading_workspace = None;
        self.workspace_loaded = true;
        match result {
            Ok((session, notices)) => {
                self.checkpoints
                    .restore(session.tabs.iter().any(Entry::has_draft));
                self.restore_tabs = session.tabs.into();
                self.restore_layout = Some(session.layout);
                self.recovery = session.recovery;
                self.library.restore(session.library.unwrap_or_default());
                self.restore_errors = notices;
            }
            Err(error) => {
                self.status = format!("无法读取工作区，现有记录已保留 · {error}");
                self.session_write_failed = true;
            }
        }
    }

    fn workspace_pending(&self) -> bool {
        self.store.is_some() && !self.workspace_loaded
    }

    fn session_snapshot(&self) -> Session {
        let active = self.documents.get(self.current).map(|doc| doc.path.clone());
        let right = self
            .split
            .and_then(|index| self.documents.get(index))
            .map(|doc| doc.path.clone());
        Session {
            tabs: self.documents.iter().map(OpenDocument::snapshot).collect(),
            recovery: self.recovery.clone(),
            layout: Layout {
                active,
                right,
                width: self.split_width,
                focus_right: self.split_focus,
            },
            library: Some(self.library.snapshot()),
        }
    }

    fn checkpoint(&mut self, ui: &Ui<'_>) {
        let Some(store) = &self.store else { return };
        if self.session_write_failed {
            return;
        }
        let busy = self.workspace_pending()
            || self.restore_layout.is_some()
            || self.documents.iter().any(|doc| doc.saving.is_some());
        let needed = self.documents.iter().any(OpenDocument::dirty);
        let (ready, error) = self.checkpoints.poll(ui.waker(), needed, busy);
        if let Some(error) = error {
            self.status = format!("无法自动保存工作区草稿 · {error}");
        }
        if ready {
            let snapshot = self.session_snapshot();
            self.checkpoints.write(store.clone(), snapshot, ui.waker());
        }
    }

    fn recover(&mut self, ui: &mut Ui<'_>) {
        if self.recovery.is_empty() {
            return;
        }
        let mut selected = None;
        ui.dialog("recovery").title("待恢复草稿").children(|ui| {
            ui.text("原件缺失或已更改。可以先导出草稿。").muted();
            for (index, entry) in self.recovery.iter().enumerate() {
                ui.row().w_fill().gap(8).children(|ui| {
                    ui.text(
                        entry
                            .path
                            .file_name()
                            .unwrap_or(entry.path.as_os_str())
                            .to_string_lossy(),
                    )
                    .w_fill();
                    if ui.button("导出").outline().clicked() {
                        selected = Some(index);
                    }
                });
            }
        });
        if let Some(index) = selected {
            let entry = &self.recovery[index];
            let name = entry
                .path
                .file_name()
                .unwrap_or(entry.path.as_os_str())
                .to_string_lossy();
            let extension = if matches!(
                entry.draft.as_ref().map(|draft| &draft.changes),
                Some(Changes::Text(_) | Changes::FormattedText(_))
            ) {
                "txt"
            } else {
                "json"
            };
            ui.show_file_dialog(
                ("export-draft", index),
                FileDialog::save_file()
                    .title("导出草稿")
                    .file_name(format!("{name}.recovered.{extension}")),
            );
        }
        for (index, entry) in self.recovery.iter().enumerate() {
            if let (Some([path]), Some(draft)) =
                (ui.file_dialog_result(("export-draft", index)), &entry.draft)
            {
                let result = match &draft.changes {
                    Changes::Text(text) => files::write_new(path, text.as_bytes()),
                    Changes::FormattedText(draft) => files::write_new(path, draft.text.as_bytes()),
                    _ => serde_json::to_vec_pretty(entry)
                        .map_err(std::io::Error::from)
                        .and_then(|bytes| files::write_new(path, &bytes)),
                };
                self.status = match result {
                    Ok(()) => "已导出草稿。".into(),
                    Err(error) => format!("无法导出草稿，请选择新文件名 · {error}"),
                };
            }
        }
    }

    fn open_next(&mut self, ui: &Ui<'_>) {
        if self.workspace_pending()
            || self.loading.is_some()
            || self.documents.iter().any(|doc| {
                doc.saving
                    .as_ref()
                    .is_some_and(|save| save.destination.is_some())
            })
        {
            return;
        }
        loop {
            let entry = if let Some(entry) = self.restore_tabs.pop_front() {
                entry
            } else {
                self.finish_restore();
                let Some(path) = self.queued.pop_front() else {
                    break;
                };
                Entry::file(path)
            };
            if !entry.has_draft() {
                if let Some(index) = self.documents.iter().position(|doc| doc.path == entry.path) {
                    self.library.open_succeeded(&entry.path);
                    self.focus_open_document(index);
                    continue;
                }
            }
            let path = &entry.path;
            let filename = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            let (tx, rx) = mpsc::channel();
            let wake = ui.waker();
            let open_paths: Vec<_> = self.documents.iter().map(|doc| doc.path.clone()).collect();
            std::thread::spawn(move || {
                let result = open_entry(&entry, &open_paths)
                    .map_err(|e| format!("无法打开 {} · {e}", entry.path.display()));
                let _ = tx.send((entry, result));
                wake.wake();
            });
            self.loading = Some(rx);
            self.status = format!("正在打开 {filename}…");
            break;
        }
    }

    fn finish_restore(&mut self) {
        let Some(layout) = self.restore_layout.take() else {
            return;
        };
        let index = |path: PathBuf| self.documents.iter().position(|doc| doc.path == path);
        self.current = layout.active.and_then(index).unwrap_or(self.current);
        self.split = layout
            .right
            .and_then(index)
            .filter(|&right| right != self.current);
        self.split_width = if layout.width.is_finite() {
            layout.width.max(0.0)
        } else {
            0.0
        };
        self.split_focus = self.split.is_some() && layout.focus_right;
        self.status = std::mem::take(&mut self.restore_errors).join("；");
    }

    fn receive_document(&mut self, ui: &mut Ui<'_>) {
        let Some(rx) = &self.loading else { return };
        let (mut entry, result) = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.loading = None;
                self.status = "文件加载中断。".into();
                return;
            }
        };
        self.loading = None;
        match result {
            Ok(Opened::Directory(path)) => {
                self.library.open_succeeded(&entry.path);
                self.library.browse_folder(ui, path);
                self.status.clear();
            }
            Ok(Opened::Existing(path)) => {
                self.library.open_succeeded(&entry.path);
                if let Some(index) = self.documents.iter().position(|doc| doc.path == path) {
                    self.focus_open_document(index);
                } else {
                    self.queued.push_front(path);
                }
            }
            Ok(Opened::Document(mut doc)) => {
                if entry.draft.is_none()
                    && self.documents.iter().any(|open| {
                        open.path == doc.path
                            || open
                                .saving
                                .as_ref()
                                .and_then(|save| save.destination.as_ref())
                                == Some(&doc.path)
                    })
                {
                    self.library.open_succeeded(&entry.path);
                    return;
                }
                self.library.open_succeeded(&entry.path);
                if let Some(draft) = &entry.draft {
                    match doc.restore(draft) {
                        Ok(()) => entry.draft = None,
                        Err(error) => self.restore_errors.push(format!(
                            "{} 的草稿仍在恢复记录中 · {error}",
                            doc.filename().to_string_lossy()
                        )),
                    }
                }
                self.current = self.documents.len();
                self.split_focus = false;
                if self.restore_layout.is_none() && !doc.untitled {
                    self.library.remember_file(&doc.path);
                }
                self.documents.push(*doc);
                self.status.clear();
            }
            Err(error) if self.restore_layout.is_some() => self.restore_errors.push(error),
            Err(error) => {
                self.library.open_failed(ui, &entry.path, &error);
                self.status = error;
            }
        }
        if entry.draft.is_some() {
            self.recovery.push(entry);
        }
    }

    fn focus_open_document(&mut self, index: usize) {
        if self.restore_layout.is_none() {
            self.library.remember_file(&self.documents[index].path);
        }
        self.select_tab(index);
    }

    fn close_tab(&mut self, index: usize, ui: &mut Ui<'_>) {
        if self.documents[index].saving.is_some() {
            return;
        }
        if self.documents[index].dirty() || self.checkpoints.should_clear() {
            self.checkpoints.expedite();
        }
        self.documents.remove(index);
        self.current -= usize::from(index < self.current);
        self.current = self.current.min(self.documents.len().saturating_sub(1));
        self.split = self
            .split
            .filter(|&side| side != index)
            .map(|side| side - usize::from(side > index))
            .filter(|&side| side != self.current);
        self.split_focus = false;
        self.status.clear();
        ui.request_repaint();
    }

    fn select_tab(&mut self, index: usize) {
        if self.split == Some(index) {
            self.split = Some(self.current);
        }
        self.current = index;
        self.split_focus = false;
        self.status.clear();
    }

    fn app_bar(&mut self, ui: &mut Ui<'_>) {
        let active_index = if self.split_focus {
            self.split.unwrap_or(self.current)
        } else {
            self.current
        };
        let restoring = self.workspace_pending() || self.restore_layout.is_some();
        let workspace_pending = self.workspace_pending();
        let can_save = self
            .documents
            .get(active_index)
            .is_some_and(|doc| doc.saving.is_none() && doc.can_save());

        let mut toggle_library = false;
        let mut select_tab = None;
        let mut close_tab = None;
        let (open, save, save_as, new_note) = ui
            .row()
            .w_fill()
            .h(44)
            .px(12)
            .gap(8)
            .bg(theme::SURFACE)
            .children(|ui| {
                // Brand block (.brand)
                ui.row().gap(6).pr(10).children(|ui| {
                    if let Some(icon) = &self.brand_icon {
                        ui.image(icon).size(20, 20);
                    }
                    ui.text("页间").font_semibold().text_color(theme::INK);
                    ui.text("Quireloft").text_sm().muted();
                });
                ui.row().w(1).h(18).bg(theme::LINE).children(|_| {});

                // File library toggle (#library-toggle)
                toggle_library = ui
                    .row()
                    .rounded(6)
                    .bg(if self.library_open {
                        theme::HOVER
                    } else {
                        Color::hex(0x000000).alpha(0.0)
                    })
                    .children(|ui| {
                        ui.button("文件栏")
                            .small()
                            .ghost()
                            .icon(IconName::Folder)
                            .disabled(workspace_pending)
                            .clicked()
                    });

                // Scrollable pill tab strip (.tab-strip)
                ui.scroll()
                    .flex_row()
                    .w_fill()
                    .h(34)
                    .gap(4)
                    .children(|ui| {
                        for (index, doc) in self.documents.iter().enumerate() {
                            let is_active = index == self.current;
                            let is_split = self.split == Some(index);
                            let badge = theme::format_badge(&doc.path, doc.untitled);
                            let name = doc.filename().to_string_lossy();
                            let dirty = doc.dirty() || doc.saving.is_some();

                            let mut holder = ui.row().h(30).px(8).gap(6).rounded(7);
                            if is_active {
                                holder = holder
                                    .bg(theme::PAPER)
                                    .border(1, theme::LINE)
                                    .shadow(4, 1, Color::hex(0x191816).alpha(0.06))
                                    .text_color(theme::INK);
                            } else if is_split {
                                holder = holder
                                    .bg(theme::SIDEBAR)
                                    .border(1, theme::LINE)
                                    .text_color(theme::MUTED);
                            } else {
                                holder = holder.text_color(theme::MUTED);
                            }

                            holder.children(|ui| {
                                if dirty {
                                    ui.row()
                                        .w(7)
                                        .h(7)
                                        .rounded(4)
                                        .bg(theme::WARNING_DOT)
                                        .children(|_| {});
                                } else {
                                    ui.row()
                                        .w(8)
                                        .h(10)
                                        .rounded(2)
                                        .border(1.3, badge.dot)
                                        .children(|_| {});
                                }
                                let tab_btn = ui
                                    .row()
                                    .max_w(160)
                                    .children(|ui| ui.button(&*name).small().ghost().clicked());
                                if tab_btn {
                                    select_tab = Some(index);
                                }
                                if ui
                                    .button("×")
                                    .small()
                                    .ghost()
                                    .disabled(doc.saving.is_some())
                                    .aria_label(format!("关闭 {name}"))
                                    .clicked()
                                {
                                    close_tab = Some(index);
                                }
                            });
                        }
                    });

                // File actions (.file-actions)
                let new_note = ui.button("新建").small().ghost().disabled(restoring).clicked();
                let open = ui
                    .row()
                    .bg(theme::PAPER)
                    .border(1, theme::LINE)
                    .rounded(6)
                    .shadow(2, 1, Color::hex(0x191816).alpha(0.05))
                    .children(|ui| ui.button("打开文件").small().ghost().clicked());
                let save = ui
                    .button("保存")
                    .small()
                    .ghost()
                    .disabled(!can_save)
                    .clicked();
                let save_as = ui
                    .button("另存为")
                    .small()
                    .ghost()
                    .disabled(!can_save)
                    .clicked();
                if !self.recovery.is_empty() && ui.button("待恢复草稿").small().outline().clicked() {
                    ui.open_dialog("recovery");
                }
                (open, save, save_as, new_note)
            });

        ui.row().w_fill().h(1).bg(theme::LINE).children(|_| {});

        if toggle_library {
            self.library_open = !self.library_open;
            ui.request_repaint();
        }
        if let Some(index) = select_tab {
            self.select_tab(index);
            ui.request_repaint();
        }
        if let Some(index) = close_tab {
            if self.documents[index].dirty() {
                self.close = Some(Close::Tab(index));
                ui.open_dialog("discard");
            } else {
                self.close_tab(index, ui);
            }
        }

        let active_index = if self.split_focus {
            self.split.unwrap_or(self.current)
        } else {
            self.current
        };
        let active = self.documents.get(active_index);

        if !restoring && (new_note || ui.shortcut_pressed(Shortcut::command('n'))) {
            self.new_note(ui);
            return;
        }
        let save_as = save_as || ui.shortcut_pressed(Shortcut::command('s').shift());
        let save = !save_as && (save || ui.shortcut_pressed(Shortcut::command('s')));
        if open || ui.shortcut_pressed(Shortcut::command('o')) {
            ui.show_file_dialog("open", FileDialog::open_files().title("打开文件"));
        }
        if !self.workspace_pending() && ui.shortcut_pressed(Shortcut::command('o').shift()) {
            self.library.choose_folder(ui);
        }
        if let Some(doc) = active.filter(|doc| doc.saving.is_none() && doc.can_save()) {
            let conversion = doc.conversion_extension();
            if save_as || (save && (doc.untitled || conversion.is_some())) {
                let mut name = doc
                    .path
                    .file_stem()
                    .unwrap_or(doc.filename())
                    .to_os_string();
                let mut dialog = FileDialog::save_file().title(match (doc.untitled, conversion) {
                    (true, _) => "保存新文档",
                    (_, Some("docx")) => "另存为 Word 文档",
                    (_, Some("xlsx")) => "另存为 Excel 工作簿",
                    _ => "另存为",
                });
                if doc.untitled {
                    name.push(".md");
                    dialog = dialog.filter("Markdown / TXT", &["md", "txt"]);
                } else {
                    if conversion.is_none() {
                        name.push(" - 副本");
                    }
                    if let Some(extension) = conversion
                        .map(std::ffi::OsStr::new)
                        .or(doc.path.extension())
                    {
                        name.push(".");
                        name.push(extension);
                        if let Some(extension) = extension.to_str() {
                            dialog = dialog.filter(extension.to_ascii_uppercase(), &[extension]);
                        }
                    }
                    if let Some(parent) = doc.path.parent() {
                        dialog = dialog.directory(parent);
                    }
                }
                ui.show_file_dialog(
                    ("save-as", &doc.path),
                    dialog.file_name(name.to_string_lossy()),
                );
            }
        }
        if self.printing.is_none() && ui.shortcut_pressed(Shortcut::command('p')) {
            self.trigger_print(ui, active_index);
        }
        if let Some(doc) = self.documents.get_mut(active_index) {
            if save && !doc.untitled && doc.start_save(ui.waker(), None) {
                self.status = format!("正在保存 {}…", doc.filename().to_string_lossy());
                ui.request_repaint();
            }
            if doc.saving.is_none() && ui.shortcut_pressed(Shortcut::command('w')) {
                if doc.dirty() {
                    self.close = Some(Close::Tab(active_index));
                    ui.open_dialog("discard");
                } else {
                    self.close_tab(active_index, ui);
                }
            }
        }
    }

    fn trigger_print(&mut self, ui: &mut Ui<'_>, active_index: usize) {
        let active = self.documents.get(active_index);
        if let Some(source) = active.and_then(OpenDocument::print_pdf) {
            self.pdf_print = Some(print_settings::PrintSettings::new(source));
            ui.open_dialog("pdf-print");
        } else if let Some(job) = active.and_then(OpenDocument::print_job) {
            #[cfg(target_os = "linux")]
            {
                self.pending_print = Some(job);
                ui.open_dialog("print");
            }
            #[cfg(not(target_os = "linux"))]
            self.start_print(ui, job);
        }
    }

    fn receive_save_as(&mut self, ui: &mut Ui<'_>) {
        let selection = self.documents.iter().enumerate().find_map(|(index, doc)| {
            match ui.file_dialog_result(("save-as", &doc.path)) {
                Some([path]) => Some((index, path.to_path_buf())),
                _ => None,
            }
        });
        let Some((index, chosen)) = selection else {
            return;
        };
        let result = save_as_path(
            &self.documents[index].path,
            &chosen,
            self.documents[index].untitled,
            self.documents[index].conversion_extension(),
        )
        .and_then(|path| {
            if self.documents.iter().any(|other| {
                other.path == path
                    || other
                        .saving
                        .as_ref()
                        .and_then(|save| save.destination.as_ref())
                        == Some(&path)
            }) {
                return Err("目标文件已在另一个标签中打开或正在保存。".into());
            }
            if self.documents[index].start_save(ui.waker(), Some(path)) {
                Ok(())
            } else {
                Err("当前文件还不能另存。".into())
            }
        });
        self.status = match result {
            Ok(()) => "正在另存文件…".into(),
            Err(error) => format!("无法另存 · {error}"),
        };
        ui.request_repaint();
    }

    fn start_print(&mut self, ui: &Ui<'_>, job: print::Job) {
        self.print_task(ui, move || {
            print::submit(job).map(|sent| sent.then_some("已提交打印作业。"))
        });
    }

    fn print_task(
        &mut self,
        ui: &Ui<'_>,
        callback: impl FnOnce() -> Result<Option<&'static str>, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let wake = ui.waker();
        std::thread::spawn(move || {
            let _ = tx.send(callback());
            wake.wake();
        });
        self.printing = Some(rx);
    }

    fn print_dialog(&mut self, ui: &mut Ui<'_>) {
        if let Some(settings) = &mut self.pdf_print {
            if let Some((action, source, pages, settings)) = settings.show(ui) {
                match action {
                    print_settings::Action::Print(grayscale) => {
                        self.start_print(
                            ui,
                            print::Job::Pdf {
                                source,
                                pages,
                                settings,
                                grayscale,
                            },
                        );
                    }
                    print_settings::Action::Export(path) => self.print_task(ui, move || {
                        print::export_pdf(source, &pages, &settings, &path)
                            .map(|()| Some("已导出打印版 PDF。"))
                    }),
                }
            }
            if !ui.is_dialog_open("pdf-print") {
                self.pdf_print = None;
            }
        }
        if ui
            .alert_dialog("print", "发送到默认打印机？")
            .description("当前图像会适合一张纸。")
            .cancel("取消")
            .confirm("打印")
            .confirmed()
        {
            if let Some(job) = self.pending_print.take() {
                self.start_print(ui, job);
            }
        } else if !ui.is_dialog_open("print") {
            self.pending_print = None;
        }
    }

    fn workspace(&mut self, ui: &mut Ui<'_>) {
        if std::mem::take(&mut self.library.sidebar_requested) {
            self.library_open = true;
        }
        let active_index = if self.split_focus {
            self.split.unwrap_or(self.current)
        } else {
            self.current
        };
        let active_path = self.documents.get(active_index).map(|doc| doc.path.clone());
        let mut opened_from_sidebar = None;

        ui.row().fill().children(|ui| {
            if let Some(path) = self.library.show_sidebar(
                ui,
                active_path.as_deref(),
                self.library_open,
            ) {
                opened_from_sidebar = Some(path);
            }
            if self.library_open {
                ui.row().w(1).h_fill().bg(theme::LINE).children(|_| {});
            }
            ui.column().fill().bg(theme::PAPER).children(|ui| {
                self.main_area(ui, active_index);
            });
        });

        if let Some(path) = opened_from_sidebar {
            self.queued.push_back(path);
            ui.request_repaint();
        }
    }

    fn main_area(&mut self, ui: &mut Ui<'_>, active_index: usize) {
        if self.documents.is_empty() {
            let restoring = self.workspace_pending() || self.restore_layout.is_some();
            ui.column().fill().center().p(24).children(|ui| {
                // Emblem (.empty-emblem)
                ui.row()
                    .w(68)
                    .h(68)
                    .center()
                    .rounded(12)
                    .bg(theme::SURFACE)
                    .border(1, theme::LINE)
                    .shadow(8, 2, Color::hex(0x191816).alpha(0.06))
                    .children(|ui| {
                        ui.icon(IconName::FileText)
                            .size(30)
                            .text_color(theme::ACCENT);
                    });
                ui.row().h(16).children(|_| {});
                ui.heading("暂无打开的文档").text_color(theme::INK);
                ui.row().h(6).children(|_| {});
                ui.text("把文件拖到这里，或按 Ctrl + O 打开文件。")
                    .muted();
                ui.row().h(20).children(|_| {});
                ui.row().gap(8).children(|ui| {
                    if ui.button("选择本地文件…").primary().clicked() {
                        ui.show_file_dialog("open", FileDialog::open_files().title("打开文件"));
                    }
                    if ui
                        .button("打开文件夹…")
                        .outline()
                        .disabled(self.workspace_pending())
                        .clicked()
                    {
                        self.library_open = true;
                        self.library.choose_folder(ui);
                    }
                    if ui.button("新建随笔").ghost().disabled(restoring).clicked() {
                        self.new_note(ui);
                    }
                });
                ui.row().h(24).children(|_| {});
                ui.row().gap(6).children(|ui| {
                    for label in ["Markdown", "Office", "PDF", "CAD", "TIFF", "CSV / JSON"] {
                        ui.row()
                            .px(9)
                            .py(3)
                            .rounded(99)
                            .bg(theme::SIDEBAR)
                            .border(1, theme::LINE)
                            .children(|ui| {
                                ui.text(label).text_sm().muted();
                            });
                    }
                });
            });
            return;
        }

        // Document bar (.document-bar)
        let mut do_copy = false;
        let mut do_print = false;
        let mut do_merge = false;
        let mut do_export = false;
        if let Some(doc) = self.documents.get(active_index) {
            let badge = theme::format_badge(&doc.path, doc.untitled);
            let name = doc.filename().to_string_lossy();
            let dirty = if doc.saving.is_some() {
                " · 正在保存"
            } else if doc.dirty() {
                " · 未保存"
            } else {
                ""
            };
            let pdf = doc.can_export_pdf();
            let can_print = matches!(doc.content, Document::Preview(_) | Document::Tiff(_));
            let workbook_loaded = match &doc.content {
                Document::Workbook(book) => Some(book.loaded()),
                _ => None,
            };

            ui.row()
                .w_fill()
                .h(42)
                .px(16)
                .gap(8)
                .bg(theme::PAPER)
                .children(|ui| {
                    ui.row()
                        .px(7)
                        .py(2)
                        .rounded(5)
                        .bg(badge.bg)
                        .children(|ui| {
                            ui.text(&badge.label)
                                .text_sm()
                                .font_semibold()
                                .text_color(badge.fg);
                        });
                    ui.text(format_args!("{name}{dirty}"))
                        .font_semibold()
                        .text_color(theme::INK)
                        .truncate()
                        .w_fill();

                    if let Some(loaded) = workbook_loaded {
                        do_copy = ui
                            .button("复制选区")
                            .small()
                            .outline()
                            .disabled(!loaded)
                            .clicked();
                    }
                    if can_print {
                        do_print = ui
                            .button("打印")
                            .small()
                            .outline()
                            .disabled(self.printing.is_some())
                            .clicked();
                    }
                    if pdf {
                        do_merge = ui
                            .button("合并 PDF")
                            .small()
                            .outline()
                            .disabled(self.pdf_merge.is_some())
                            .clicked();
                        do_export = ui
                            .button("PDF 导出")
                            .small()
                            .outline()
                            .disabled(self.pdf_export.is_some())
                            .clicked();
                    }
                    if self.documents.len() > 1 {
                        let label = if self.split.is_some() {
                            "关闭分屏"
                        } else {
                            "并排查看"
                        };
                        if ui.button(label).ghost().small().clicked() {
                            self.split = if self.split.is_some() {
                                None
                            } else {
                                (0..self.documents.len()).find(|&index| index != self.current)
                            };
                        }
                        if let Some(index) = &mut self.split {
                            let names = self
                                .documents
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| *i != self.current)
                                .map(|(i, doc)| (i, doc.filename().to_string_lossy()))
                                .collect::<Vec<_>>();
                            ui.select(index, &names)
                                .small()
                                .w(170)
                                .aria_label("右侧文档");
                        }
                    }
                });
            ui.row().w_fill().h(1).bg(theme::LINE).children(|_| {});
        }

        if do_merge {
            if let Some(source) = self.documents.get(active_index).and_then(OpenDocument::print_pdf) {
                self.pdf_merge = Some(pdf_merge::MergeDialog::open(ui, source));
            }
        }
        if do_export {
            if let Some(source) = self.documents.get(active_index).and_then(OpenDocument::print_pdf) {
                self.pdf_export = Some(pdf_export::ExportDialog::open(ui, source));
            }
        }
        if do_print && self.printing.is_none() {
            self.trigger_print(ui, active_index);
        }
        if do_copy {
            if let Some(doc) = self.documents.get_mut(active_index) {
                if let Document::Workbook(book) = &mut doc.content {
                    self.status = book.copy(ui).unwrap_or_else(|e| e);
                }
                ui.request_repaint();
            }
        }

        let left = self.current;
        let find_shortcut = ui.shortcut_pressed(Shortcut::command('f'));
        if let Some(right) = self.split {
            let mut left_pressed = false;
            let mut right_pressed = false;
            let mut width = if self.split_width > 0.0 {
                self.split_width
            } else {
                ui.window_size().0 / 2.0
            };
            ui.resizable(&mut width)
                .min(270)
                .first(|ui| {
                    left_pressed = split_document(
                        ui,
                        left,
                        &mut self.documents[left],
                        &mut self.status,
                        find_shortcut && !self.split_focus,
                    )
                })
                .second(|ui| {
                    right_pressed = split_document(
                        ui,
                        right,
                        &mut self.documents[right],
                        &mut self.status,
                        find_shortcut && self.split_focus,
                    )
                });
            self.split_width = width;
            if (left_pressed || right_pressed) && self.split_focus != right_pressed {
                self.split_focus = right_pressed;
                ui.request_repaint();
            }
        } else {
            self.split_focus = false;
            document_ui(
                ui,
                left,
                &mut self.documents[left],
                &mut self.status,
                find_shortcut,
            );
        }
    }
}

fn split_document(
    ui: &mut Ui<'_>,
    index: usize,
    doc: &mut OpenDocument,
    status: &mut String,
    find_shortcut: bool,
) -> bool {
    let (_, pane) = ui
        .column()
        .fill()
        .children_with_response(|ui| document_ui(ui, index, doc, status, find_shortcut));
    pane.pressed()
}

fn document_ui(
    ui: &mut Ui<'_>,
    index: usize,
    doc: &mut OpenDocument,
    status: &mut String,
    find_shortcut: bool,
) {
    let tag = index as u32;
    ui.key(&doc.path, |ui| match &mut doc.content {
        Document::Workbook(book) => {
            if let Err(error) = book.ui(ui, tag, &doc.version, status, find_shortcut) {
                *status = error;
            }
        }
        Document::Csv(csv) => csv.show(ui, tag, &doc.path, &doc.version, status),
        Document::Text(text) => text.show(
            ui,
            (!doc.untitled).then_some(doc.path.as_path()),
            &doc.version,
            doc.saving.is_some(),
            find_shortcut,
        ),
        Document::PagedText(text) => text.show(ui, &doc.path, &doc.version, status, find_shortcut),
        Document::Preview(preview) => preview.show(ui, tag, find_shortcut),
        Document::Tiff(tiff) => tiff.show(ui, tag, &doc.path, &doc.version, status),
        Document::Office(office) => office.show(ui, &doc.path, &doc.version, find_shortcut),
        Document::Cad(cad) => cad.show(ui, tag),
        Document::Saving => {
            ui.column().fill().center().children(|ui| {
                ui.text(if doc.saving.is_some() {
                    "正在保存此文件…"
                } else {
                    "请重新打开此文件。"
                })
                .muted();
            });
        }
    });
}

impl App for Quireloft {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.restore_workspace(ui);
        if let Some(inbox) = &mut self.launch_inbox {
            match inbox.poll(ui.waker()) {
                Ok(Some(paths)) => {
                    self.queued.extend(paths);
                    ui.focus_window();
                }
                Ok(None) => {}
                Err(error) => {
                    self.status = format!("无法接收外部打开请求 · {error}");
                    self.launch_inbox = None;
                }
            }
        }
        self.receive_document(ui);
        for doc in &mut self.documents {
            if let Some(result) = doc.poll_save() {
                self.checkpoints.expedite();
                let name = doc.filename().to_string_lossy();
                self.status = match result {
                    Ok(true) => {
                        self.library.remember_file(&doc.path);
                        format!("已另存 {name}")
                    }
                    Ok(false) => format!("已保存 {name}"),
                    Err(error) => format!("无法保存 {name} · {error}"),
                };
            }
        }
        if let Some(printing) = &self.printing {
            match printing.try_recv() {
                Ok(result) => {
                    self.printing = None;
                    self.status = match result {
                        Ok(Some(message)) => message.into(),
                        Ok(None) => "已取消打印。".into(),
                        Err(error) => format!("打印或导出失败 · {error}"),
                    };
                }
                Err(TryRecvError::Disconnected) => {
                    self.printing = None;
                    self.status = "打印任务中断。".into();
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        self.print_dialog(ui);
        self.recover(ui);
        self.receive_save_as(ui);
        if let Some(paths) = ui.file_dialog_result("open") {
            self.queued.extend(paths.iter().cloned());
        }
        self.queued.extend(ui.dropped_files().iter().cloned());
        self.open_next(ui);

        if std::mem::take(&mut self.open_confirmation) {
            ui.open_dialog("discard");
        }
        if ui
            .alert_dialog("discard", "有未保存的更改")
            .description("继续后会丢弃关闭文件中的未保存修改。")
            .cancel("返回")
            .confirm("丢弃更改")
            .danger()
            .confirmed()
        {
            match self.close.take() {
                Some(Close::Tab(index)) => self.close_tab(index, ui),
                Some(Close::Window) => ui.close_window(),
                None => {}
            }
        } else if !ui.is_dialog_open("discard") {
            self.close = None;
        }

        let mut update = None;
        ui.column().fill().children(|ui| {
            self.app_bar(ui);
            self.workspace(ui);
            let mut released = false;
            for (index, document) in self.documents.iter_mut().enumerate() {
                if index != self.current && Some(index) != self.split {
                    match &mut document.content {
                        Document::Workbook(workbook) => {
                            released |= workbook.release_hidden(&document.version)
                        }
                        Document::Preview(preview) => released |= preview.release_hidden(),
                        Document::Office(office) => {
                            released |= office.release_hidden(&document.version)
                        }
                        Document::Tiff(tiff) => released |= tiff.release_hidden(),
                        Document::Text(text) => released |= text.release_hidden_preview(),
                        _ => {}
                    }
                }
            }
            if released {
                ui.request_repaint();
            }
            ui.row().w_fill().h(1).bg(theme::LINE).children(|_| {});
            ui.row()
                .w_fill()
                .h(30)
                .px(14)
                .bg(theme::SURFACE)
                .children(|ui| {
                    ui.text(&self.status).text_sm().muted().w_fill();
                    self.app_icon.toolbar(ui);
                    update = self.updater.show(ui);
                });
        });
        if let Some(update) = update {
            // CPUI's programmatic close bypasses close_requested.
            if self.store.is_some()
                && !self.session_write_failed
                && self.close_requested(ui.window())
            {
                if let Ok(mut pending) = self.restart.lock() {
                    *pending = Some(update);
                    ui.close_window();
                }
                return;
            }
            if self.store.is_none() || self.session_write_failed {
                self.status = "无法保存工作区，请处理后再更新。".into();
            }
            self.updater.restore(update);
        }
        if self.app_icon.show(ui) {
            if self.store.is_some()
                && !self.session_write_failed
                && self.close_requested(ui.window())
            {
                self.restart_for_icon.store(true, Ordering::Relaxed);
                ui.close_window();
                return;
            }
            self.app_icon.report(if self.session_write_failed {
                "无法保存工作区，请保存后再重启。"
            } else {
                "还有文档操作在进行，完成后可以重启。"
            });
        }
        if let Some(merge) = &mut self.pdf_merge {
            if let Some(path) = merge.show(ui) {
                self.status = format!("已保存合并 PDF · {}", path.display());
                ui.request_repaint();
            }
            if !merge.active(ui) {
                self.pdf_merge = None;
            }
        }
        if let Some(export) = &mut self.pdf_export {
            if let Some(status) = export.show(ui) {
                self.status = status;
            }
            if !export.active(ui) {
                self.pdf_export = None;
            }
        }
        self.checkpoint(ui);
    }

    fn paint(&mut self, tag: u32, frame: &mut Frame<'_>, rect: Rect) {
        match self
            .documents
            .get_mut(tag as usize)
            .map(|doc| &mut doc.content)
        {
            Some(Document::Workbook(book)) => {
                if let Err(error) = book.paint(frame, rect) {
                    self.status = error;
                }
            }
            Some(Document::Csv(csv)) => csv.paint(frame, rect),
            Some(Document::Preview(preview)) => preview.paint(frame, rect),
            Some(Document::Cad(cad)) => cad.paint(frame, rect),
            Some(Document::Tiff(tiff)) => tiff.paint(frame, rect),
            _ => {}
        }
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        if self
            .pdf_export
            .as_ref()
            .is_some_and(pdf_export::ExportDialog::busy)
        {
            self.status = "正在导出 PDF，请等待完成或停止导出。".into();
            return false;
        }
        if self.documents.iter().any(|doc| doc.saving.is_some()) {
            self.status = "正在保存文件，请稍候再关闭窗口。".into();
            return false;
        }
        if self.workspace_pending() || self.restore_layout.is_some() {
            self.status = "正在恢复工作区，请稍候。".into();
            return false;
        }
        if self.loading.is_some()
            || !self.queued.is_empty()
            || self
                .launch_inbox
                .as_ref()
                .is_some_and(|inbox| inbox.pending().unwrap_or(false))
        {
            self.status = "正在打开文件，请稍候再关闭窗口。".into();
            return false;
        }
        if let Some(store) = self.store.as_ref().filter(|_| !self.session_write_failed) {
            if self.checkpoints.writing() {
                self.status = "正在保存工作区草稿，请稍候再关闭窗口。".into();
                return false;
            }
            match store.save(&self.session_snapshot()) {
                Ok(()) => return true,
                Err(error) => {
                    self.status = format!("无法保存工作区 · {error}");
                    self.session_write_failed = true;
                    return false;
                }
            }
        }
        if self.documents.iter().any(OpenDocument::dirty) {
            self.close = Some(Close::Window);
            self.open_confirmation = true;
            false
        } else {
            true
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut paths = launch::paths()
        .unwrap_or_else(|_| std::env::args_os().skip(1).map(PathBuf::from).collect());
    let mut store = Store::open();
    if matches!(store, Ok(None)) {
        if let Some(directory) = session::app_directory() {
            match launch::forward(&directory, &paths) {
                Ok(request) => {
                    // If the primary exited during delivery, adopt the workspace
                    // and let its new watcher process the still-published request.
                    if request.exists() {
                        store = Store::open();
                        if matches!(store, Ok(Some(_))) {
                            paths.clear();
                        } else {
                            return Ok(());
                        }
                    } else {
                        return Ok(());
                    }
                }
                Err(error) => store = Err(error),
            }
        }
    }
    let app = Quireloft::start(paths, store);
    let restart = Arc::clone(&app.restart);
    let restart_for_icon = Arc::clone(&app.restart_for_icon);
    cpui::run(
        theme::apply_fonts(
            Options::new(WINDOW_TITLE)
                .size(1100, 760)
                .min_size(600, 440)
                .themes(theme::light(), theme::dark())
                .icon(app.app_icon.startup_bitmap()),
        ),
        app,
    )?;
    if restart_for_icon.load(Ordering::Relaxed) {
        std::process::Command::new(std::env::current_exe()?).spawn()?;
    } else {
        update::restart_after_exit(restart);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_as_uses_the_converted_office_extension() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("旧版清单.xls");
        let chosen = dir.path().join("新清单");
        assert_eq!(
            save_as_path(&source, &chosen, false, Some("xlsx"))
                .unwrap()
                .file_name()
                .unwrap(),
            "新清单.xlsx"
        );
        assert!(save_as_path(&source, &source, false, Some("xlsx")).is_err());
    }

    #[test]
    fn restores_an_untitled_document_without_a_source_file() {
        let dir = tempfile::tempdir().unwrap();
        let name = dir.path().join("未命名-1.md");
        let mut doc = OpenDocument::new_note(name.clone(), None).unwrap();
        let Document::Text(text) = &mut doc.content else {
            panic!("expected a text document");
        };
        text.text.push_str("# 尚未保存\n");
        let json = serde_json::to_vec(&doc.snapshot()).unwrap();
        let entry: Entry = serde_json::from_slice(&json).unwrap();
        assert!(entry.has_draft() && entry.draft.is_none());
        assert!(!name.exists());

        let Opened::Document(doc) = open_entry(&entry, &[]).unwrap() else {
            panic!("expected a restored document");
        };
        assert!(doc.untitled && doc.dirty());
        let Document::Text(text) = doc.content else {
            panic!("expected a text document");
        };
        assert_eq!(text.text, "# 尚未保存\n");
        assert_eq!(
            save_as_path(&name, &dir.path().join("saved"), true, None)
                .unwrap()
                .file_name()
                .unwrap(),
            "saved.md"
        );
        assert!(save_as_path(&name, &dir.path().join("saved.xlsx"), true, None).is_err());
    }
}
