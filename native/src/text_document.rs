use crate::code_editor::EditorMode;
use crate::document_controls::{encoding_menu, ending_menu, mode_button, EncodingAction};
use crate::editor_find::{Action, Edit, EditorFind, EditorView, Open};
use crate::encoding::{normalize_lines, Encoding};
use crate::files::{FileVersion, SaveTarget};
use crate::html_preview::HtmlPreview;
use crate::json_view::JsonView;
use crate::locale::tr;
use crate::markdown::{Markdown, Mode};
use crate::source_code::SourceCode;
use crate::svg_view::SvgView;
use cpui::{IconName, Ui};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::ops::Range;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub const MAX_EDIT_BYTES: u64 = 2 * 1024 * 1024;

pub struct TextDocument {
    text: String,
    original: Option<String>,
    text_dirty: bool,
    source_encoding: Encoding,
    original_format: TextFormat,
    format: TextFormat,
    original_endings: Option<Vec<Ending>>,
    read_error: Option<String>,
    read_only: bool,
    status: String,
    reload: Option<Receiver<Result<Loaded, String>>>,
    generation: u64,
    focus_editor: bool,
    tools: crate::text_tools::TextTools,
    find: EditorFind,
    markdown: Option<Box<Markdown>>,
    html: Option<Box<HtmlPreview>>,
    json: Option<Box<JsonView>>,
    svg: Option<Box<SvgView>>,
    code: Option<SourceCode>,
}

pub struct TextSave {
    text: String,
    format: TextFormat,
    mixed: Option<Vec<Ending>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    Lf,
    CrLf,
    Cr,
}

