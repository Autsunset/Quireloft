#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use crate::locale::{localized, tr};
mod app_icon;
mod cad_document;
mod cell_editor;
mod code_editor;
mod csv_document;
mod document_controls;
mod document_zoom;
mod editor_find;
mod encoding;
mod files;
mod grid;
mod html_preview;
mod json_view;
mod launch;
mod library;
mod library_actions;
mod locale;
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
mod picker;
mod preview;
mod print;
mod print_settings;
mod print_table;
mod session;
mod settings;
mod sheet_document;
mod source_code;
mod svg_view;
mod text_document;
mod text_find;
mod text_tools;
mod theme;
mod tiff_document;
mod update;
#[cfg(windows)]
mod windows_window;
mod word_editor;
mod word_layout;
mod workbook;
mod workspace;
mod workspace_view;

use cad_document::CadDocument;
use cpui::{
    App, AppControl, Bitmap, FileDialog, Frame, IconName, Key, Motion, Options, Rect, Shortcut, Ui,
    Window,
};
use csv_document::CsvDocument;
use document_zoom::ZoomAction;
use files::{FileVersion, SaveTarget};
use library::Library;
use office_document::OfficeDocument;
use paged_text::PagedText;
use preview::Preview;
use session::{Changes, Checkpoints, Draft, Entry, Layout, Session, Store};
use settings::{Preferences, SettingsPage};
use sheet_document::SheetDocument;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use text_document::TextDocument;
use tiff_document::ScientificTiff;
use workspace::{Axis, Pane, Side, Workspace};
use workspace_view::Docking;

const SETTINGS: &str = "settings";

const WINDOW_TITLE: &str = "Quireloft";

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
    zoom: f32,
    zoom_action: Option<ZoomAction>,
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
                Err(tr("当前文件无法保存。").into())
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
            zoom: 1.0,
            zoom_action: None,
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
                Some(Changes::FormattedPagedText(draft) | Changes::FormattedCsv(draft)) => {
                    Some(draft.source_encoding)
                }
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
                _ => Document::Csv(Box::new(CsvDocument::open_as(&path, &extension, encoding)?)),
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
            zoom: 1.0,
            zoom_action: None,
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
                    .unwrap_or_else(|_| Err(tr("保存任务异常中断。").into()));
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
                    tr("保存任务没有返回文档。请重新打开文件。")
                } else {
                    tr("保存任务已中断。当前编辑仍保留。")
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
            Document::Csv(csv) => csv.can_save(),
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
                Document::Csv(csv) => Changes::FormattedCsv(csv.draft()),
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
                Document::Csv(csv) => Some(csv.source_encoding()),
                _ => None,
            },
        }
    }

    fn can_print(&self) -> bool {
        match &self.content {
            Document::Workbook(book) => book.loaded(),
            Document::Csv(csv) => csv.can_save(),
            Document::Office(_) => true,
            Document::Preview(preview) => {
                preview.can_print_pdf_file() || preview.current_bitmap().is_some()
            }
            Document::Tiff(tiff) => tiff.current_bitmap().is_some(),
            _ => false,
        }
    }

    fn print_job(&self) -> Option<print::Prepare> {
        let title = self.filename().to_string_lossy().into_owned();
        let version = self.version.clone();
        let job: print::Prepare = match &self.content {
            Document::Workbook(book) if book.loaded() => book.prepare_print(version, title),
            Document::Csv(csv) if csv.can_save() => {
                csv.prepare_print(self.path.clone(), version, title)
            }
            Document::Office(office) => office.prepare_print(self.path.clone(), version, title),
            Document::Preview(preview) => {
                if let Some(pdf) = preview.pdf_source() {
                    Box::new(move || Ok(print::Source::file(pdf)))
                } else {
                    let pixels = preview.current_bitmap()?;
                    Box::new(move || Ok(print::Source::image(title, pixels)))
                }
            }
            Document::Tiff(tiff) => {
                let pixels = tiff.current_bitmap()?;
                Box::new(move || Ok(print::Source::image(title, pixels)))
            }
            _ => return None,
        };
        Some(job)
    }

    fn can_export_pdf(&self) -> bool {
        matches!(&self.content, Document::Preview(preview) if preview.can_print_pdf_file())
    }

    fn print_pdf(&self) -> Option<pdf_source::PdfSource> {
        match &self.content {
            Document::Preview(preview) => preview.pdf_source(),
            _ => None,
        }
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
            (Document::Text(text), Changes::Text(value)) => text.restore_text(value),
            (Document::Text(text), Changes::FormattedText(draft)) => text.restore(draft),
            (Document::PagedText(text), Changes::PagedText(edits)) => {
                text.restore(&self.path, edits)
            }
            (Document::PagedText(text), Changes::FormattedPagedText(draft)) => {
                text.restore_format(&self.path, draft)
            }
            (Document::Csv(csv), Changes::Csv(edits)) => csv.restore(&self.path, edits),
            (Document::Csv(csv), Changes::FormattedCsv(edits)) => {
                csv.restore_format(&self.path, edits)
            }
            _ => Err(tr("草稿与原件的格式不一致。").into()),
        }
    }
}

fn save_as_path(
    source: &Path,
    chosen: &Path,
    untitled: bool,
    conversion: Option<&str>,
) -> Result<PathBuf, String> {
    let mut name = chosen
        .file_name()
        .ok_or(tr("请输入文件名。"))?
        .to_os_string();
    if untitled {
        match chosen.extension() {
            Some(ext) if ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("txt") => {}
            Some(_) => return Err(tr("请输入 .md 或 .txt 文件名。").into()),
            None => name.push(".md"),
        }
    } else if let Some(extension) = conversion.map(std::ffi::OsStr::new).or(source.extension()) {
        if let Some(chosen_ext) = chosen.extension() {
            if !chosen_ext.eq_ignore_ascii_case(extension) {
                return Err(localized!(
                    "请保留 .{} 扩展名。",
                    "Keep the .{} extension.",
                    "請保留 .{} 擴展名。",
                    extension.to_string_lossy()
                ));
            }
        } else {
            name.push(".");
            name.push(extension);
        }
    } else if chosen.extension().is_some() {
        return Err(tr("请选择不带扩展名的文件名。").into());
    }
    let parent = chosen.parent().ok_or(tr("无法确定目标文件夹。"))?;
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
        return Err(tr("目标文件已存在，请选择新的文件名。").into());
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
    Document(Box<OpenDocument>),
}