impl Ending {
    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
            Self::Cr => "CR",
        }
    }

    pub fn bytes(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }

    pub fn detect(text: &str) -> Self {
        let first = text.find(['\r', '\n']);
        match first.map(|at| &text[at..]) {
            Some(rest) if rest.starts_with("\r\n") => Self::CrLf,
            Some(rest) if rest.starts_with('\r') => Self::Cr,
            _ => Self::Lf,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct TextFormat {
    encoding: Encoding,
    ending: Ending,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct TextDraft {
    pub text: String,
    pub source_encoding: Encoding,
    format: TextFormat,
}

struct Loaded {
    text: String,
    format: TextFormat,
    mixed: Option<Vec<Ending>>,
}

impl TextSave {
    pub fn write(
        mut self,
        target: SaveTarget<'_>,
        version: &mut FileVersion,
    ) -> Result<Self, String> {
        let bytes = if let Some(endings) = self.mixed.take() {
            let normalized = normalize_lines(&self.text);
            let mut converted = String::with_capacity(normalized.len());
            let mut endings = endings.into_iter();
            let mut lines = normalized.split('\n');
            converted.push_str(lines.next().unwrap_or(""));
            for line in lines {
                converted.push_str(endings.next().unwrap_or(self.format.ending).bytes());
                converted.push_str(line);
            }
            self.mixed = mixed_endings(&converted, self.format.ending);
            self.format.encoding.encode_raw(&converted, true)?
        } else {
            self.format
                .encoding
                .encode(&self.text, self.format.ending.bytes(), true)?
        };
        target.write(&bytes, version)?;
        Ok(self)
    }
}

impl TextDocument {
    pub fn open(path: &Path, hint: Option<Encoding>) -> Result<Self, String> {
        let bytes = read_source(path)?;
        let encoding = hint.unwrap_or_else(|| Encoding::detect(&bytes).0);
        let (text, format, original_endings, read_error) = match decode_source(&bytes, encoding) {
            Ok(loaded) => (loaded.text, loaded.format, loaded.mixed, None),
            Err(error) => (
                String::new(),
                TextFormat {
                    encoding,
                    ending: Ending::Lf,
                },
                None,
                Some(error),
            ),
        };
        let mut document = Self::with_format(text, format);
        document.original_endings = original_endings;
        document.read_error = read_error;
        let latex = path.extension().is_some_and(|ext| {
            ["tex", "ltx", "sty", "cls", "dtx"]
                .iter()
                .any(|name| ext.eq_ignore_ascii_case(name))
        });
        if latex {
            document.markdown = Some(Box::new(Markdown::latex()));
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                ["md", "markdown", "mdown", "mkd", "mkdn"]
                    .iter()
                    .any(|suffix| ext.eq_ignore_ascii_case(suffix))
            })
        {
            document.markdown = Some(Box::default());
        } else if is_html_path(path) {
            document.html = Some(Box::new(HtmlPreview::new(path, &document.text)));
        }
        if crate::json_view::supported(path) {
            document.json = Some(Box::default());
        }
        if crate::svg_view::supported(path) {
            document.svg = Some(Box::default());
        } else if crate::mermaid::supported(path) {
            document.svg = Some(Box::new(SvgView::mermaid()));
        }
        if document.markdown.is_none() && document.html.is_none() && document.svg.is_none() {
            document.code = SourceCode::for_path(path);
            document.focus_editor = document.code.is_some();
        }
        Ok(document)
    }

    pub fn new_markdown() -> Self {
        let mut text = Self::with_format(
            String::new(),
            TextFormat {
                encoding: Encoding::Utf8,
                ending: Ending::Lf,
            },
        );
        let mut preview = Markdown::default();
        preview.mode = Mode::Source;
        text.markdown = Some(Box::new(preview));
        text.focus_editor = true;
        text
    }

    fn with_format(text: String, format: TextFormat) -> Self {
        Self {
            original: None,
            text,
            text_dirty: false,
            source_encoding: format.encoding,
            original_format: format,
            format,
            original_endings: None,
            read_error: None,
            read_only: false,
            status: String::new(),
            reload: None,
            generation: 0,
            focus_editor: false,
            tools: Default::default(),
            find: EditorFind::default(),
            markdown: None,
            html: None,
            json: None,
            svg: None,
            code: None,
        }
    }

    pub fn saved_as(&mut self, path: &Path) {
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
        {
            self.markdown = None;
        }
        if !is_html_path(path) {
            self.hide_html_preview();
            self.html = None;
        }
        self.code = (self.markdown.is_none() && self.html.is_none() && self.svg.is_none())
            .then(|| SourceCode::for_path(path))
            .flatten();
    }

    pub fn dirty(&self) -> bool {
        self.read_error.is_none() && (self.text_dirty || self.format != self.original_format)
    }

    pub fn editable(&self) -> bool {
        self.read_error.is_none() && self.reload.is_none() && !self.read_only
    }

    pub fn focus_code(&mut self) {
        self.focus_editor |= self.code.is_some();
    }

    pub fn update_html_preview(&mut self) -> bool {
        if let Some(html) = &mut self.html {
            return html.update_native();
        }
        false
    }

    pub fn hide_html_preview(&mut self) {
        if let Some(html) = &mut self.html {
            html.hide();
        }
    }

    pub fn release_hidden_preview(&mut self) -> bool {
        let snapshot = !self.text_dirty && self.original.take().is_some();
        let svg = self.svg.as_mut().is_some_and(|view| view.release_preview());
        let math = self
            .markdown
            .as_mut()
            .is_some_and(|view| view.release_previews());
        if let Some(html) = &mut self.html {
            html.hide();
        }
        let code = self.code.as_mut().is_some_and(SourceCode::release_hidden);
        snapshot || svg || math || code
    }

    fn prepare_edit(&mut self) {
        self.original.get_or_insert_with(|| self.text.clone());
    }

    fn update_dirty(&mut self) {
        self.text_dirty = self.original.as_ref() != Some(&self.text);
    }

    pub fn source_encoding(&self) -> Encoding {
        self.source_encoding
    }

    pub fn read_failed(&self) -> bool {
        self.read_error.is_some()
    }

    pub fn draft(&self) -> TextDraft {
        TextDraft {
            text: self.text.clone(),
            source_encoding: self.source_encoding,
            format: self.format,
        }
    }

    pub fn restore(&mut self, draft: &TextDraft) -> Result<(), String> {
        self.restore_text(&draft.text)?;
        self.format = draft.format;
        Ok(())
    }

    pub fn restore_text(&mut self, text: &str) -> Result<(), String> {
        if !self.editable() {
            return Err(tr("原件无法按草稿的编码读取。").into());
        }
        self.prepare_edit();
        text.clone_into(&mut self.text);
        self.update_dirty();
        self.find.invalidate();
        if let Some(code) = &mut self.code {
            code.invalidate();
        }
        if let Some(json) = &mut self.json {
            json.invalidate();
        }
        Ok(())
    }

    pub fn save_job(&self) -> TextSave {
        TextSave {
            text: self.text.clone(),
            format: self.format,
            mixed: if self.format.ending == self.original_format.ending {
                self.original_endings.clone()
            } else {
                None
            },
        }
    }

    pub fn saved(&mut self, saved: TextSave) {
        self.original = Some(saved.text);
        self.update_dirty();
        self.source_encoding = saved.format.encoding;
        self.original_format = saved.format;
        self.original_endings = saved.mixed;
        self.status.clear();
    }

    fn poll_reload(&mut self) {
        let Some(receive) = &self.reload else { return };
        let result = match receive.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(tr("编码重读任务已中断。").into()),
        };
        self.reload = None;
        match result {
            Ok(loaded) => {
                self.text = loaded.text;
                self.original = None;
                self.text_dirty = false;
                self.source_encoding = loaded.format.encoding;
                self.original_format = loaded.format;
                self.format = loaded.format;
                self.original_endings = loaded.mixed;
                self.read_error = None;
                self.status.clear();
                self.find.invalidate();
                self.generation = self.generation.wrapping_add(1);
                if let Some(json) = &mut self.json {
                    json.invalidate();
                }
                if let Some(svg) = &mut self.svg {
                    svg.invalidate();
                }
                if let Some(markdown) = &mut self.markdown {
                    markdown.invalidate();
                }
            }
            Err(error) => self.status = error,
        }
    }

    fn re_read(&mut self, ui: &Ui<'_>, path: &Path, version: &FileVersion, encoding: Encoding) {
        let path = path.to_owned();
        let version = version.clone();
        let (send, receive) = mpsc::channel();
        let wake = ui.waker();
        self.status.clear();
        self.reload = Some(receive);
        std::thread::spawn(move || {
            let result = (|| {
                version.check(&path)?;
                let loaded = decode_source(&read_source(&path)?, encoding)?;
                version.check(&path)?;
                Ok(loaded)
            })();
            if send.send(result).is_ok() {
                wake.wake();
            }
        });
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, open: Open, focused: bool, zoom: f32) {
        self.poll_reload();
        let editable = self.editable();
        if self.read_error.is_some() || self.reload.is_some() {
            return;
        }
        let command = if self.source_visible() {
            editable
                .then(|| {
                    self.tools
                        .controls(ui, focused, self.json.is_some(), &mut self.focus_editor)
                })
                .flatten()
        } else {
            None
        };
        let action = self.find.controls(ui, open, focused, &self.text, false);
        let mut search = EditorView::default();
        if action == Some(Action::Close) {
            self.focus_editor = true;
        }
        if self.find.open || matches!(action, Some(Action::Step(_))) {
            self.find.search_buffer(ui, &self.text, action, &mut search);
            if (open != Open::None || search.reveal.is_some() || search.edit.is_some())
                && (self
                    .markdown
                    .as_ref()
                    .is_some_and(|view| view.mode == Mode::Read)
                    || self
                        .svg
                        .as_ref()
                        .is_some_and(|view| view.mode == Mode::Read)
                    || self
                        .html
                        .as_ref()
                        .is_some_and(|view| view.mode == Mode::Read))
            {
                if let Some(view) = &mut self.markdown {
                    view.mode = Mode::Split;
                }
                if let Some(view) = &mut self.svg {
                    view.mode = Mode::Split;
                }
                if let Some(view) = &mut self.html {
                    view.mode = Mode::Split;
                }
            }
        }
        if editable && self.source_visible() {
            self.prepare_edit();
        }
        if let Some(command) = command {
            use crate::text_tools::Command::{FormatJson, MinifyJson};
            if matches!(command, FormatJson | MinifyJson) {
                match crate::json_view::format_source(&self.text, command == FormatJson) {
                    Ok(value) => {
                        self.status.clear();
                        if value != self.text {
                            search.edit = Some(Edit {
                                range: 0..self.text.len(),
                                value,
                            });
                            search.reveal = Some(0..0);
                        }
                    }
                    Err(error) => self.status = error,
                }
            } else {
                command.apply(
                    &self.text,
                    self.find.selection.clone().unwrap_or_default(),
                    0..self.text.len(),
                    false,
                    &mut search,
                );
            }
        }
        if let Some(code) = &mut self.code {
            search.highlights = self.find.highlights(0, self.text.len());
            let generation = self.generation;
            let focus = &mut self.focus_editor;
            let changed = ui.key(generation, |ui| {
                let mut edit =
                    |ui: &mut Ui<'_>, text: &mut String, from_node: Option<Range<usize>>| {
                        if from_node.is_some() {
                            search.reveal = from_node;
                        }
                        code.show_with_mode(
                            ui,
                            text,
                            generation,
                            0,
                            1,
                            zoom,
                            &mut search,
                            focus,
                            if editable {
                                EditorMode::Editable
                            } else {
                                EditorMode::ReadOnly
                            },
                        )
                    };
                if let Some(json) = self.json.as_mut().filter(|view| view.visible) {
                    json.show(ui, &mut self.text, edit)
                } else {
                    edit(ui, &mut self.text, None)
                }
            });
            self.tools.editor = search.editor;
            self.find.selection = search.selection;
            if changed {
                self.update_dirty();
                if self.find.anchor.is_none() {
                    self.find.invalidate();
                }
                if let Some(json) = &mut self.json {
                    json.invalidate();
                }
            }
            return;
        }
        let mut changed = false;
        if let Some(view) = self.svg.as_mut().filter(|view| view.mode != Mode::Source) {
            if view.mode == Mode::Split {
                if view.split_width <= 0.0 {
                    view.split_width = ui.available_width() / 2.0;
                }
                let mut width = view.split_width;
                let split = ui.resizable(&mut width).min(140).first(|ui| {
                    if editable {
                        changed = ui.key(self.generation, |ui| {
                            edit_with_find(
                                ui,
                                &mut self.text,
                                &mut self.focus_editor,
                                zoom,
                                &mut search,
                            )
                        });
                    } else {
                        ui.column().fill().p(12).children(|ui| {
                            ui.text(&self.text).mono().w_fill().selectable();
                        });
                    }
                });
                if changed {
                    view.invalidate();
                }
                split.second(|ui| view.show(ui, &self.text, zoom));
                view.split_width = width;
            } else {
                view.show(ui, &self.text, zoom);
            }
        } else if self
            .html
            .as_ref()
            .is_some_and(|view| view.mode != Mode::Source)
        {
            let html = self.html.as_mut().unwrap();
            if html.mode == Mode::Split {
                let mut width = if html.split_width > 0.0 {
                    html.split_width
                } else {
                    ui.available_width() / 2.0
                };
                let split = ui.resizable(&mut width).min(140).first(|ui| {
                    if editable {
                        changed = ui.key(self.generation, |ui| {
                            edit_with_find(
                                ui,
                                &mut self.text,
                                &mut self.focus_editor,
                                zoom,
                                &mut search,
                            )
                        });
                    } else {
                        ui.column().fill().p(12).children(|ui| {
                            ui.text(&self.text).mono().w_fill().selectable();
                        });
                    }
                });
                split.second(|ui| html.show(ui, &self.text, zoom));
                html.split_width = width;
            } else {
                html.show(ui, &self.text, zoom);
            }
        } else if self
            .markdown
            .as_ref()
            .is_some_and(|view| view.mode == Mode::Inline)
        {
            if let Some(view) = self.markdown.as_mut() {
                changed = view.inline_show(ui, &mut self.text, zoom);
            }
        } else {
            match self
                .markdown
                .as_mut()
                .filter(|view| view.mode != Mode::Source)
            {
                Some(view) => view.with_outline(ui, |ui, view| {
                    if view.mode == Mode::Split {
                        let mut width = if view.split_width > 0.0 {
                            view.split_width
                        } else {
                            ui.available_width() / 2.0
                        };
                        let split = ui.resizable(&mut width).min(140).first(|ui| {
                            if editable {
                                changed = ui.key(self.generation, |ui| {
                                    edit_with_find(
                                        ui,
                                        &mut self.text,
                                        &mut self.focus_editor,
                                        zoom,
                                        &mut search,
                                    )
                                });
                            } else {
                                ui.column().fill().p(12).children(|ui| {
                                    ui.text(&self.text).mono().w_fill().selectable();
                                });
                            }
                        });
                        if changed {
                            view.invalidate();
                        }
                        split.second(|ui| view.show(ui, &self.text, zoom));
                        view.split_width = width;
                    } else {
                        view.show(ui, &self.text, zoom);
                    }
                }),
                None => {
                    changed = ui.key(self.generation, |ui| {
                        edit_with_find(
                            ui,
                            &mut self.text,
                            &mut self.focus_editor,
                            zoom,
                            &mut search,
                        )
                    })
                }
            }
        }
        self.tools.editor = search.editor;
        self.find.selection = search.selection;
        if changed {
            self.update_dirty();
            if self.find.anchor.is_none() {
                self.find.invalidate();
            }
            if let Some(svg) = self.svg.as_mut().filter(|view| view.mode == Mode::Source) {
                svg.invalidate();
            }
            if let Some(view) = &mut self.markdown {
                if matches!(view.mode, Mode::Source | Mode::Inline) {
                    view.invalidate();
                }
            }
            ui.request_repaint();
        }
    }

    pub fn status(&self) -> Option<&str> {
        if self.reload.is_some() {
            Some(tr("正在按选定编码重读…"))
        } else if !self.status.is_empty() {
            Some(&self.status)
        } else {
            self.read_error.as_deref()
        }
    }

    fn source_visible(&self) -> bool {
        self.markdown
            .as_ref()
            .is_none_or(|view| view.mode != Mode::Read)
            && self.svg.as_ref().is_none_or(|view| view.mode != Mode::Read)
            && self
                .html
                .as_ref()
                .is_none_or(|view| view.mode != Mode::Read)
    }

    pub fn status_controls(
        &mut self,
        ui: &mut Ui<'_>,
        path: Option<&Path>,
        version: &FileVersion,
        saving: bool,
    ) {
        if self.editable() && self.source_visible() {
            self.tools.button(ui, false);
        }
        let writable = self.editable() && !saving && self.reload.is_none();
        if let Some(Some(ending)) = ending_menu(
            ui,
            self.original_format.ending,
            Some(self.format.ending),
            false,
            writable,
        ) {
            self.format.ending = ending;
            ui.request_repaint();
        }
        match encoding_menu(
            ui,
            self.source_encoding,
            self.format.encoding,
            path.is_some() && !saving && self.reload.is_none() && !self.dirty(),
            writable,
        ) {
            Some(EncodingAction::Read(encoding)) => {
                if let Some(path) = path {
                    self.re_read(ui, path, version, encoding);
                }
                ui.request_repaint();
            }
            Some(EncodingAction::Save(encoding)) => {
                self.format.encoding = encoding;
                ui.request_repaint();
            }
            None => {}
        }
    }

    pub fn view_controls(&mut self, ui: &mut Ui<'_>) {
        if self.read_error.is_some() || self.reload.is_some() {
            return;
        }
        let read_only = mode_button(
            ui,
            if self.read_only {
                tr("编辑模式")
            } else {
                tr("只读模式")
            },
            if self.read_only {
                IconName::Edit
            } else {
                IconName::Eye
            },
            self.read_only,
        );
        if read_only {
            self.read_only = !self.read_only;
            self.focus_editor = !self.read_only;
            ui.request_repaint();
        }
        if self.read_only {
            return;
        }
        if let Some(json) = &mut self.json {
            if mode_button(ui, tr("JSON 结构"), IconName::ListTree, json.visible) {
                json.visible = !json.visible;
                self.focus_editor = !json.visible;
                ui.request_repaint();
            }
        }
        if let Some(markdown) = &mut self.markdown {
            if markdown.mode != Mode::Source {
                markdown.outline_control(ui);
            }
        }
        let (mode, reading) = if let Some(markdown) = &self.markdown {
            (markdown.mode, markdown.reading_label())
        } else if let Some(html) = &self.html {
            (html.mode, tr("HTML 预览"))
        } else if let Some(svg) = &self.svg {
            (svg.mode, tr("图像预览"))
        } else {
            return;
        };
        let mut next = mode;
        for (value, label, icon) in [
            (Mode::Source, tr("编辑源码"), IconName::Code),
            (Mode::Inline, tr("所见即所得"), IconName::Edit),
            (Mode::Split, tr("源码与预览分栏"), IconName::SplitView),
            (Mode::Read, reading, IconName::Eye),
        ] {
            if mode_button(ui, label, icon, mode == value) {
                next = value;
            }
        }
        if next == mode {
            return;
        }
        if let Some(markdown) = &mut self.markdown {
            markdown.mode = next;
            if next == Mode::Source {
                markdown.release_previews();
            }
        }
        if let Some(svg) = &mut self.svg {
            svg.mode = next;
            if next == Mode::Source {
                svg.release_preview();
            }
        }
        if let Some(html) = &mut self.html {
            html.mode = next;
            if next == Mode::Source {
                html.hide();
            }
        }
        self.focus_editor = next != Mode::Read;
        ui.request_repaint();
    }
}