fn open_entry(entry: &Entry) -> Result<Opened, String> {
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
        return Err(tr("此路径不是普通文件。").into());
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
    panes: Workspace,
    docking: Docking,
    picker: picker::Picker,
    reveal_tab: bool,
    tab_scroll: Option<cpui::Response>,
    tab_viewport: Rect,
    settings_page: SettingsPage,
    preferences: Preferences,
    settings_query: String,
    system_reduced_motion: bool,
    #[cfg(windows)]
    window_frame: Option<bool>,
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
    opening_browser: Option<Receiver<std::io::Result<()>>>,
    printing: Option<Receiver<Result<Option<&'static str>, String>>>,
    preparing_print: Option<Receiver<Result<print::Source, String>>>,
    print_settings: Option<print_settings::PrintSettings>,
    pdf_merge: Option<pdf_merge::MergeDialog>,
    pdf_export: Option<pdf_export::ExportDialog>,
    queued: VecDeque<PathBuf>,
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
    fn hide_html_previews(&mut self) {
        for document in &mut self.documents {
            if let Document::Text(text) = &mut document.content {
                text.hide_html_preview();
            }
        }
    }

    fn sync_html_previews(&mut self, app: &mut AppControl<'_>) {
        // WebView2 initialization can pump Windows messages. Keep it outside
        // CPUI's UI traversal and apply the latest native bounds here.
        let mut redraw = false;
        for document in &mut self.documents {
            if let Document::Text(text) = &mut document.content {
                redraw |= text.update_html_preview();
            }
        }
        if redraw {
            app.waker().wake();
        }
    }

    fn new_note(&mut self, ui: &mut Ui<'_>) {
        let path = loop {
            self.next_note += 1;
            let path = PathBuf::from(localized!(
                "未命名-{}.md",
                "Untitled-{}.md",
                "未命名-{}.md",
                self.next_note
            ));
            if !self.documents.iter().any(|doc| doc.path == path)
                && !self.restore_tabs.iter().any(|entry| entry.path == path)
            {
                break path;
            }
        };
        match OpenDocument::new_note(path, None) {
            Ok(doc) => {
                self.panes.add(self.documents.len());
                self.documents.push(doc);
                self.reveal_tab = true;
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
        #[cfg(windows)]
        {
            app.system_reduced_motion = windows_window::reduce_motion();
        }
        match store {
            Ok(Some(store)) => {
                app.preferences = Preferences::load(store.directory());
                app.library_open = app.preferences.show_library;
                app.launch_inbox = Some(launch::Inbox::new(store.directory()));
                app.store = Some(Arc::new(store));
            }
            Ok(None) => {
                if let Some(directory) = session::app_directory() {
                    app.preferences = Preferences::load(&directory);
                    app.library_open = app.preferences.show_library;
                }
            }
            Err(error) => {
                app.status = localized!(
                    "无法保存工作区 · {error}",
                    "Could not save workspace · {error}",
                    "無法保存工作區 · {error}"
                )
            }
        }
        app.preferences.language.activate();
        if let Ok(error) = std::env::var("QUIRELOFT_UPDATE_ERROR") {
            app.updater.report(error);
        } else if app.store.is_some() && app.updater.supported() {
            if let Some(error) = update::take_error() {
                app.updater.report(error);
            }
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
            self.status = tr("正在读取工作区…").into();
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
            Err(TryRecvError::Disconnected) => {
                Err(std::io::Error::other(tr("工作区读取任务已中断")))
            }
        };
        self.loading_workspace = None;
        self.workspace_loaded = true;
        match result {
            Ok((session, notices)) => {
                self.checkpoints
                    .restore(session.tabs.iter().any(Entry::has_draft));
                let mut library = session.library.unwrap_or_default();
                if self.preferences.restore_workspace {
                    self.restore_tabs = session.tabs.into();
                    self.restore_layout = Some(session.layout);
                    self.recovery = session.recovery;
                } else {
                    self.recovery = session.recovery;
                    self.recovery
                        .extend(session.tabs.into_iter().filter(Entry::has_draft));
                    library.forget_folders();
                }
                self.library.restore(library);
                self.restore_errors = notices;
            }
            Err(error) => {
                self.status = localized!(
                    "无法读取工作区，现有记录已保留 · {error}",
                    "Could not read workspace. Existing records were kept · {error}",
                    "無法讀取工作區，現有記錄已保留 · {error}"
                );
                self.session_write_failed = true;
            }
        }
    }

    fn workspace_pending(&self) -> bool {
        self.store.is_some() && !self.workspace_loaded
    }

    fn reduce_motion(&self) -> bool {
        self.preferences.reduce_motion || self.system_reduced_motion
    }

    fn session_snapshot(&self) -> Session {
        let path = |index: usize| self.documents[index].path.clone();
        let active_occurrence = self
            .panes
            .active
            .and_then(|index| self.documents.get(index).map(|doc| (&doc.path, index)))
            .map_or(0, |(path, index)| {
                self.documents[..index]
                    .iter()
                    .filter(|doc| doc.path == *path)
                    .count()
            });
        Session {
            tabs: self
                .panes
                .tabs
                .iter()
                .map(|&index| self.documents[index].snapshot())
                .collect(),
            recovery: self.recovery.clone(),
            layout: Layout {
                active: self.panes.active.map(path),
                active_occurrence,
                panes: self.panes.snapshot(path),
                ..Layout::default()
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
            self.status = localized!(
                "无法自动保存工作区草稿 · {error}",
                "Could not autosave workspace drafts · {error}",
                "無法自動保存工作區草稿 · {error}"
            );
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
        ui.dialog("recovery")
            .title(tr("待恢复草稿"))
            .children(|ui| {
                ui.text(tr("原件缺失或已更改。可以先导出草稿。")).muted();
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
                        if ui.button(tr("导出")).outline().clicked() {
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
                    .title(tr("导出草稿"))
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
                    Ok(()) => tr("已导出草稿。").into(),
                    Err(error) => localized!(
                        "无法导出草稿，请选择新文件名 · {error}",
                        "Could not export draft. Choose a new file name · {error}",
                        "無法導出草稿，請選擇新文件名 · {error}"
                    ),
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
            let path = &entry.path;
            let filename = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            let (tx, rx) = mpsc::channel();
            let wake = ui.waker();
            std::thread::spawn(move || {
                let result = open_entry(&entry).map_err(|e| {
                    localized!(
                        "无法打开 {} · {e}",
                        "Could not open {} · {e}",
                        "無法打開 {} · {e}",
                        entry.path.display()
                    )
                });
                let _ = tx.send((entry, result));
                wake.wake();
            });
            self.loading = Some(rx);
            self.status = localized!(
                "正在打开 {filename}…",
                "Opening {filename}…",
                "正在打開 {filename}…"
            );
            break;
        }
    }

    fn finish_restore(&mut self) {
        let Some(layout) = self.restore_layout.take() else {
            return;
        };
        let active = layout.active.as_ref().and_then(|path| {
            self.documents
                .iter()
                .enumerate()
                .filter(|(_, doc)| &doc.path == path)
                .nth(layout.active_occurrence)
                .map(|(index, _)| index)
        });
        let right = layout
            .right
            .as_ref()
            .and_then(|path| self.documents.iter().position(|doc| &doc.path == path));
        let mut occurrences = std::collections::HashMap::<PathBuf, usize>::new();
        let index = |path: PathBuf| {
            let occurrence = occurrences.entry(path.clone()).or_default();
            let result = self
                .documents
                .iter()
                .enumerate()
                .filter(|(_, doc)| doc.path == path)
                .nth(*occurrence)
                .map(|(index, _)| index);
            *occurrence += 1;
            result
        };
        self.panes.restore(
            layout.panes,
            active,
            right,
            layout.width,
            layout.focus_right,
            index,
        );
        self.reveal_tab = true;
        self.status = std::mem::take(&mut self.restore_errors).join("；");
    }

    fn receive_document(&mut self, ui: &mut Ui<'_>) {
        let Some(rx) = &self.loading else { return };
        let (mut entry, result) = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.loading = None;
                self.status = tr("文件加载中断。").into();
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
            Ok(Opened::Document(mut doc)) => {
                self.library.open_succeeded(&entry.path);
                if let Some(draft) = &entry.draft {
                    match doc.restore(draft) {
                        Ok(()) => entry.draft = None,
                        Err(error) => self.restore_errors.push(localized!(
                            "{} 的草稿仍在恢复记录中 · {error}",
                            "Draft for {} remains in recovery · {error}",
                            "{} 的草稿仍在恢復記錄中 · {error}",
                            doc.filename().to_string_lossy()
                        )),
                    }
                }
                self.panes.add(self.documents.len());
                self.reveal_tab = true;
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

    fn close_tab(&mut self, index: usize, ui: &mut Ui<'_>) {
        if self.documents[index].saving.is_some() {
            return;
        }
        if self.documents[index].dirty() || self.checkpoints.should_clear() {
            self.checkpoints.expedite();
        }
        self.documents.remove(index);
        self.panes.close_tab(index);
        self.docking.cancelled();
        self.reveal_tab = true;
        self.status.clear();
        ui.request_repaint();
    }

    fn select_tab(&mut self, index: usize) {
        if self.panes.active != Some(index) {
            match &mut self.documents[index].content {
                Document::Text(text) => text.focus_code(),
                Document::PagedText(text) => text.focus_code(),
                _ => {}
            }
        }
        self.panes.select(index);
        self.reveal_tab = true;
        self.status.clear();
    }

    fn toolbar(&mut self, ui: &mut Ui<'_>, sidebar_width: f32) {
        use theme::icon_action;

        let theme = ui.theme();
        let restoring = self.workspace_pending() || self.restore_layout.is_some();
        let can_save = self
            .panes
            .active
            .and_then(|index| self.documents.get(index))
            .is_some_and(|doc| doc.saving.is_none() && doc.can_save());
        let recovery = !self.recovery.is_empty();
        let actions_width = if recovery { 138.0 } else { 109.0 };
        let inset = if ui.window_maximized() { 0. } else { 6. };
        let (new_note, save, save_as, close) = ui
            .row()
            .w_fill()
            .h(42)
            .px(inset)
            .gap(0)
            .bg(theme.muted)
            .drag_window()
            .children(|ui| {
                let (save, save_as) = ui
                    .row()
                    .w(sidebar_width.max(actions_width))
                    .h_fill()
                    .px(7)
                    .gap(3)
                    .children(|ui| {
                        let (sidebar_label, sidebar_icon) = if self.library_open {
                            (tr("收起文件栏"), IconName::Sidebar)
                        } else {
                            (tr("显示文件栏"), IconName::SidebarCollapsed)
                        };
                        if icon_action(ui, sidebar_icon, sidebar_label, !self.workspace_pending())
                            .clicked()
                        {
                            self.library_open = !self.library_open;
                            ui.request_repaint();
                        }
                        ui.row().w(1).h(16).bg(theme.border).children(|_| {});
                        let save = icon_action(ui, IconName::Save, tr("保存 (Ctrl+S)"), can_save)
                            .clicked();
                        let save_as = icon_action(
                            ui,
                            IconName::Download,
                            tr("另存为 (Ctrl+Shift+S)"),
                            can_save,
                        )
                        .clicked();
                        if recovery
                            && icon_action(ui, IconName::History, tr("待恢复草稿"), true).clicked()
                        {
                            ui.open_dialog("recovery");
                        }
                        (save, save_as)
                    });
                self.tab_strip(ui);
                let new_note =
                    icon_action(ui, IconName::Plus, tr("新建文档 (Ctrl+N)"), !restoring).clicked();
                self.tab_switcher(ui);
                ui.row().w(7).h_fill().drag_window().children(|_| {});
                if icon_action(ui, IconName::Minus, tr("最小化窗口"), true).clicked() {
                    ui.minimize_window();
                }
                let maximized = ui.window_maximized();
                let (label, icon) = if maximized {
                    (tr("还原窗口"), IconName::WindowRestore)
                } else {
                    (tr("最大化窗口"), IconName::WindowMaximize)
                };
                if icon_action(ui, icon, label, true).clicked() {
                    ui.set_window_maximized(!maximized);
                }
                let close = icon_action(ui, IconName::Close, tr("关闭窗口"), true).clicked();
                (new_note, save, save_as, close)
            });

        if close {
            if self.close_requested(ui.window()) {
                ui.close_window();
            }
            ui.request_repaint();
            return;
        }
        let previous = ui.shortcut_pressed(Shortcut::command(Key::Tab).shift());
        if previous || ui.shortcut_pressed(Shortcut::command(Key::Tab)) {
            let tabs = &self.panes.tabs;
            if let Some(current) = tabs.iter().position(|&tab| Some(tab) == self.panes.active) {
                let step = if previous { tabs.len() - 1 } else { 1 };
                self.select_tab(tabs[(current + step) % tabs.len()]);
                ui.request_repaint();
            }
        }

        let Some(active_index) = self.panes.active else {
            if !restoring && (new_note || ui.shortcut_pressed(Shortcut::command('n'))) {
                self.new_note(ui);
            }
            self.open_shortcuts(ui);
            return;
        };
        if !restoring && (new_note || ui.shortcut_pressed(Shortcut::command('n'))) {
            self.new_note(ui);
            return;
        }
        let save_as = save_as || ui.shortcut_pressed(Shortcut::command('s').shift());
        let save = !save_as && (save || ui.shortcut_pressed(Shortcut::command('s')));
        self.open_shortcuts(ui);
        if let Some(doc) = self
            .documents
            .get(active_index)
            .filter(|doc| doc.saving.is_none() && doc.can_save())
        {
            let conversion = doc.conversion_extension();
            if save_as || (save && (doc.untitled || conversion.is_some())) {
                let mut name = doc
                    .path
                    .file_stem()
                    .unwrap_or(doc.filename())
                    .to_os_string();
                let mut dialog = FileDialog::save_file().title(match (doc.untitled, conversion) {
                    (true, _) => tr("保存新文档"),
                    (_, Some("docx")) => tr("另存为 Word 文档"),
                    (_, Some("xlsx")) => tr("另存为 Excel 工作簿"),
                    _ => tr("另存为"),
                });
                if doc.untitled {
                    name.push(".md");
                    dialog = dialog.filter("Markdown / TXT", &["md", "txt"]);
                } else {
                    if conversion.is_none() {
                        name.push(tr(" - 副本"));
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
                self.status = localized!(
                    "正在保存 {}…",
                    "Saving {}…",
                    "正在保存 {}…",
                    doc.filename().to_string_lossy()
                );
                ui.request_repaint();
            }
        }
        if ui.shortcut_pressed(Shortcut::command('w')) {
            self.request_tab_close(active_index, ui);
        }
    }

    fn open_shortcuts(&mut self, ui: &mut Ui<'_>) {
        if !self.workspace_pending() && ui.shortcut_pressed(Shortcut::command('o').shift()) {
            self.picker.folder(ui, self.library.folder());
        } else if ui.shortcut_pressed(Shortcut::command('o')) {
            self.picker.files(ui);
        }
    }

    fn request_tab_close(&mut self, index: usize, ui: &mut Ui<'_>) {
        if self.documents[index].saving.is_some() {
            return;
        }
        if self.documents[index].dirty() {
            self.close = Some(Close::Tab(index));
            ui.open_dialog("discard");
        } else {
            self.close_tab(index, ui);
        }
    }

    fn tab_strip(&mut self, ui: &mut Ui<'_>) {
        use workspace_view::{tab_span, TAB_GAP, TAB_PADDING, TAB_WIDTH};

        let count = self.panes.tabs.len();
        if count == 0 {
            self.tab_scroll = None;
            self.tab_viewport = Rect::default();
            self.docking
                .layout_tabs(Rect::default(), 0., 0, ui.elapsed());
            ui.row().w_fill().h_fill().drag_window().children(|_| {});
            return;
        }
        let theme = ui.theme();
        let visible = self.panes.visible();
        let reveal = std::mem::take(&mut self.reveal_tab);
        let moving = self.docking.moving(ui);
        let dragged = self.docking.dragged_in_strip(ui);
        let mut select = None;
        let mut close = None;
        let ((remaining, target), strip) = ui
            .stack()
            .w_fill()
            .h(38)
            .overflow_hidden()
            .drag_window()
            .children_with_response(|ui| {
                let old_offset = self
                    .tab_scroll
                    .as_ref()
                    .map_or(0., |scroll| ui.scroll_offset(scroll));
                let width = ui.available_width();
                let max_offset = (tab_span(count) + 2. * TAB_PADDING - width).max(0.);
                let offset = old_offset.min(max_offset);
                let target = if reveal && !moving {
                    self.panes
                        .tabs
                        .iter()
                        .position(|&tab| Some(tab) == self.panes.active)
                        .map_or(offset, |slot| {
                            workspace_view::reveal_tab(slot, offset, width)
                        })
                        .clamp(0., max_offset)
                } else {
                    offset
                };
                let range = workspace_view::visible_tabs(count, target, width);
                let (_, scroll) = ui
                    .scroll()
                    .flex_row()
                    .w_fill()
                    .h(38)
                    .px(TAB_PADDING)
                    .gap(TAB_GAP)
                    .bg(theme.muted)
                    .children_with_response(|ui| {
                        if range.start != 0 {
                            ui.row().w(tab_span(range.start)).h(30).children(|_| {});
                        }
                        for slot in range.clone() {
                            let index = self.panes.tabs[slot];
                            let doc = &self.documents[index];
                            let offset = self.docking.tab_offset(ui, index)
                                + self.docking.tab_destination_offset(slot);
                            ui.key((&doc.path, index), |ui| {
                                let (_, slot) =
                                    ui.row().w(TAB_WIDTH).h(30).children_with_response(|ui| {
                                        ui.row()
                                            .w_fill()
                                            .h_fill()
                                            .offset(offset, 0.)
                                            .opacity(if dragged == Some(index) { 0.22 } else { 1. })
                                            .children(|ui| {
                                                let (tab, dismiss) = tab_card(
                                                    ui,
                                                    doc,
                                                    self.panes.active == Some(index),
                                                    visible.contains(&index),
                                                    false,
                                                );
                                                self.docking.begin(ui, &tab, index, false);
                                                if tab.hovered() && !ui.input().down {
                                                    ui.tooltip(
                                                        &tab,
                                                        library::display_path(&doc.path),
                                                    );
                                                }
                                                if tab.clicked() && !self.docking.moving(ui) {
                                                    select = Some(index);
                                                }
                                                if tab.middle_clicked()
                                                    || dismiss.middle_clicked()
                                                    || dismiss.clicked()
                                                {
                                                    close = Some(index);
                                                }
                                            });
                                    });
                                if slot.middle_clicked() {
                                    close = Some(index);
                                }
                            });
                        }
                        if range.end < count {
                            ui.row()
                                .w(tab_span(count - range.end))
                                .h(30)
                                .children(|_| {});
                        }
                    });
                self.tab_scroll = Some(scroll);
                if (target - old_offset).abs() > 0.5 {
                    ui.set_scroll_offset(&scroll, target);
                    ui.request_repaint();
                }
                workspace_view::tab_fade(ui, theme.muted, target, false);
                let remaining = max_offset - target;
                workspace_view::tab_fade(ui, theme.muted, remaining, true);
                (remaining, target)
            });
        let viewport = strip.rect();
        if (viewport.w - self.tab_viewport.w).abs() > 0.5 {
            self.reveal_tab |= reveal;
            ui.request_repaint();
        }
        self.tab_viewport = viewport;
        self.docking
            .layout_tabs(viewport, target, count, ui.elapsed());
        if let Some(scroll) = self.tab_scroll.filter(|_| target > 0. || remaining > 0.) {
            self.docking.scroll_tabs(ui, &scroll);
        }
        if let Some(index) = select {
            self.select_tab(index);
            ui.request_repaint();
        }
        if let Some(index) = close {
            self.request_tab_close(index, ui);
        }
    }

    fn tab_switcher(&mut self, ui: &mut Ui<'_>) {
        let trigger = theme::icon_action(
            ui,
            IconName::ChevronDown,
            tr("所有标签页"),
            !self.panes.tabs.is_empty(),
        );
        let height = (ui.window_size().1 - 96.).clamp(58., 406.);
        let width = (ui.window_size().0 - 24.).clamp(120., 327.);
        let selection = ui
            .popover(&trigger)
            .align(cpui::Align::End)
            .w(width)
            .children(|ui| {
                let theme = ui.theme();
                let tabs = &self.panes.tabs;
                let mut selection = None;
                let list = ui
                    .list(tabs.len())
                    .row_height(29)
                    .h((tabs.len() as f32 * 29.).min(height))
                    .show(|ui, slot| {
                        let index = tabs[slot];
                        let doc = &self.documents[index];
                        let name = doc.filename().to_string_lossy();
                        let active = self.panes.active == Some(index);
                        let response = ui.key((&doc.path, index), |ui| {
                            ui.stack().w_fill().h(26).children(|ui| {
                                let hit = ui
                                    .button("")
                                    .small()
                                    .ghost()
                                    .w_fill()
                                    .aria_label(&*name)
                                    .response();
                                ui.row().w_fill().h(26).px(6).gap(7).children(|ui| {
                                    ui.row().w(14).center().children(|ui| {
                                        if active {
                                            ui.icon(IconName::Check)
                                                .size(13)
                                                .text_color(theme.accent);
                                        }
                                    });
                                    theme::file_icon(ui, &doc.path, false);
                                    let label = ui.text(&*name).text_sm().truncate().w_fill();
                                    if active {
                                        label.font_semibold();
                                    }
                                });
                                hit
                            })
                        });
                        if response.hovered() {
                            ui.tooltip(&response, library::display_path(&doc.path));
                        }
                        if response.clicked() {
                            selection = Some(index);
                        }
                    });
                if trigger.clicked() {
                    if let Some(slot) = tabs
                        .iter()
                        .position(|&index| Some(index) == self.panes.active)
                    {
                        ui.scroll_to_row(&list, slot);
                    }
                }
                if selection.is_some() {
                    ui.close_popover();
                }
                selection
            })
            .flatten();
        if let Some(index) = selection {
            self.select_tab(index);
            ui.request_repaint();
        }
    }

    fn draw_dragged_tab(&self, ui: &mut Ui<'_>) {
        let Some((index, x, y, in_strip)) = self.docking.drag_card(ui) else {
            return;
        };
        let doc = &self.documents[index];
        // Keep the card clear of the pointer when it leaves the strip. Docking
        // uses the original press and can continue into the document area.
        let y = if in_strip {
            y
        } else {
            (y + 28.).min(ui.window_size().1 - 30.)
        };
        ui.overlay(cpui::Place::At(x, y))
            .w(workspace_view::TAB_WIDTH)
            .h(30)
            .rounded(6)
            .children(|ui| {
                tab_card(ui, doc, self.panes.active == Some(index), false, true);
            });
        if !in_strip {
            ui.set_cursor(cpui::CursorIcon::Grabbing);
        }
    }

    fn trigger_print(&mut self, ui: &mut Ui<'_>, active_index: usize) {
        if self.printing.is_some()
            || self.preparing_print.is_some()
            || self.print_settings.is_some()
        {
            return;
        }
        let Some(prepare) = self
            .documents
            .get(active_index)
            .and_then(OpenDocument::print_job)
        else {
            return;
        };
        self.status = tr("正在准备打印预览…").into();
        let (tx, rx) = mpsc::channel();
        let wake = ui.waker();
        self.preparing_print = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(prepare());
            wake.wake();
        });
        ui.request_repaint();
    }

    fn receive_save_as(&mut self, ui: &mut Ui<'_>) {
        if ui.input().file_dialog.is_none() {
            return;
        }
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
                return Err(tr("目标文件已在另一个标签中打开或正在保存。").into());
            }
            if self.documents[index].start_save(ui.waker(), Some(path)) {
                Ok(())
            } else {
                Err(tr("当前文件还不能另存。").into())
            }
        });
        self.status = match result {
            Ok(()) => tr("正在另存文件…").into(),
            Err(error) => localized!(
                "无法另存 · {error}",
                "Could not save as · {error}",
                "無法另存 · {error}"
            ),
        };
        ui.request_repaint();
    }

    fn start_print(&mut self, ui: &Ui<'_>, job: print::Job) {
        self.print_task(ui, move || {
            print::submit(job).map(|sent| sent.then_some(tr("已提交打印作业。")))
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
        if let Some(preparing) = &self.preparing_print {
            let result = match preparing.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => Some(Err(tr("打印准备任务已中断。").into())),
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.preparing_print = None;
                match result {
                    Ok(source) => {
                        self.status.clear();
                        self.print_settings = Some(print_settings::PrintSettings::new(source));
                        ui.open_dialog(print_settings::DIALOG);
                    }
                    Err(error) => {
                        self.status = localized!(
                            "无法准备打印 · {error}",
                            "Could not prepare print job · {error}",
                            "無法準備列印 · {error}"
                        )
                    }
                }
            }
        }
        let Some(settings) = &mut self.print_settings else {
            return;
        };
        match settings.show(ui, self.printing.is_some()) {
            Some(print_settings::Action::Print(job)) => self.start_print(ui, job),
            Some(print_settings::Action::Export(job, path)) => self.print_task(ui, move || {
                job.export(&path).map(|()| Some(tr("已导出打印版 PDF。")))
            }),
            None => {}
        }
        if !ui.is_dialog_open(print_settings::DIALOG) {
            self.print_settings = None;
        }
    }

    fn sidebar_width(&mut self, ui: &mut Ui<'_>) -> f32 {
        if std::mem::take(&mut self.library.sidebar_requested) {
            self.library_open = true;
        }
        let panel = self.library.sidebar_width(ui.window_size().0);
        let target = if self.library_open { 1. } else { 0. };
        let reduce_motion = self.reduce_motion();
        let motion = if reduce_motion { 0. } else { 0.20 };
        let shown = ui.animate_with(
            "file-sidebar",
            target,
            Motion::new(motion).cubic_bezier(0.32, 0.72, 0., 1.),
        );
        (panel * shown * ui.scale_factor()).round() / ui.scale_factor()
    }

    fn workspace(&mut self, ui: &mut Ui<'_>, sidebar_width: f32) {
        let active_path = self
            .panes
            .active
            .map(|index| self.documents[index].path.clone());
        let theme = ui.theme();
        let reduce_motion = self.reduce_motion();
        let work_width = ui.available_width() - sidebar_width;
        let mut opened = None;
        let library_open = self.library_open;
        ui.row().fill().children(|ui| {
            ui.key("file-library", |ui| {
                let protected = |path: &Path| {
                    self.documents
                        .iter()
                        .any(|doc| !doc.untitled && doc.path.starts_with(path))
                };
                opened = self.library.show_sidebar(
                    ui,
                    active_path.as_deref(),
                    library::Sidebar {
                        width: sidebar_width,
                        visible: library_open,
                    },
                    &mut self.picker,
                    protected,
                );
            });
            ui.key("document-workspace", |ui| {
                ui.column()
                    .w(work_width)
                    .h_fill()
                    .bg(theme.background)
                    .overflow_hidden()
                    .children(|ui| {
                        if let Some(active) = self.panes.active {
                            self.document_toolbar(ui, active);
                        } else {
                            self.docking.panes.clear();
                            self.empty_workspace(ui);
                        }
                    })
            });
        });
        if let Some(path) = opened {
            self.queued.push_back(path);
            ui.request_repaint();
        }
        if let Some(result) = self.docking.finish(ui, &mut self.panes, reduce_motion) {
            self.reveal_tab |= matches!(result, workspace_view::DropResult::Dock);
            ui.request_repaint();
        }
        self.draw_dragged_tab(ui);
    }

    fn empty_workspace(&mut self, ui: &mut Ui<'_>) {
        let restoring = self.workspace_pending() || self.restore_layout.is_some();
        let theme = ui.theme();
        ui.column().fill().center().p(16).gap(12).children(|ui| {
            ui.row()
                .w(54)
                .h(54)
                .center()
                .rounded(10)
                .bg(theme.muted)
                .border(1, theme.border)
                .children(|ui| {
                    ui.icon(IconName::FileText)
                        .size(25)
                        .text_color(theme.accent);
                });
            ui.heading(if restoring {
                tr("正在恢复工作区…")
            } else {
                tr("暂无打开的文档")
            });
            if !restoring {
                ui.text(tr("拖入文件，或按 Ctrl+O 打开。")).muted();
                ui.row().gap(6).children(|ui| {
                    if ui
                        .button(tr("打开文件"))
                        .primary()
                        .icon(IconName::FolderOpen)
                        .clicked()
                    {
                        self.picker.files(ui);
                    }
                    if ui.button(tr("打开文件夹")).outline().clicked() {
                        self.picker.folder(ui, self.library.folder());
                    }
                });
            }
        });
    }

    fn document_toolbar(&mut self, ui: &mut Ui<'_>, active: usize) {
        let theme = ui.theme();
        let can_split = self.documents.len() > 1;
        let doc = &mut self.documents[active];
        let name = doc.filename().to_string_lossy().into_owned();
        let badge = theme::format_badge(&doc.path, doc.untitled, &theme);
        let pdf = doc.can_export_pdf();
        let can_print = doc.can_print();
        let workbook_loaded = match &doc.content {
            Document::Workbook(book) => Some(book.loaded()),
            _ => None,
        };
        let browser = !doc.untitled && launch::opens_in_browser(&doc.path);
        let candidate = self.panes.split_candidate(active);
        let (copy, print, merge, export, split, open_browser) = ui
            .row()
            .w_fill()
            .h(40)
            .px(9)
            .gap(5)
            .bg(theme.surface)
            .children(|ui| {
                ui.row().px(6).py(2).rounded(4).bg(badge.bg).children(|ui| {
                    ui.text(&badge.label)
                        .text_sm()
                        .font_semibold()
                        .text_color(badge.fg);
                });
                let state = if doc.saving.is_some() {
                    tr(" · 正在保存")
                } else if doc.dirty() {
                    tr(" · 未保存")
                } else {
                    ""
                };
                ui.text(format_args!("{name}{state}"))
                    .font_semibold()
                    .truncate()
                    .w_fill();
                let copy = workbook_loaded.is_some_and(|loaded| {
                    theme::icon_action(ui, IconName::Copy, tr("复制选区"), loaded).clicked()
                });
                let print = can_print
                    && theme::icon_action_with_tooltip(
                        ui,
                        IconName::Printer,
                        tr("打印"),
                        tr("打印 (Ctrl+P)"),
                        self.printing.is_none() && self.preparing_print.is_none(),
                    )
                    .clicked();
                let merge = pdf
                    && theme::icon_action(
                        ui,
                        IconName::Layers,
                        tr("合并 PDF"),
                        self.pdf_merge.is_none(),
                    )
                    .clicked();
                let export = pdf
                    && theme::icon_action(
                        ui,
                        IconName::ArrowUpRight,
                        tr("PDF 导出"),
                        self.pdf_export.is_none(),
                    )
                    .clicked();
                let mut split = None;
                if can_split {
                    let left = theme::icon_action_with_tooltip(
                        ui,
                        IconName::PanelRight,
                        tr("向左分屏"),
                        tr("向左分屏 · 也可拖动标签到窗格左边缘"),
                        candidate.is_some(),
                    )
                    .clicked();
                    let right = theme::icon_action_with_tooltip(
                        ui,
                        IconName::PanelRight,
                        tr("向右分屏"),
                        tr("向右分屏 · 也可拖动标签到窗格右边缘"),
                        candidate.is_some(),
                    )
                    .clicked();
                    let top = theme::icon_action_with_tooltip(
                        ui,
                        IconName::PanelBottom,
                        tr("向上分屏"),
                        tr("向上分屏 · 也可拖动标签到窗格上边缘"),
                        candidate.is_some(),
                    )
                    .clicked();
                    let bottom = theme::icon_action_with_tooltip(
                        ui,
                        IconName::PanelBottom,
                        tr("向下分屏"),
                        tr("向下分屏 · 也可拖动标签到窗格下边缘"),
                        candidate.is_some(),
                    )
                    .clicked();
                    if left || right || top || bottom {
                        split = Some(if left {
                            Side::Left
                        } else if right {
                            Side::Right
                        } else if top {
                            Side::Top
                        } else {
                            Side::Bottom
                        });
                    }
                }
                ui.key(("view-mode", active), |ui| match &mut doc.content {
                    Document::Text(text) => text.view_controls(ui),
                    Document::PagedText(text) => text.view_controls(ui),
                    Document::Csv(csv) => csv.view_controls(ui),
                    Document::Workbook(book) => book.view_controls(ui),
                    Document::Office(office) => office.view_controls(ui),
                    _ => {}
                });
                let open_browser = browser
                    && theme::icon_action(
                        ui,
                        IconName::Globe,
                        tr("在浏览器中打开已保存的文件"),
                        self.opening_browser.is_none() && doc.saving.is_none(),
                    )
                    .clicked();
                (copy, print, merge, export, split, open_browser)
            });
        ui.row().w_fill().h(1).bg(theme.border).children(|_| {});

        if let Some(side) = split {
            if let (Some(tab), Some((_, rect))) = (
                candidate,
                self.docking.panes.iter().find(|&&(tab, _)| tab == active),
            ) {
                self.panes.dock(tab, active, side, *rect, false);
                self.reveal_tab = true;
                ui.request_repaint();
            }
        }
        if merge {
            if let Some(source) = self.documents[active].print_pdf() {
                self.pdf_merge = Some(pdf_merge::MergeDialog::open(ui, source));
            }
        }
        if export {
            if let Some(source) = self.documents[active].print_pdf() {
                self.pdf_export = Some(pdf_export::ExportDialog::open(ui, source));
            }
        }
        if print {
            self.trigger_print(ui, active);
        }
        if open_browser {
            let path = self.documents[active].path.clone();
            let (send, receive) = mpsc::channel();
            let wake = ui.waker();
            self.opening_browser = Some(receive);
            self.status.clear();
            std::thread::spawn(move || {
                let _ = send.send(launch::open_in_browser(&path));
                wake.wake();
            });
        }
        if copy {
            if let Document::Workbook(book) = &mut self.documents[active].content {
                self.status = book.copy(ui).unwrap_or_else(|e| e);
                ui.request_repaint();
            }
        }
        let mut view = PaneView {
            documents: &mut self.documents,
            status: &mut self.status,
            docking: &mut self.docking,
            focus: self.panes.active.unwrap_or(active),
            find: ui.shortcut_pressed(Shortcut::command('f')),
            replace: ui.shortcut_pressed(editor_find::replace_shortcut()),
            reset_zoom: ui.shortcut_pressed(Shortcut::command('0')),
            zoomed: self.panes.zoomed,
            multiple: matches!(self.panes.root, Some(Pane::Split { .. })),
            cad_threads: self.preferences.cad_threads,
            action: None,
        };
        let width = ui.available_width();
        let (_, height) = ui.window_size();
        view.docking.panes.clear();
        if view.zoomed {
            view.leaf(ui, view.focus, width);
        } else if let Some(root) = &mut self.panes.root {
            view.show(ui, root, width, height - 112.0);
        }
        match view.action {
            Some(PaneAction::Focus(index)) if self.panes.active != Some(index) => {
                self.select_tab(index);
                ui.request_repaint();
            }
            Some(PaneAction::Zoom(index)) => {
                self.select_tab(index);
                self.panes.zoomed = !self.panes.zoomed;
                ui.request_repaint();
            }
            Some(PaneAction::Close(index)) => {
                self.panes.close_pane(index);
                self.reveal_tab = true;
                ui.request_repaint();
            }
            _ => {}
        }
    }
}

fn tab_card(
    ui: &mut Ui<'_>,
    doc: &OpenDocument,
    active: bool,
    visible: bool,
    floating: bool,
) -> (cpui::Response, cpui::Response) {
    let theme = ui.theme();
    let name = doc.filename().to_string_lossy();
    let bg = if floating {
        theme.surface.mix(theme.accent, 0.10)
    } else if active {
        theme.muted.mix(theme.accent, 0.15)
    } else if visible {
        theme.muted.mix(theme.accent, 0.10)
    } else {
        theme.muted
    };
    ui.row()
        .w_fill()
        .h(30)
        .p(1)
        .gap(0)
        .rounded(6)
        .bg(bg)
        .border(1., if floating { theme.border_strong } else { bg })
        .children(|ui| {
            let tab = ui.stack().w_fill().h(26).children(|ui| {
                let button = ui
                    .button("")
                    .small()
                    .ghost()
                    .w_fill()
                    .aria_label(&*name)
                    .response();
                ui.row().h(26).w_fill().px(8).gap(6).children(|ui| {
                    if doc.dirty() || doc.saving.is_some() {
                        ui.row()
                            .w(7)
                            .h(7)
                            .rounded(4)
                            .bg(theme.warning)
                            .children(|_| {});
                    } else {
                        theme::file_icon(ui, &doc.path, false);
                    }
                    let label = ui.text(&*name).text_sm().w_fill().truncate();
                    if active {
                        label.font_semibold();
                    } else {
                        label.muted();
                    }
                });
                button
            });
            let label = localized!("关闭 {name}", "Close {name}", "關閉 {name}");
            let dismiss = theme::icon_action(
                ui,
                IconName::Close,
                &label,
                doc.saving.is_none() && !floating,
            );
            (tab, dismiss)
        })
}

enum PaneAction {
    Focus(usize),
    Zoom(usize),
    Close(usize),
}

struct PaneView<'a> {
    documents: &'a mut [OpenDocument],
    status: &'a mut String,
    docking: &'a mut Docking,
    focus: usize,
    find: bool,
    replace: bool,
    reset_zoom: bool,
    zoomed: bool,
    multiple: bool,
    cad_threads: usize,
    action: Option<PaneAction>,
}

impl PaneView<'_> {
    fn show(&mut self, ui: &mut Ui<'_>, pane: &mut Pane<usize>, width: f32, height: f32) {
        match pane {
            Pane::Tabs { active, .. } => self.leaf(ui, *active, width),
            Pane::Split {
                axis,
                size,
                first,
                second,
            } => {
                let vertical = matches!(axis, Axis::Vertical);
                let extent = if vertical { height } else { width };
                let min = (extent / 2.0 - 4.0).clamp(0.0, 132.0);
                if *size <= 0.0 {
                    *size = extent / 2.0;
                }
                let max = (extent - min - 5.0).max(min);
                let shown = size.clamp(min, max);
                let handle = ui.resizable(size).min(min).max(max);
                if vertical {
                    handle
                        .vertical()
                        .first(|ui| self.show(ui, first, width, shown))
                        .second(|ui| self.show(ui, second, width, height - shown - 5.0));
                } else {
                    handle
                        .first(|ui| self.show(ui, first, shown, height))
                        .second(|ui| self.show(ui, second, width - shown - 5.0, height));
                }
            }
        }
    }

    fn leaf(&mut self, ui: &mut Ui<'_>, index: usize, width: f32) {
        let focused = index == self.focus;
        let theme = ui.theme();
        let (_, pane) = ui
            .column()
            .w(width.max(0.0))
            .h_fill()
            .overflow_hidden()
            .children_with_response(|ui| {
                if self.multiple {
                    let name = self.documents[index].filename().to_string_lossy();
                    let action = ui
                        .row()
                        .w_fill()
                        .h(30)
                        .px(6)
                        .gap(4)
                        .bg(if focused {
                            theme.muted.mix(theme.accent, 0.10)
                        } else {
                            theme.muted
                        })
                        .children(|ui| {
                            let title = ui.stack().w_fill().h(26).children(|ui| {
                                let title = ui
                                    .button("")
                                    .small()
                                    .ghost()
                                    .w_fill()
                                    .aria_label(&*name)
                                    .response();
                                ui.row().h(26).w_fill().px(4).children(|ui| {
                                    let label = ui.text(&*name).text_sm().w_fill().truncate();
                                    if focused {
                                        label.font_semibold();
                                    } else {
                                        label.muted();
                                    }
                                });
                                title
                            });
                            if !self.zoomed {
                                self.docking.begin(ui, &title, index, true);
                                if title.hovered() && !ui.input().down {
                                    ui.tooltip(&title, tr("拖动窗格到中央交换，或拖到边缘分屏"));
                                }
                            }
                            let (label, icon) = if self.zoomed {
                                (tr("还原窗格"), IconName::WindowRestore)
                            } else {
                                (tr("放大窗格"), IconName::WindowMaximize)
                            };
                            if theme::icon_action(ui, icon, label, true).clicked() {
                                Some(PaneAction::Zoom(index))
                            } else if theme::icon_action_with_tooltip(
                                ui,
                                IconName::Close,
                                tr("收起窗格"),
                                tr("收起窗格，保留标签"),
                                true,
                            )
                            .clicked()
                            {
                                Some(PaneAction::Close(index))
                            } else {
                                None
                            }
                        });
                    if action.is_some() {
                        self.action = action;
                    }
                    let line = if focused {
                        theme.accent.alpha(0.6)
                    } else {
                        theme.border
                    };
                    ui.row().w_fill().h(1).bg(line).children(|_| {});
                }
                let doc = &mut self.documents[index];
                let pending = doc.zoom_action.take();
                let zoom_action = if self.reset_zoom && focused {
                    Some(ZoomAction::Reset)
                } else {
                    pending
                };
                if let Some(action) = zoom_action {
                    doc.zoom = action.scale(doc.zoom, 0.5, 3.0);
                }
                let (_, body) = ui.column().fill().children_with_response(|ui| {
                    document_ui(
                        ui,
                        index,
                        doc,
                        self.status,
                        self.find && focused,
                        self.replace && focused,
                        zoom_action,
                        focused,
                        self.cad_threads,
                    );
                });
                if let Some(mut pinch) = ui.pinch_on(&body) {
                    let area = body.rect();
                    pinch.center.0 += area.x;
                    pinch.center.1 += area.y;
                    doc.zoom_action = Some(ZoomAction::Pinch(pinch));
                    ui.request_repaint();
                }
            });
        self.docking.panes.push((index, pane.rect()));
        if self.action.is_none() && ui.input().pressed && pane.pressed() && !focused {
            self.action = Some(PaneAction::Focus(index));
        }
    }
}

impl Quireloft {
    fn status_bar(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let path = self
            .panes
            .active
            .and_then(|index| self.documents.get(index))
            .filter(|doc| !doc.untitled)
            .map(|doc| doc.path.clone());
        ui.row().w_fill().h(1).bg(theme.border).children(|_| {});
        ui.row()
            .w_fill()
            .h(28)
            .px(8)
            .gap(4)
            .bg(theme.muted)
            .children(|ui| {
                let picked = ui.key(&path, |ui| self.library.breadcrumbs(ui, path.as_deref()));
                match picked {
                    Some(library::BreadcrumbAction::Open(path)) => {
                        self.queued.push_back(path);
                        ui.request_repaint();
                    }
                    Some(library::BreadcrumbAction::Browse(folder)) => {
                        self.library.browse_folder(ui, folder)
                    }
                    None => {}
                }
                let status = if self.status.is_empty() {
                    self.panes
                        .active
                        .and_then(|index| match &self.documents[index].content {
                            Document::Text(text) => text.status(),
                            _ => None,
                        })
                        .unwrap_or("")
                } else {
                    self.status.as_str()
                };
                let response = ui
                    .text(status)
                    .text_sm()
                    .muted()
                    .truncate()
                    .w_fill()
                    .response();
                if response.hovered() && !status.is_empty() {
                    ui.tooltip(&response, status);
                }
                if let Some(index) = self.panes.active {
                    let doc = &mut self.documents[index];
                    let saving = doc.saving.is_some();
                    ui.key(&doc.path, |ui| {
                        match &mut doc.content {
                            Document::Text(text) => text.status_controls(
                                ui,
                                (!doc.untitled).then_some(doc.path.as_path()),
                                &doc.version,
                                saving,
                            ),
                            Document::PagedText(text) => {
                                text.status_controls(ui, &doc.path, &doc.version, saving)
                            }
                            Document::Csv(csv) => csv.status_controls(ui, &doc.path, &doc.version),
                            _ => {}
                        }
                        let zoom = match &doc.content {
                            Document::Preview(preview) => preview.zoom_level(),
                            Document::Cad(cad) => cad.zoom_level(),
                            Document::Tiff(tiff) => tiff.zoom_level(),
                            _ => doc.zoom,
                        };
                        if theme::with_button_hover(ui, |ui| {
                            ui.button(format_args!("{:.0}%", zoom * 100.0))
                                .small()
                                .ghost()
                                .tooltip(tr("恢复 100% (Ctrl+0)"))
                                .clicked()
                        }) {
                            doc.zoom_action = Some(ZoomAction::Reset);
                            ui.request_repaint();
                        }
                        let badge = theme::format_badge(&doc.path, doc.untitled, &theme);
                        ui.text(&badge.label).text_sm().muted();
                    });
                }
                let has_update = self.updater.available();
                let attention = self.updater.needs_attention();
                let label = match (has_update, attention) {
                    (true, _) => tr("设置 · 有可用更新"),
                    (_, true) => tr("设置 · 更新失败"),
                    _ => tr("设置"),
                };
                if theme::icon_action_with_tooltip(ui, IconName::Gear, tr("设置"), label, true)
                    .clicked()
                {
                    self.settings_query.clear();
                    if attention {
                        self.settings_page = SettingsPage::About;
                    }
                    ui.open_dialog(SETTINGS);
                }
                if attention {
                    ui.row()
                        .w(5)
                        .h(5)
                        .rounded(3)
                        .bg(theme.accent)
                        .children(|_| {});
                }
            });
    }

    fn settings(&mut self, ui: &mut Ui<'_>) -> (Option<update::Pending>, bool) {
        let (mut update, mut restart, mut close, mut license, mut changed) =
            (None, false, false, false, false);
        let theme = ui.theme();
        let height = (ui.window_size().1 - 112.0).clamp(230.0, 350.0);
        let writable = self.store.is_some();
        let mut update_source_changed = false;
        ui.dialog(SETTINGS).children(|ui| {
            ui.row().w_fill().h(28).gap(6).children(|ui| {
                ui.heading(tr("设置"));
                ui.spacer();
                close = theme::icon_action(ui, IconName::Close, tr("关闭设置"), true).clicked();
            });
            ui.row()
                .w_fill()
                .h(height)
                .gap(14)
                .items_start()
                .children(|ui| {
                    ui.column()
                        .w(124)
                        .h_fill()
                        .p(6)
                        .gap(4)
                        .rounded(8)
                        .bg(theme.muted)
                        .children(|ui| {
                            ui.text_input(&mut self.settings_query)
                                .w_fill()
                                .small()
                                .placeholder(tr("搜索设置"))
                                .clearable();
                            let query = self.settings_query.trim().to_lowercase();
                            let pages: Vec<_> = SettingsPage::ALL
                                .into_iter()
                                .filter(|page| page.matches(&query))
                                .collect();
                            if !pages.is_empty() && !pages.contains(&self.settings_page) {
                                self.settings_page = pages[0];
                            }
                            for page in pages {
                                let selected = self.settings_page == page;
                                let row = ui.stack().w_fill().h(29).rounded(5);
                                let row = if selected {
                                    row.bg(theme.secondary)
                                } else {
                                    row
                                };
                                row.children(|ui| {
                                    let hit = ui
                                        .button("")
                                        .small()
                                        .ghost()
                                        .w_fill()
                                        .aria_label(page.label())
                                        .response();
                                    ui.row().w_fill().h(29).px(7).gap(6).children(|ui| {
                                        ui.icon(page.icon()).size(14);
                                        ui.text(page.label()).text_sm().w_fill().truncate();
                                    });
                                    if hit.clicked() {
                                        self.settings_page = page;
                                        ui.request_repaint();
                                    }
                                });
                            }
                        });
                    ui.column().w_fill().h_fill().gap(8).children(|ui| {
                        let query = self.settings_query.trim().to_lowercase();
                        if !SettingsPage::ALL.iter().any(|page| page.matches(&query)) {
                            ui.text(tr("没有匹配的设置")).muted();
                            return;
                        }
                        ui.text(self.settings_page.label()).font_semibold();
                        ui.key(self.settings_page as u8, |ui| {
                            ui.scroll().w_fill().h_fill().pr(4).gap(8).children(|ui| {
                                match self.settings_page {
                                    SettingsPage::General => {
                                        changed |= settings::language_row(
                                            ui,
                                            &mut self.preferences.language,
                                            writable,
                                        );
                                        changed |= settings::cad_threads_row(
                                            ui,
                                            &mut self.preferences.cad_threads,
                                            writable,
                                        );
                                        ui.text(tr("启动")).text_sm().muted();
                                        ui.column().w_fill().gap(6).disabled(!writable).children(
                                            |ui| {
                                                changed |= settings::preferences_row(
                                                    ui,
                                                    tr("恢复上次工作区"),
                                                    tr("启动时重新打开上次的标签和目录"),
                                                    &mut self.preferences.restore_workspace,
                                                );
                                                changed |= settings::preferences_row(
                                                    ui,
                                                    tr("启动时显示文件栏"),
                                                    tr("打开应用时展开左侧文件栏"),
                                                    &mut self.preferences.show_library,
                                                );
                                            },
                                        );
                                    }
                                    SettingsPage::Appearance => {
                                        ui.column().w_fill().disabled(!writable).children(|ui| {
                                            changed |= settings::preferences_row(
                                                ui,
                                                tr("减少动画"),
                                                tr("简化文件栏和标签的过渡效果"),
                                                &mut self.preferences.reduce_motion,
                                            );
                                        });
                                        restart = self.app_icon.show(ui);
                                    }
                                    SettingsPage::Shortcuts => settings::shortcuts(ui),
                                    SettingsPage::About => {
                                        ui.column()
                                            .w_fill()
                                            .items_center()
                                            .gap(6)
                                            .p(14)
                                            .rounded(8)
                                            .bg(theme.muted)
                                            .children(|ui| {
                                                if let Some(icon) = &self.brand_icon {
                                                    ui.image(icon).size(52, 52).alt("Quireloft");
                                                }
                                                ui.heading(tr("页间 Quireloft"));
                                                ui.text(localized!(
                                                    "版本 {} · {}",
                                                    "Version {} · {}",
                                                    "版本 {} · {}",
                                                    env!("CARGO_PKG_VERSION"),
                                                    std::env::consts::ARCH
                                                ))
                                                .text_sm()
                                                .muted();
                                            });
                                        ui.text(tr("更新")).text_sm().muted();
                                        if self.updater.supported() {
                                            ui.column()
                                                .w_fill()
                                                .gap(8)
                                                .disabled(!writable)
                                                .children(|ui| {
                                                    changed |= settings::preferences_row(
                                                        ui,
                                                        tr("自动更新"),
                                                        tr("后台下载更新，正常退出后安装"),
                                                        &mut self.preferences.auto_update,
                                                    );
                                                    update_source_changed =
                                                        settings::update_source_row(
                                                            ui,
                                                            &mut self.preferences,
                                                        );
                                                    changed |= update_source_changed;
                                                });
                                        }
                                        ui.column()
                                            .w_fill()
                                            .p(12)
                                            .gap(6)
                                            .rounded(8)
                                            .bg(theme.muted)
                                            .children(|ui| {
                                                ui.text(tr("软件更新")).w_fill();
                                                update = self.updater.show(
                                                    ui,
                                                    self.preferences.auto_update,
                                                    self.preferences.update_source,
                                                    &self.preferences.update_mirror,
                                                );
                                            });
                                        ui.text(tr("链接")).text_sm().muted();
                                        ui.column()
                                            .w_fill()
                                            .px(12)
                                            .rounded(8)
                                            .bg(theme.muted)
                                            .children(|ui| {
                                                ui.row().w_fill().h(38).gap(8).children(|ui| {
                                                    ui.text("GitHub").w_fill();
                                                    if ui
                                                        .button(update::REPOSITORY)
                                                        .small()
                                                        .ghost()
                                                        .icon_end(IconName::ArrowUpRight)
                                                        .clicked()
                                                    {
                                                        if let Err(error) =
                                                            settings::open_repository()
                                                        {
                                                            self.status = localized!(
                                                                "无法打开 GitHub · {error}",
                                                                "Could not open GitHub · {error}",
                                                                "無法打開 GitHub · {error}"
                                                            );
                                                        }
                                                    }
                                                });
                                                ui.separator();
                                                ui.row().w_fill().h(38).gap(8).children(|ui| {
                                                    ui.text(tr("开源许可")).w_fill();
                                                    license = ui
                                                        .button("GPL-3.0-or-later")
                                                        .small()
                                                        .ghost()
                                                        .icon_end(IconName::ChevronRight)
                                                        .clicked();
                                                });
                                            });
                                    }
                                }
                            });
                        });
                    });
                });
        });
        if update_source_changed {
            self.updater.source_changed();
        }
        if changed {
            self.preferences.language.activate();
            if let Some(store) = &self.store {
                if let Err(error) = self.preferences.save(store.directory()) {
                    self.status = localized!(
                        "无法保存设置 · {error}",
                        "Could not save settings · {error}",
                        "無法保存設定 · {error}"
                    );
                }
            }
            ui.request_repaint();
        }
        if license {
            ui.open_dialog("license");
        }
        if close {
            ui.close_dialog(SETTINGS);
        }
        settings::license(ui);
        (update, restart)
    }
}

fn document_ui(
    ui: &mut Ui<'_>,
    index: usize,
    doc: &mut OpenDocument,
    status: &mut String,
    find_shortcut: bool,
    replace_shortcut: bool,
    zoom_action: Option<ZoomAction>,
    focused: bool,
    cad_threads: usize,
) {
    let open = if replace_shortcut {
        editor_find::Open::Replace
    } else if find_shortcut {
        editor_find::Open::Find
    } else {
        editor_find::Open::None
    };
    let tag = index as u32;
    let zoom = doc.zoom;
    ui.key(&doc.path, |ui| match &mut doc.content {
        Document::Workbook(book) => {
            if let Err(error) = book.ui(ui, tag, &doc.version, status, find_shortcut, zoom) {
                *status = error;
            }
        }
        Document::Csv(csv) => csv.show(
            ui,
            tag,
            &doc.path,
            &doc.version,
            status,
            open,
            focused,
            zoom,
        ),
        Document::Text(text) => text.show(ui, open, focused, zoom),
        Document::PagedText(text) => {
            text.show(ui, &doc.path, &doc.version, status, open, focused, zoom)
        }
        Document::Preview(preview) => preview.show(ui, tag, find_shortcut, zoom_action),
        Document::Tiff(tiff) => tiff.show(ui, tag, &doc.path, &doc.version, status, zoom_action),
        Document::Office(office) => {
            office.show(ui, &doc.path, &doc.version, find_shortcut, zoom, focused)
        }
        Document::Cad(cad) => cad.show(ui, tag, zoom_action, cad_threads),
        Document::Saving => {
            ui.column().fill().center().children(|ui| {
                ui.text(if doc.saving.is_some() {
                    tr("正在保存此文件…")
                } else {
                    tr("请重新打开此文件。")
                })
                .muted();
            });
        }
    });
}

impl App for Quireloft {
    fn update(&mut self, app: &mut AppControl<'_>) {
        if app.windows().is_empty() {
            app.quit();
            return;
        }
        self.sync_html_previews(app);
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        let html_suspended = ui.is_dialog_open(SETTINGS)
            || ui.is_dialog_open("discard")
            || ui.is_dialog_open(print_settings::DIALOG);
        html_preview::set_suspended(html_suspended);
        if html_suspended {
            self.hide_html_previews();
        }
        if let Some(index) = self.panes.active {
            if let Some(Document::Office(office)) =
                self.documents.get_mut(index).map(|doc| &mut doc.content)
            {
                if office.slideshow(ui) {
                    self.checkpoint(ui);
                    return;
                }
            }
        }
        if ui.shortcut_pressed(Shortcut::command(',')) && !ui.is_dialog_open(SETTINGS) {
            self.settings_query.clear();
            ui.open_dialog(SETTINGS);
        }
        self.restore_workspace(ui);
        if let Some(inbox) = &mut self.launch_inbox {
            match inbox.poll(ui.waker()) {
                Ok(Some(paths)) => {
                    self.queued.extend(paths);
                    ui.focus_window();
                }
                Ok(None) => {}
                Err(error) => {
                    self.status = localized!(
                        "无法接收外部打开请求 · {error}",
                        "Could not receive external file requests · {error}",
                        "無法接收外部打開請求 · {error}"
                    );
                    self.launch_inbox = None;
                }
            }
        }
        self.receive_document(ui);
        if let Some(opening) = &self.opening_browser {
            let result = match opening.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => {
                    Some(Err(std::io::ErrorKind::Interrupted.into()))
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.opening_browser = None;
                if let Err(error) = result {
                    self.status = localized!(
                        "无法打开浏览器 · {error}",
                        "Could not open the browser · {error}",
                        "無法打開瀏覽器 · {error}"
                    );
                }
            }
        }
        for doc in &mut self.documents {
            if let Some(result) = doc.poll_save() {
                self.checkpoints.expedite();
                let name = doc.filename().to_string_lossy();
                self.status = match result {
                    Ok(true) => {
                        self.library.remember_file(&doc.path);
                        localized!("已另存 {name}", "Saved a copy as {name}", "已另存 {name}")
                    }
                    Ok(false) => localized!("已保存 {name}", "Saved {name}", "已保存 {name}"),
                    Err(error) => localized!(
                        "无法保存 {name} · {error}",
                        "Could not save {name} · {error}",
                        "無法保存 {name} · {error}"
                    ),
                };
            }
        }
        if let Some(printing) = &self.printing {
            match printing.try_recv() {
                Ok(result) => {
                    self.printing = None;
                    self.status = match result {
                        Ok(Some(message)) => message.into(),
                        Ok(None) => tr("已取消打印。").into(),
                        Err(error) => localized!(
                            "打印或导出失败 · {error}",
                            "Could not print or export · {error}",
                            "列印或導出失敗 · {error}"
                        ),
                    };
                }
                Err(TryRecvError::Disconnected) => {
                    self.printing = None;
                    self.status = tr("打印任务中断。").into();
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        self.print_dialog(ui);
        self.recover(ui);
        self.receive_save_as(ui);
        match self.picker.receive(ui) {
            Some(picker::Selection::Files(paths)) => self.queued.extend(paths),
            Some(picker::Selection::Folder(path)) => self.library.browse_folder(ui, path),
            None => {}
        }
        self.queued.extend(ui.dropped_files().iter().cloned());
        self.open_next(ui);

        if std::mem::take(&mut self.open_confirmation) {
            ui.open_dialog("discard");
        }
        if ui
            .alert_dialog("discard", tr("有未保存的更改"))
            .description(tr("继续后会丢弃关闭文件中的未保存修改。"))
            .cancel(tr("返回"))
            .confirm(tr("丢弃更改"))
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

        self.app_icon.sync_window();
        self.app_icon.poll(ui);
        self.updater.receive(ui);
        let theme = ui.theme();
        #[cfg(windows)]
        {
            let dark = theme.background.r < 0.35;
            if self.window_frame != Some(dark) && windows_window::style_frame(dark) {
                self.window_frame = Some(dark);
            }
        }
        ui.column().fill().children(|ui| {
            let sidebar_width = self.sidebar_width(ui);
            self.toolbar(ui, sidebar_width);
            let inset = if ui.window_maximized() { 0. } else { 6. };
            ui.column().fill().px(inset).bg(theme.muted).children(|ui| {
                ui.column()
                    .fill()
                    .rounded(if inset > 0. { 8. } else { 0. })
                    .border(if inset > 0. { 1. } else { 0. }, theme.border)
                    .overflow_hidden()
                    .children(|ui| self.workspace(ui, sidebar_width));
            });
            let visible = self.panes.visible();
            let mut released = false;
            for (index, document) in self.documents.iter_mut().enumerate() {
                if !visible.contains(&index) {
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
                        Document::PagedText(text) => released |= text.release_hidden_preview(),
                        Document::Cad(cad) => cad.release_hidden(),
                        _ => {}
                    }
                }
            }
            if released {
                ui.request_repaint();
            }
            self.status_bar(ui);
        });
        let (update, restart_for_icon) = self.settings(ui);
        if let Some(update) = update {
            // CPUI's programmatic close bypasses close_requested.
            if self.store.is_some() && !self.session_write_failed && self.prepare_close() {
                if let Ok(mut pending) = self.restart.lock() {
                    *pending = Some(update);
                    ui.close_window();
                }
                return;
            }
            if self.store.is_none() || self.session_write_failed {
                self.status = tr("无法保存工作区，请处理后再更新。").into();
            }
            self.updater.restore(update);
        }
        if restart_for_icon {
            if self.store.is_some() && !self.session_write_failed && self.prepare_close() {
                self.restart_for_icon.store(true, Ordering::Relaxed);
                ui.close_window();
                return;
            }
            self.app_icon.report(if self.session_write_failed {
                tr("无法保存工作区，请保存后再重启。")
            } else {
                tr("还有文档操作在进行，完成后可以重启。")
            });
        }
        if let Some(merge) = &mut self.pdf_merge {
            if let Some(path) = merge.show(ui) {
                self.status = localized!(
                    "已保存合并 PDF · {}",
                    "Saved merged PDF · {}",
                    "已保存合併 PDF · {}",
                    path.display()
                );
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
        self.updater.poll(
            ui,
            self.preferences.auto_update && self.store.is_some(),
            self.preferences.update_source,
            &self.preferences.update_mirror,
        );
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
        if !self.prepare_close() {
            return false;
        }
        if self.preferences.auto_update && self.store.is_some() && !self.session_write_failed {
            if let Ok(mut pending) = self.restart.lock() {
                if let Some(update) = self.updater.take_for_exit() {
                    *pending = Some(update);
                }
            }
        }
        true
    }
}

impl Quireloft {
    fn prepare_close(&mut self) -> bool {
        if self
            .pdf_export
            .as_ref()
            .is_some_and(pdf_export::ExportDialog::busy)
        {
            self.status = tr("正在导出 PDF，请等待完成或停止导出。").into();
            return false;
        }
        if self.documents.iter().any(|doc| doc.saving.is_some()) {
            self.status = tr("正在保存文件，请稍候再关闭窗口。").into();
            return false;
        }
        if self.workspace_pending() || self.restore_layout.is_some() {
            self.status = tr("正在恢复工作区，请稍候。").into();
            return false;
        }
        if self.loading.is_some()
            || !self.queued.is_empty()
            || self
                .launch_inbox
                .as_ref()
                .is_some_and(|inbox| inbox.pending().unwrap_or(false))
        {
            self.status = tr("正在打开文件，请稍候再关闭窗口。").into();
            return false;
        }
        if let Some(store) = self.store.as_ref().filter(|_| !self.session_write_failed) {
            if self.checkpoints.writing() {
                self.status = tr("正在保存工作区草稿，请稍候再关闭窗口。").into();
                return false;
            }
            match store.save(&self.session_snapshot()) {
                Ok(()) => return true,
                Err(error) => {
                    self.status = localized!(
                        "无法保存工作区 · {error}",
                        "Could not save workspace · {error}",
                        "無法保存工作區 · {error}"
                    );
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
    let independent = launch::independent_window();
    let mut paths = launch::paths()
        .unwrap_or_else(|_| std::env::args_os().skip(1).map(PathBuf::from).collect());
    let mut store = if independent { Ok(None) } else { Store::open() };
    if !independent && matches!(store, Ok(None)) {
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
                .decorations(false)
                // WebView2 is a native child window. CPUI's Windows alpha
                // presenter uses WS_EX_LAYERED, which cannot composite child
                // controls; use the ordinary presenter on Windows so HTML
                // previews can render and receive native browser input.
                .transparent(!cfg!(windows))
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
    fn sample_files_open_in_their_document_views() {
        let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../验收样本");
        for (name, kind) in [
            ("物资清单.xlsx", "sheet"),
            ("旧版清单.xls", "sheet"),
            ("图文笔记.docx", "office"),
            ("旧版笔记.doc", "office"),
            ("图文笔记.pdf", "preview"),
            ("带引号的表格.csv", "csv"),
            ("双通道荧光标样.ome.tif", "tiff"),
            ("阅览桌平面图.dxf", "cad"),
            ("阅览桌平面图.dwg", "cad"),
            ("目录与节点.json", "text"),
            ("目录摘要.py", "text"),
        ] {
            let path = samples.join(name);
            let doc = OpenDocument::load(path.clone(), &Entry::file(path))
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let actual = match doc.content {
                Document::Workbook(_) => "sheet",
                Document::Office(_) => "office",
                Document::Preview(_) => "preview",
                Document::Csv(_) => "csv",
                Document::Tiff(_) => "tiff",
                Document::Cad(_) => "cad",
                Document::Text(text) if text.editable() => "text",
                _ => "unexpected",
            };
            assert_eq!(actual, kind, "{name}");
        }
    }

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
        text.restore_text("# 尚未保存\n").unwrap();
        let json = serde_json::to_vec(&doc.snapshot()).unwrap();
        let entry: Entry = serde_json::from_slice(&json).unwrap();
        assert!(entry.has_draft() && entry.draft.is_none());
        assert!(!name.exists());

        let Opened::Document(doc) = open_entry(&entry).unwrap() else {
            panic!("expected a restored document");
        };
        assert!(doc.untitled && doc.dirty());
        let Document::Text(text) = doc.content else {
            panic!("expected a text document");
        };
        assert_eq!(text.draft().text, "# 尚未保存\n");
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