fn is_html_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["html", "htm", "xhtml", "shtml"]
                .iter()
                .any(|suffix| extension.eq_ignore_ascii_case(suffix))
        })
}

fn read_source(path: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(MAX_EDIT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_EDIT_BYTES {
        return Err(tr("普通文本编辑器支持不超过 2 MiB 的原件。").into());
    }
    Ok(bytes)
}

fn decode_source(bytes: &[u8], encoding: Encoding) -> Result<Loaded, String> {
    let text = encoding.read(bytes)?;
    let format = TextFormat {
        encoding,
        ending: Ending::detect(&text),
    };
    Ok(Loaded {
        mixed: mixed_endings(&text, format.ending),
        text: normalize_lines(&text).into_owned(),
        format,
    })
}

fn mixed_endings(text: &str, first: Ending) -> Option<Vec<Ending>> {
    let mut endings = Vec::new();
    let mut bytes = text.bytes().peekable();
    let mut mixed = false;
    while let Some(byte) = bytes.next() {
        let ending = match byte {
            b'\n' => Ending::Lf,
            b'\r' if bytes.next_if_eq(&b'\n').is_some() => Ending::CrLf,
            b'\r' => Ending::Cr,
            _ => continue,
        };
        mixed |= ending != first;
        endings.push(ending);
    }
    mixed.then_some(endings)
}

pub(crate) fn edit_with_find(
    ui: &mut Ui<'_>,
    text: &mut String,
    focus: &mut bool,
    zoom: f32,
    search: &mut EditorView,
) -> bool {
    let theme = crate::document_zoom::text_theme(ui.theme(), zoom);
    let initial_height = ui.window_size().1 - 154.0;
    let height = ui.local("editor-height", || initial_height);
    let (changed, area) = ui.column().fill().p(12).children_with_response(|ui| {
        ui.with_theme(theme, |ui| {
            let size = ui.theme().font_size;
            let font = ui.font_system().metrics(cpui::Font::ui(size));
            let line = (font.ascent + font.descent).ceil();
            let advance = (size * 1.5).max(line).round();
            let input_base = ui.theme().control_height.max(line + 4.0);
            let rows = 1 + ((height - 24.0 - input_base) / advance).floor().max(0.0) as u32;
            let input = ui
                .textarea(text)
                .multiline(rows)
                .w_fill()
                .aria_label(tr("文档正文"))
                .response();
            if std::mem::take(focus) {
                ui.focus(&input);
            }
            search.editor = Some(input);
            search.focused = input.focused();
            search.selection = ui.text_selection(&input).map(|selection| selection.range());
            if let Some(edit) = search.edit.take() {
                ui.replace_text(&input, edit.range, &edit.value);
            }
            // CPUI places a fresh textarea's caret at the end of its buffer.
            // Open documents and pages at the start unless a search specifies a range.
            let first_frame = ui.local_mut("initial-caret", || true, std::mem::take);
            if let Some(reveal) = search.reveal.take().or_else(|| first_frame.then_some(0..0)) {
                ui.select_text(&input, reveal.clone());
                search.selection = Some(reveal);
            }
            input.changed()
        })
    });
    let measured = area.rect().h;
    if measured > 0.0 && (measured - height).abs() > 0.5 {
        ui.local_mut("editor-height", || measured, |height| *height = measured);
        ui.request_repaint();
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_scrolls_markdown_source_and_plain_text_without_editing() {
        struct EditorApp(TextDocument);
        impl cpui::App for EditorApp {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(ui, Open::None, true, 1.0);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let text: String = (1..=100)
            .map(|row| format!("Document line {row}\n"))
            .collect();
        for filename in ["note.md", "note.txt"] {
            let path = dir.path().join(filename);
            fs::write(&path, &text).unwrap();
            let mut doc = TextDocument::open(&path, None).unwrap();
            if let Some(markdown) = &mut doc.markdown {
                markdown.mode = Mode::Source;
            }
            let mut app = EditorApp(doc);

            let mut surface = cpui::Offscreen::new(480.0, 320.0, 1.0).unwrap();
            let mut context = cpui::Context::new(cpui::Theme {
                motion: 0.0,
                ..cpui::Theme::light()
            });
            context.input.pointer = Some((50.0, 65.0));
            for _ in 0..3 {
                context.frame(&mut surface, &mut app);
            }
            // Sample the text, away from the field border and scrollbar.
            let body = |surface: &cpui::Offscreen| {
                surface
                    .snapshot()
                    .pixels
                    .chunks_exact(480)
                    .skip(35)
                    .take(220)
                    .flat_map(|row| row[25..220].iter().copied())
                    .collect::<Vec<_>>()
            };
            let before = body(&surface);
            context.input.scroll_notches = true;
            context.input.scroll = 120.0;
            context.frame(&mut surface, &mut app);
            assert_ne!(body(&surface), before, "{filename} did not scroll down");

            context.input.scroll_notches = true;
            context.input.scroll = -120.0;
            context.frame(&mut surface, &mut app);
            assert!(body(&surface) == before, "{filename} did not scroll back");
            assert!(!app.0.dirty());
        }
    }

    #[test]
    fn find_replace_and_undo_from_the_keyboard_in_text_and_code() {
        use crate::editor_find::Position;
        use cpui::{Key, Shortcut};

        struct EditorApp(TextDocument);
        impl cpui::App for EditorApp {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let open = if ui.shortcut_pressed(Shortcut::command('f')) {
                    Open::Find
                } else if ui.shortcut_pressed(crate::editor_find::replace_shortcut()) {
                    Open::Replace
                } else {
                    Open::None
                };
                ui.column()
                    .fill()
                    .children(|ui| self.0.show(ui, open, true, 1.0));
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let original = "中文😀 Alpha alpha ALPHA\n";
        for filename in ["test.txt", "test.rs"] {
            let path = dir.path().join(filename);
            fs::write(&path, original).unwrap();
            let mut app = EditorApp(TextDocument::open(&path, None).unwrap());
            let mut surface = cpui::Offscreen::new(560.0, 360.0, 1.0).unwrap();
            let mut ctx = cpui::Context::new(cpui::Theme {
                motion: 0.0,
                ..cpui::Theme::light()
            });
            ctx.frame(&mut surface, &mut app);
            assert_eq!(app.0.find.selection, Some(0..0), "{filename}");
            ctx.input.shortcuts.push(Shortcut::command('f'));
            ctx.frame(&mut surface, &mut app);
            ctx.input.text.push_str("alpha");
            ctx.frame(&mut surface, &mut app);
            assert_eq!(
                app.0.find.results.as_ref().unwrap().hits.len(),
                3,
                "{filename}"
            );
            let first = app.0.find.current_hit().unwrap();
            assert_eq!(first.start, Position(0, "中文😀 ".len()));
            ctx.input.shortcuts.push(Shortcut::new(Key::F3));
            ctx.frame(&mut surface, &mut app);
            assert_eq!(
                app.0.find.current_hit().unwrap().start,
                Position(0, "中文😀 Alpha ".len())
            );
            ctx.input.shortcuts.push(Shortcut::new(Key::F3).shift());
            ctx.frame(&mut surface, &mut app);
            assert_eq!(app.0.find.current_hit(), Some(first));
            ctx.input.keys.push(Key::Enter);
            ctx.input.shortcuts.push(Shortcut::new(Key::Enter).shift());
            ctx.frame(&mut surface, &mut app);
            assert_eq!(
                app.0.find.current_hit().unwrap().start,
                Position(0, "中文😀 Alpha alpha ".len())
            );
            ctx.input.keys.push(Key::Enter);
            ctx.frame(&mut surface, &mut app);
            assert_eq!(app.0.find.current_hit(), Some(first));
            // Escape returns to the editor. Search again with the caret at the
            // start of the first match, then repeat with the match selected.
            ctx.input.keys.push(Key::Escape);
            ctx.frame(&mut surface, &mut app);
            ctx.input.keys.push(Key::Left);
            ctx.frame(&mut surface, &mut app);
            assert_eq!(app.0.find.selection, Some(first.start.1..first.start.1));
            for expected in [first.start.1, "中文😀 Alpha ".len()] {
                ctx.input.keys.push(Key::F3);
                ctx.input.shortcuts.push(Shortcut::new(Key::F3));
                ctx.frame(&mut surface, &mut app);
                assert!(app.0.find.open);
                assert_eq!(
                    app.0.find.current_hit().unwrap().start.1,
                    expected,
                    "{filename}"
                );
            }
            ctx.input.shortcuts.push(Shortcut::new(Key::F3).shift());
            ctx.frame(&mut surface, &mut app);
            assert_eq!(app.0.find.current_hit(), Some(first));
            ctx.input
                .shortcuts
                .push(crate::editor_find::replace_shortcut());
            ctx.frame(&mut surface, &mut app);
            ctx.input.text.push_str("雪");
            ctx.frame(&mut surface, &mut app);
            ctx.input.keys.push(Key::Enter);
            ctx.frame(&mut surface, &mut app);
            assert_eq!(app.0.text, "中文😀 雪 alpha ALPHA\n", "{filename}");
            ctx.frame(&mut surface, &mut app);
            ctx.input
                .shortcuts
                .push(Shortcut::command(Key::Enter).alt());
            ctx.frame(&mut surface, &mut app);
            assert_eq!(app.0.text, "中文😀 雪 雪 雪\n", "{filename}");
            assert!(app.0.dirty());
            app.0.release_hidden_preview();
            assert_eq!(app.0.original.as_deref(), Some(original));
            ctx.input.keys.push(Key::Escape);
            ctx.frame(&mut surface, &mut app);
            ctx.input.keys.push(Key::Undo);
            ctx.input.shortcuts.push(Shortcut::command('z'));
            ctx.frame(&mut surface, &mut app);
            assert_eq!(app.0.text, "中文😀 雪 alpha ALPHA\n", "{filename}");
            ctx.input.keys.push(Key::Undo);
            ctx.input.shortcuts.push(Shortcut::command('z'));
            ctx.frame(&mut surface, &mut app);
            assert_eq!(app.0.text, original, "{filename}");
            assert!(!app.0.dirty());
            assert!(app.0.release_hidden_preview());
            assert!(app.0.original.is_none());
            ctx.input.keys.push(Key::Redo);
            ctx.input.shortcuts.push(Shortcut::command('y'));
            ctx.frame(&mut surface, &mut app);
            assert_eq!(app.0.text, "中文😀 雪 alpha ALPHA\n", "{filename}");
            assert!(app.0.dirty());
            assert_eq!(app.0.original.as_deref(), Some(original));
        }
    }

    #[test]
    fn edits_during_save_remain_dirty_until_the_next_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("笔记.md");
        fs::write(&path, "原文\n").unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut document = TextDocument::open(&path, None).unwrap();
        document.restore_text("本次写入\n").unwrap();
        let job = document.save_job();
        document.restore_text("本次写入\n保存时继续编辑\n").unwrap();
        let saved = job
            .write(SaveTarget::in_place(&path), &mut version)
            .unwrap();
        document.saved(saved);
        assert_eq!(fs::read_to_string(&path).unwrap(), "本次写入\n");
        assert!(document.dirty());
        let saved = document
            .save_job()
            .write(SaveTarget::in_place(&path), &mut version)
            .unwrap();
        document.saved(saved);
        assert!(!document.dirty());
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            "本次写入\n保存时继续编辑\n"
        );
    }

    #[test]
    fn explicit_legacy_decode_and_utf8_conversion_preserve_mixed_endings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("旧笔记.txt");
        fs::write(&path, b"caf\xe9\r\nsecond\nthird\r").unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut doc = TextDocument::open(&path, Some(Encoding::Windows1252)).unwrap();
        assert_eq!(doc.text, "café\nsecond\nthird\n");
        assert!(!doc.dirty());
        doc.format.encoding = Encoding::Utf8;
        doc.prepare_edit();
        assert!(doc.release_hidden_preview());
        assert!(doc.original.is_none());
        assert!(doc.dirty());
        let mut restored = TextDocument::open(&path, Some(doc.source_encoding())).unwrap();
        restored.restore(&doc.draft()).unwrap();
        let saved = restored
            .save_job()
            .write(SaveTarget::in_place(&path), &mut version)
            .unwrap();
        restored.saved(saved);
        assert_eq!(
            fs::read(&path).unwrap(),
            "café\r\nsecond\nthird\r".as_bytes()
        );
        assert_eq!(restored.source_encoding(), Encoding::Utf8);
        assert!(!restored.dirty());
    }

    #[test]
    fn rejects_unrepresentable_characters_and_saves_explicit_line_endings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Unicode.txt");
        let original = "雪\n星星\n";
        fs::write(&path, original).unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut doc = TextDocument::open(&path, None).unwrap();
        doc.format.encoding = Encoding::Windows1252;
        assert!(doc
            .save_job()
            .write(SaveTarget::in_place(&path), &mut version)
            .is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        doc.format = TextFormat {
            encoding: Encoding::Utf16Be,
            ending: Ending::CrLf,
        };
        let saved = doc
            .save_job()
            .write(SaveTarget::in_place(&path), &mut version)
            .unwrap();
        doc.saved(saved);
        let expected: Vec<_> = "\u{feff}雪\r\n星星\r\n"
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        assert_eq!(fs::read(&path).unwrap(), expected);
        assert_eq!(TextDocument::open(&path, None).unwrap().text, original);
    }

    #[test]
    fn html_files_open_in_preview_with_source_modes() {
        let dir = tempfile::tempdir().unwrap();
        for extension in ["html", "htm", "xhtml", "shtml"] {
            let path = dir.path().join(format!("page.{extension}"));
            fs::write(&path, "<h1>标题</h1><p>正文</p>").unwrap();
            let document = TextDocument::open(&path, None).unwrap();
            let preview = document.html.as_ref().unwrap();
            assert!(preview.mode == Mode::Read);
            assert!(document.markdown.is_none());
            assert!(document.code.is_none());
            assert!(!document.focus_editor);
        }
    }
}
