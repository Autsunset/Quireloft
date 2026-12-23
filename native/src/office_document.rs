mod slides;

use crate::document_controls::mode_button;
use crate::files::{FileVersion, SaveTarget};
use crate::locale::{localized, tr};
use crate::preview::decode_thumbnail;
use crate::print;
use crate::session::WordChanges;
use crate::text_find::{Find, Matches};
use crate::word_editor::{self, Page as EditPage, Position, Selection};
use crate::word_layout::{self, Paper, Slice, Unit};
use cpui::{Bitmap, Color, CursorIcon, Font, FontKind, IconName, Key, Response, Shortcut, Ui};
use quireloft_office::{Format, OfficeFile, Segment};
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::Cursor;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use unicode_segmentation::UnicodeSegmentation;

const LARGE_DOCUMENT_BYTES: u64 = 8 * 1024 * 1024;
const LARGE_DOCUMENT_BLOCKS: usize = 8_192;
const IMAGE_PREVIEW_EDGE: u32 = 2048;

#[derive(Clone, Copy)]
struct Mark<'a> {
    block: usize,
    offset: usize,
    query: &'a str,
    reveal: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TextPosition {
    block: usize,
    byte: usize,
}

#[derive(Deserialize)]
struct Info {
    kind: String,
    count: usize,
    #[serde(default)]
    legacy: bool,
    #[serde(default)]
    margins: Margins,
    #[serde(default)]
    paper: Paper,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Margins {
    header: std::collections::BTreeMap<String, Vec<serde_json::Value>>,
    footer: std::collections::BTreeMap<String, Vec<serde_json::Value>>,
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum WordBlock {
    #[serde(rename = "p")]
    Paragraph {
        spans: Vec<Run>,
        style: Option<RunStyle>,
        pid: Option<serde_json::Value>,
    },
    #[serde(rename = "table")]
    Table {
        rows: Vec<Vec<TableCell>>,
        #[serde(default)]
        grid: Vec<Option<f32>>,
    },
    #[serde(other)]
    Unsupported,
}

#[derive(Deserialize)]
struct TableCell {
    blocks: Vec<WordBlock>,
    #[serde(default)]
    column: Option<usize>,
    #[serde(default = "one")]
    span: usize,
    #[serde(default = "one", rename = "rowSpan")]
    row_span: usize,
    width: Option<f32>,
    fill: Option<String>,
}

fn one() -> usize {
    1
}

#[derive(Deserialize)]
struct Run {
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(rename = "editId")]
    edit_id: Option<usize>,
    id: Option<serde_json::Value>,
    text: Option<String>,
    alt: Option<String>,
    style: Option<RunStyle>,
    width: Option<f32>,
    height: Option<f32>,
}

impl Run {
    fn text_slot(&self) -> Option<(usize, &str)> {
        if let Some(id) = self.edit_id {
            let text = match self.kind.as_deref() {
                Some("break") => "\n",
                Some("tab") => "\t",
                _ => return None,
            };
            Some((id, text))
        } else {
            Some((self.id.as_ref()?.as_u64()? as usize, self.text.as_deref()?))
        }
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct RunStyle {
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    color: Option<String>,
    font: Option<String>,
    size: Option<f64>,
    align: Option<String>,
    marker: Option<String>,
}

impl RunStyle {
    fn overlay(&self, run: Option<&Self>) -> Self {
        let Some(run) = run else { return self.clone() };
        Self {
            bold: run.bold.or(self.bold),
            italic: run.italic.or(self.italic),
            underline: run.underline.or(self.underline),
            strike: run.strike.or(self.strike),
            color: run.color.clone().or_else(|| self.color.clone()),
            font: run.font.clone().or_else(|| self.font.clone()),
            size: run.size.or(self.size),
            align: self.align.clone(),
            marker: self.marker.clone(),
        }
    }

    fn with_format(&self, format: &Format) -> Self {
        let mut style = self.clone();
        style.bold = format.bold.or(style.bold);
        style.italic = format.italic.or(style.italic);
        style.underline = format.underline.or(style.underline);
        style.color = format.color.clone().or(style.color);
        style.font = format.font.clone().or(style.font);
        style.size = format.size.or(style.size);
        style
    }
}

struct EditableRun {
    id: usize,
    paragraph: usize,
    text: String,
    base: RunStyle,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum PublicationBlock {
    Text(String),
    Heading(String),
    Image(String),
    Row(Vec<String>),
}

#[derive(Deserialize)]
struct PublicationPage {
    title: String,
    blocks: Vec<PublicationBlock>,
}

enum Block {
    Text(String),
    Paragraph(Vec<WordSpan>, Option<String>),
    Heading(String),
    Table {
        rows: Vec<Vec<Cell>>,
        grid: Vec<Option<f32>>,
    },
    Image(String, String, Option<(f32, f32)>),
}

struct Cell {
    blocks: Vec<Block>,
    column: Option<usize>,
    span: usize,
    row_span: usize,
    width: Option<f32>,
    fill: Option<Color>,
}

struct WordSpan {
    text: String,
    style: RunStyle,
    position: Option<Position>,
}

#[derive(Default)]
struct Editor {
    writable: bool,
    selection: Option<Selection>,
    dragging: bool,
    preferred_x: Option<f32>,
    typing: Format,
    focus: bool,
    reveal: bool,
}

struct Command {
    changes: Vec<RunChange>,
    page: usize,
    anchor: Option<Unit>,
    section: usize,
    before_selection: Option<Selection>,
    after_selection: Option<Selection>,
}

struct RunChange {
    id: usize,
    paragraph: usize,
    before: Change,
    after: Change,
}

#[derive(Clone, PartialEq)]
struct Change {
    text: Option<String>,
    formats: Option<Vec<Segment>>,
    align: Option<String>,
}

#[derive(Clone)]
struct PageImage {
    bitmap: Bitmap,
    dimensions: (u32, u32),
}

pub struct OfficeDocument {
    file: Option<OfficeFile>,
    reload: Option<Receiver<Result<OfficeDocument, String>>>,
    reload_error: String,
    info: Info,
    extension: String,
    page: usize,
    pages: usize,
    layout: Vec<Vec<Unit>>,
    section: usize,
    blocks: Vec<Block>,
    images: HashMap<String, Option<PageImage>>,
    edits: WordChanges,
    runs: Vec<EditableRun>,
    editor: Option<Editor>,
    pagination_pending: bool,
    wheel_edges: (bool, bool),
    wheel_landing: Option<usize>,
    next_wheel_turn: std::time::Duration,
    undo: VecDeque<Command>,
    redo: Vec<Command>,
    error: String,
    find: Find<TextPosition>,
    awaiting_find_focus: bool,
    slides: slides::View,
}

impl OfficeDocument {
    pub fn open(path: &Path, extension: &str) -> Result<Self, String> {
        let file = read_file(path, extension)?;
        Self::from_file(file, extension)
    }

    fn from_file(file: OfficeFile, extension: &str) -> Result<Self, String> {
        Self::load(file, extension, WordChanges::default(), 0, 0)
    }

    fn load(
        file: OfficeFile,
        extension: &str,
        edits: WordChanges,
        page: usize,
        section: usize,
    ) -> Result<Self, String> {
        let mut doc = Self::with_layout(file, extension, edits, section)?;
        doc.load_page(page.min(doc.pages - 1))?;
        Ok(doc)
    }

    fn with_layout(
        file: OfficeFile,
        extension: &str,
        edits: WordChanges,
        section: usize,
    ) -> Result<Self, String> {
        let info: Info = serde_json::from_str(&file.info()).map_err(|e| e.to_string())?;
        let pages = info.count.max(1);
        let editor = (info.kind == "word").then(Editor::default);
        let mut doc = Self {
            file: Some(file),
            reload: None,
            reload_error: String::new(),
            info,
            extension: extension.to_owned(),
            page: 0,
            pages,
            layout: Vec::new(),
            section,
            blocks: Vec::new(),
            images: HashMap::new(),
            edits,
            runs: Vec::new(),
            editor,
            pagination_pending: false,
            wheel_edges: (false, false),
            wheel_landing: None,
            next_wheel_turn: std::time::Duration::ZERO,
            undo: VecDeque::new(),
            redo: Vec::new(),
            error: String::new(),
            find: Find::default(),
            awaiting_find_focus: false,
            slides: slides::View::default(),
        };
        doc.repaginate();
        Ok(doc)
    }

    pub fn can_save(&self) -> bool {
        self.file.is_some() && (self.info.kind == "word" || self.editable_slides())
    }

    pub fn conversion_extension(&self) -> Option<&'static str> {
        self.info.legacy.then_some("docx")
    }

    pub fn release_hidden(&mut self, version: &FileVersion) -> bool {
        if let Some(reload) = &self.reload {
            match reload.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Ok(Err(error)) => self.reload_error = error,
                Err(TryRecvError::Disconnected) => {
                    self.reload_error = tr("文档恢复任务已中断。").into()
                }
                Ok(Ok(_)) => {}
            }
            self.reload = None;
        }
        if self.file.is_none() {
            return false;
        }
        let images = self.images.values().flatten().map(|image| {
            let (w, h) = image.bitmap.size();
            u64::from(w) * u64::from(h) * 4
        });
        if version.length() < LARGE_DOCUMENT_BYTES
            && !self.slides.loading_images()
            && self.info.count < LARGE_DOCUMENT_BLOCKS
            && images.sum::<u64>() < LARGE_DOCUMENT_BYTES
        {
            return false;
        }
        self.file = None;
        self.slides.cancel_images();
        self.find.invalidate();
        self.layout = Vec::new();
        self.blocks = Vec::new();
        self.images = HashMap::new();
        self.runs.clear();
        if let Some(editor) = &mut self.editor {
            editor.dragging = false;
        }
        true
    }

    fn restore_from_disk(
        &self,
        path: PathBuf,
        version: FileVersion,
    ) -> impl FnOnce() -> Result<Self, String> + Send + 'static {
        let (extension, edits) = (self.extension.clone(), self.edits.clone());
        let (page, section) = (self.page, self.section);
        move || {
            version.check(&path)?;
            let file = read_file(&path, &extension)?;
            let doc = Self::load(file, &extension, edits, page, section)?;
            version.check(&path)?;
            Ok(doc)
        }
    }

    fn install(&mut self, doc: Self) {
        self.file = doc.file;
        self.info = doc.info;
        self.layout = doc.layout;
        self.pages = doc.pages;
        self.page = doc.page;
        self.blocks = doc.blocks;
        self.runs = doc.runs;
        self.images = doc.images;
        self.pagination_pending = false;
        self.validate_selection();
    }

    fn show_reload(&mut self, ui: &mut Ui<'_>, path: &Path, version: &FileVersion) {
        let retry = ui.column().fill().center().gap(8).children(|ui| {
            if self.reload_error.is_empty() {
                ui.text(tr("正在恢复文档…")).muted();
                false
            } else {
                ui.text(&self.reload_error).muted();
                ui.button(tr("重试")).outline().clicked()
            }
        });
        if self.reload.is_none() && (self.reload_error.is_empty() || retry) {
            let restore = self.restore_from_disk(path.to_path_buf(), version.clone());
            let wake = ui.waker();
            let (send, receive) = mpsc::channel();
            self.reload = Some(receive);
            self.reload_error.clear();
            std::thread::spawn(move || {
                if send.send(restore()).is_ok() {
                    wake.wake();
                }
            });
        }
    }

    fn poll_reload(&mut self) {
        let Some(reload) = &self.reload else { return };
        let result = match reload.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(tr("文档恢复任务已中断。").into()),
        };
        self.reload = None;
        match result {
            Ok(doc) => self.install(doc),
            Err(error) => self.reload_error = error,
        }
    }

    pub fn dirty(&self) -> bool {
        !self.edits.text.is_empty()
            || !self.edits.formats.is_empty()
            || !self.edits.paragraphs.is_empty()
    }

    pub fn draft(&self) -> WordChanges {
        self.edits.clone()
    }

    pub fn restore(&mut self, edits: &WordChanges) -> Result<(), String> {
        if !self.can_save() {
            return Err(tr("此文档为只读。").into());
        }
        self.edits.clone_from(edits);
        self.repaginate();
        self.load_page(self.page)
    }

    pub fn save(
        &mut self,
        target: SaveTarget<'_>,
        version: &mut FileVersion,
    ) -> Result<(), String> {
        let conversion = self.conversion_extension();
        if let Some(extension) = conversion {
            target.require_conversion_target(extension)?;
        }
        if self.dirty() || conversion.is_some() {
            let edits = self.draft();
            let slides = self.editable_slides();
            let file = self.file.as_mut().ok_or(tr("文档预览正在恢复。"))?;
            let bytes = if slides {
                file.export_slides(&edits.text)?
            } else {
                file.export_word(&edits.text, &edits.formats, &edits.paragraphs)?
            };
            // Formatting can split Word runs. Reparse before replacing the file so
            // later edits and recovery use the slot IDs of the saved package.
            let extension = conversion.unwrap_or(&self.extension);
            let file = OfficeFile::new(bytes.clone(), extension)?;
            let mut saved = Self::load(
                file,
                extension,
                WordChanges::default(),
                self.page,
                self.section,
            )?;
            target.write(&bytes, version)?;
            if let (Some(source), Some(editor)) = (&self.editor, &mut saved.editor) {
                editor.writable = source.writable;
            }
            saved.slides.editing = self.slides.editing;
            saved.find = std::mem::take(&mut self.find);
            saved.find.invalidate();
            *self = saved;
        } else if target.destination.is_some() {
            target.copy_source(version)?;
        }
        Ok(())
    }

    pub fn current_page(&self) -> usize {
        self.page
    }

    pub fn prepare_print(
        &self,
        path: PathBuf,
        version: FileVersion,
        title: String,
    ) -> print::Prepare {
        let (extension, page) = (self.extension.clone(), self.page);
        let edits = self.draft();
        Box::new(move || {
            version.check(&path)?;
            let file = read_file(&path, &extension)?;
            let mut doc = Self::with_layout(file, &extension, edits, 0)?;
            version.check(&path)?;
            Ok(print::Source::pages(
                title,
                page + 1,
                doc.pages,
                print::original_size(),
                move |page| {
                    doc.load_page(page)?;
                    OfficePaper::new(&mut doc)?.render()
                },
            ))
        })
    }

    fn repaginate(&mut self) {
        self.pagination_pending = false;
        if self.info.kind != "word" {
            return;
        }
        let Some(file) = &self.file else { return };
        let anchor = self
            .layout
            .get(self.page)
            .and_then(|page| page.first())
            .copied();
        self.layout = word_layout::paginate(
            (0..self.info.count)
                .step_by(1000)
                .flat_map(|start| file.word_blocks(start, 1000).unwrap_or_default()),
            self.info.paper,
            &self.edits,
        );
        self.pages = self.layout.len();
        self.page = self.page_for(self.page, anchor);
    }

    fn page_for(&self, fallback: usize, anchor: Option<Unit>) -> usize {
        anchor
            .and_then(|anchor| {
                self.layout.iter().position(|page| {
                    page.iter().any(|unit| match (unit.slice, anchor.slice) {
                        (Slice::Rows { from, to }, Slice::Rows { from: row, .. }) => {
                            unit.block == anchor.block && (from..to).contains(&row)
                        }
                        _ => *unit == anchor,
                    })
                })
            })
            .unwrap_or(fallback.min(self.pages - 1))
    }

    fn section_blocks(&self, section: usize) -> Option<&[serde_json::Value]> {
        self.info
            .margins
            .header
            .values()
            .chain(self.info.margins.footer.values())
            .filter(|blocks| !blocks.is_empty())
            .nth(section.checked_sub(1)?)
            .map(Vec::as_slice)
    }

    pub fn restore_page(&mut self, page: usize) -> Result<(), String> {
        let page = page.min(self.pages - 1);
        if self.page != page {
            self.load_page(page)?;
        }
        Ok(())
    }

    fn word_page(&self, page: usize, section: usize) -> Result<Vec<WordBlock>, String> {
        let file = self.file.as_ref().ok_or(tr("文档预览正在恢复。"))?;
        match self.section_blocks(section) {
            Some(raw) => raw
                .iter()
                .map(WordBlock::deserialize)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| error.to_string()),
            None => self.layout[page]
                .iter()
                .map(|unit| {
                    let block = file
                        .word_blocks(unit.block, 1)?
                        .first()
                        .ok_or(tr("找不到文档段落。"))?;
                    read_unit(block, unit.slice).map_err(|error| error.to_string())
                })
                .collect::<Result<Vec<_>, _>>(),
        }
    }

    fn publication_page(&self, page: usize) -> Result<Vec<Block>, String> {
        let file = self.file.as_ref().ok_or(tr("文档预览正在恢复。"))?;
        if let Some((slide, blocks)) = file.slide_page(page) {
            return Ok(slides::blocks(slide, blocks, &self.edits.text));
        }
        let pages = file.blocks(page, 1)?;
        let pages: Vec<PublicationPage> =
            serde_json::from_str(&pages).map_err(|e| e.to_string())?;
        Ok(pages
            .into_iter()
            .flat_map(|page| {
                let title_in_body = self.extension == "epub"
                    && page.blocks.iter().any(|block| {
                        matches!(block, PublicationBlock::Heading(text)
                            if text.split_whitespace().eq(page.title.split_whitespace()))
                    });
                (!title_in_body)
                    .then_some(Block::Heading(page.title))
                    .into_iter()
                    .chain(page.blocks.into_iter().map(|block| match block {
                        PublicationBlock::Text(text) => Block::Text(text),
                        PublicationBlock::Heading(text) => Block::Heading(text),
                        PublicationBlock::Image(id) => {
                            Block::Image(id, tr("文档图片").into(), None)
                        }
                        PublicationBlock::Row(cells) => Block::Table {
                            rows: vec![cells
                                        .into_iter()
                                        .map(|text| Cell {
                                            blocks: vec![Block::Text(text)],
                                            column: None,
                                            span: 1,
                                            row_span: 1,
                                            width: None,
                                            fill: None,
                                        })
                                        .collect()],
                            grid: Vec::new(),
                        },
                    }))
            })
            .collect())
    }

    fn load_page(&mut self, page: usize) -> Result<(), String> {
        let blocks: Vec<Block> = if self.info.kind == "word" {
            let blocks = self.word_page(page, self.section)?;
            self.runs.clear();
            for block in &blocks {
                editable_runs(block, &self.edits, &mut self.runs);
            }
            blocks
                .into_iter()
                .flat_map(|block| self.word_block(block))
                .collect()
        } else {
            self.publication_page(page)?
        };
        let mut images = HashMap::new();
        if let Some(file) = &mut self.file {
            collect_images(&blocks, file, &mut self.images, &mut images);
        }
        self.blocks = blocks;
        self.images = images;
        self.page = page;
        Ok(())
    }

    fn word_block(&self, block: WordBlock) -> Vec<Block> {
        match block {
            WordBlock::Paragraph { spans, style, pid } => {
                let style = style.unwrap_or_default();
                let edit_id = spans
                    .iter()
                    .find_map(|run| run.id.as_ref()?.as_u64())
                    .map(|id| id as usize);
                let paragraph_id = pid
                    .as_ref()
                    .and_then(serde_json::Value::as_u64)
                    .or_else(|| spans.iter().find_map(|run| run.id.as_ref()?.as_u64()))
                    .map(|id| id as usize);
                let align = paragraph_id
                    .and_then(|id| self.edits.paragraphs.get(&id))
                    .cloned()
                    .or_else(|| style.align.clone());
                let mut blocks = Vec::new();
                let mut paragraph = Vec::new();
                if let Some(marker) = style.marker.as_ref().filter(|_| edit_id == paragraph_id) {
                    paragraph.push(WordSpan {
                        text: format!("{marker} "),
                        style: style.clone(),
                        position: None,
                    });
                }
                for run in spans {
                    match run.kind.as_deref() {
                        Some("image") => {
                            if !paragraph.is_empty() {
                                blocks.push(Block::Paragraph(
                                    std::mem::take(&mut paragraph),
                                    align.clone(),
                                ));
                            }
                            let alt = run.alt.unwrap_or_else(|| tr("文档图片").into());
                            if let Some(id) = run.id.and_then(|id| id.as_str().map(str::to_owned)) {
                                blocks.push(Block::Image(id, alt, run.width.zip(run.height)));
                            } else {
                                blocks.push(Block::Text(alt));
                            }
                        }
                        Some("page") => paragraph.push(WordSpan {
                            text: "\n".into(),
                            style: style.clone(),
                            position: None,
                        }),
                        _ => {
                            let (id, text) = run.text_slot().map_or_else(
                                || {
                                    (
                                        None,
                                        match run.kind.as_deref() {
                                            Some("tab") => "\t",
                                            Some("break") => "\n",
                                            _ => run.text.as_deref().unwrap_or_default(),
                                        },
                                    )
                                },
                                |(id, text)| {
                                    (
                                        Some(id),
                                        self.edits.text.get(&id).map_or(text, String::as_str),
                                    )
                                },
                            );
                            let ranges = id.and_then(|id| self.edits.formats.get(&id));
                            append_runs(
                                &mut paragraph,
                                text,
                                id,
                                &style.overlay(run.style.as_ref()),
                                ranges.map(Vec::as_slice).unwrap_or_default(),
                            );
                        }
                    }
                }
                if !paragraph.is_empty() || blocks.is_empty() {
                    blocks.push(Block::Paragraph(paragraph, align));
                }
                blocks
            }
            WordBlock::Table { rows, grid } => {
                let rows = rows
                    .into_iter()
                    .map(|cells| {
                        cells
                            .into_iter()
                            .map(|cell| {
                                let blocks = cell
                                    .blocks
                                    .into_iter()
                                    .flat_map(|block| self.word_block(block))
                                    .collect();
                                Cell {
                                    blocks,
                                    column: cell.column,
                                    span: cell.span,
                                    row_span: cell.row_span,
                                    width: cell.width,
                                    fill: cell.fill.as_deref().and_then(parse_color),
                                }
                            })
                            .collect()
                    })
                    .collect();
                vec![Block::Table { rows, grid }]
            }
            WordBlock::Unsupported => Vec::new(),
        }
    }

    fn matching_blocks(&self, page: usize, section: usize) -> Result<Vec<Block>, String> {
        if self.info.kind == "word" {
            Ok(self
                .word_page(page, section)?
                .into_iter()
                .flat_map(|block| self.word_block(block))
                .collect())
        } else {
            self.publication_page(page)
        }
    }

    fn scan(&self, query: &str, canceled: &AtomicBool) -> Result<Matches<TextPosition>, String> {
        let mut matches = Matches::default();
        if query.is_empty() {
            return Ok(matches);
        }
        let append = |matches: &mut Matches<TextPosition>, blocks: &[Block], page: usize| {
            let mut index = 0;
            visit_text(blocks, &mut index, &mut |block, text| {
                if canceled.load(Ordering::Relaxed) {
                    return false;
                }
                text.match_indices(query)
                    .all(|(at, _)| matches.push(page, TextPosition { block, byte: at }))
            })
        };
        for page in 0..self.pages {
            if canceled.load(Ordering::Relaxed) {
                return Ok(matches);
            }
            if !append(&mut matches, &self.matching_blocks(page, 0)?, page) {
                return Ok(matches);
            }
        }
        let sections = self
            .info
            .margins
            .header
            .values()
            .chain(self.info.margins.footer.values())
            .filter(|blocks| !blocks.is_empty())
            .count();
        for index in 0..sections {
            if canceled.load(Ordering::Relaxed)
                || !append(
                    &mut matches,
                    &self.matching_blocks(0, index + 1)?,
                    self.pages + index,
                )
            {
                break;
            }
        }
        Ok(matches)
    }

    fn show_find(
        &mut self,
        ui: &mut Ui<'_>,
        path: &Path,
        version: &FileVersion,
        shortcut: bool,
    ) -> bool {
        let direction = self.find.controls(ui, shortcut);
        let mut hit = self.find.poll();
        if let Some(forward) = direction {
            if self.find.needs_search() {
                if self.pagination_pending {
                    self.repaginate();
                    if let Err(error) = self.load_page(self.page) {
                        self.error = error;
                        return false;
                    }
                    self.validate_selection();
                }
                hit = None;
                let (path, version) = (path.to_path_buf(), version.clone());
                let (extension, edits) = (self.extension.clone(), self.edits.clone());
                self.find.start(ui, forward, move |query, cancel| {
                    version.check(&path)?;
                    let file = read_file(&path, &extension)?;
                    let doc = Self::with_layout(file, &extension, edits, 0)?;
                    let result = doc.scan(query, cancel)?;
                    version.check(&path)?;
                    Ok(result)
                });
                ui.request_repaint();
            } else {
                hit = self.find.step(forward);
            }
        }
        self.find.location_summary(ui, |hit| {
            if hit.page >= self.pages {
                tr("页眉或页脚").into()
            } else {
                localized!("第 {} 页", "Page {}", "第 {} 頁", hit.page + 1)
            }
        });
        let Some(hit) = hit else { return false };
        let (page, section) = if hit.page < self.pages {
            (hit.page, 0)
        } else {
            (self.page, hit.page - self.pages + 1)
        };
        if (page, section) != (self.page, self.section) {
            let previous_section = self.section;
            self.section = section;
            if let Err(error) = self.navigate(page) {
                self.section = previous_section;
                self.find.invalidate();
                self.error = error;
                return false;
            }
            self.reset_selection();
        }
        ui.request_repaint();
        true
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        path: &Path,
        version: &FileVersion,
        find_shortcut: bool,
        zoom: f32,
        focused: bool,
    ) {
        self.poll_reload();
        if self.file.is_none() {
            self.awaiting_find_focus |= find_shortcut;
            self.show_reload(ui, path, version);
            return;
        }
        let find_shortcut = find_shortcut || std::mem::take(&mut self.awaiting_find_focus);
        if self.pagination_pending && self.info.count <= 128 && !ui.input().down {
            self.repaginate();
            if let Err(error) = self.load_page(self.page) {
                self.error = error;
            }
            self.validate_selection();
        }
        let mut page = self.page;
        if focused && self.has_slides() {
            page = self.slide_keys(ui);
        }
        let mut section = self.section;
        let epub = self.extension == "epub";
        if epub && focused {
            if ui.key_pressed(Key::Left) || ui.shortcut_pressed(Shortcut::new('a')) {
                page = page.saturating_sub(1);
            }
            if ui.key_pressed(Key::Right) || ui.shortcut_pressed(Shortcut::new('d')) {
                page = (page + 1).min(self.pages - 1);
            }
        }
        let has_regions =
            !self.info.margins.header.is_empty() || !self.info.margins.footer.is_empty();
        let editing = self.editor.as_ref().is_some_and(|editor| editor.writable);
        if self.pages > 1 || has_regions || editing || !self.error.is_empty() {
            ui.flow().w_fill().px(12).py(4).gap(6).children(|ui| {
                if self.pages > 1 && self.section == 0 {
                    let (previous, next) = if epub {
                        (tr("上一章"), tr("下一章"))
                    } else {
                        (tr("上一页"), tr("下一页"))
                    };
                    if ui
                        .button(previous)
                        .small()
                        .ghost()
                        .icon(IconName::ChevronLeft)
                        .icon_only()
                        .tooltip(previous)
                        .disabled(page == 0)
                        .clicked()
                    {
                        page -= 1;
                    }
                    ui.text(format_args!("{}/{}", self.page + 1, self.pages))
                        .text_sm()
                        .muted();
                    if ui
                        .button(next)
                        .small()
                        .ghost()
                        .icon(IconName::ChevronRight)
                        .icon_only()
                        .tooltip(next)
                        .disabled(page + 1 == self.pages)
                        .clicked()
                    {
                        page += 1;
                    }
                }
                if has_regions {
                    let mut regions = vec![(0, tr("正文").to_owned())];
                    for (name, variants) in [
                        (tr("页眉"), &self.info.margins.header),
                        (tr("页脚"), &self.info.margins.footer),
                    ] {
                        for (kind, _) in variants.iter().filter(|(_, blocks)| !blocks.is_empty()) {
                            let suffix = match kind.as_str() {
                                "first" => tr("（首页）"),
                                "even" => tr("（偶数页）"),
                                _ => "",
                            };
                            regions.push((regions.len(), format!("{name}{suffix}")));
                        }
                    }
                    ui.select(&mut section, &regions)
                        .small()
                        .w(112)
                        .aria_label(tr("Word 文档区域"));
                }
                if editing {
                    let undo = ui
                        .button(tr("撤销"))
                        .small()
                        .ghost()
                        .icon(IconName::Undo)
                        .icon_only()
                        .tooltip(tr("撤销 (Ctrl+Z)"))
                        .disabled(self.undo.is_empty())
                        .clicked();
                    let redo = ui
                        .button(tr("重做"))
                        .small()
                        .ghost()
                        .icon(IconName::Redo)
                        .icon_only()
                        .tooltip(tr("重做 (Ctrl+Y)"))
                        .disabled(self.redo.is_empty())
                        .clicked();
                    if undo || redo {
                        self.error = self.history(undo).err().unwrap_or_default();
                        ui.request_repaint();
                    }
                    ui.row()
                        .gap(5)
                        .disabled(self.selection().is_none())
                        .children(|ui| self.format_toolbar(ui));
                }
                if !self.error.is_empty() {
                    ui.text(&self.error).text_sm().muted();
                }
            });
        }
        if (page, section) != (self.page, self.section) {
            let step = page as isize - self.page as isize;
            if self.pagination_pending {
                self.repaginate();
            }
            let previous = self.section;
            self.section = section;
            let destination = self.page.saturating_add_signed(step).min(self.pages - 1);
            match self.navigate(destination) {
                Ok(()) => self.reset_selection(),
                Err(error) => {
                    self.section = previous;
                    self.error = error;
                }
            }
            ui.request_repaint();
        }
        let reveal = self.show_find(ui, path, version, find_shortcut);
        if self.editable_slides() {
            self.slide_preview(ui, zoom, reveal);
            return;
        }
        let location = if self.section == 0 {
            self.page
        } else {
            self.pages + self.section - 1
        };
        let mark = self
            .find
            .current_hit()
            .filter(|hit| hit.page == location)
            .map(|hit| Mark {
                block: hit.offset.block,
                offset: hit.offset.byte,
                query: self.find.query(),
                reveal,
            });
        let viewport_width = ui.available_width();
        let available = (viewport_width - 36.0).max(1.0);
        let [width, height, left, right, top, bottom] =
            self.info.paper.pixels(available).map(|n| n * zoom);
        let word_page = self.info.kind == "word" && self.section == 0;
        let laid_width = if word_page { width } else { available };
        let content_width = if word_page {
            (width - left - right - 2.0).max(1.0)
        } else {
            available
        };
        let selection = self.selection();
        let ranges =
            OrderedSelection::new(&self.runs, selection).map_or_else(HashMap::new, |order| {
                (order.first.0..=order.last.0)
                    .filter_map(|index| {
                        let run = &self.runs[index];
                        let range = order.range(index, run.text.len());
                        (!range.is_empty()).then_some((run.id, range))
                    })
                    .collect()
            });
        let fonts = ui.font_system().clone();
        let mut geometry = EditPage::default();
        let mut target = None;
        let (scroll, viewport) = ui.key((self.page, self.section), |ui| {
            ui.column().fill().children_with_response(|ui| {
                ui.scroll()
                    .both_axes()
                    .fill()
                    .p(18)
                    .gap(10)
                    .items_center()
                    .children_with_response(|ui| {
                        ui.stack().w(laid_width).children(|ui| {
                            let mut view = WordView {
                                images: &self.images,
                                zoom,
                                mark,
                                text_index: 0,
                                selection: ranges,
                                geometry: &mut geometry,
                                highlighted: None,
                            };
                            let theme = ui.theme();
                            let (_, paper) = if word_page {
                                ui.column()
                                    .w(width)
                                    .min_h(height)
                                    .pl(left)
                                    .pr(right)
                                    .pt(top)
                                    .pb(bottom)
                                    .gap(5.0 * zoom)
                                    .bg(theme.surface)
                                    .border(1.0, theme.border)
                                    .children_with_response(|ui| {
                                        view.blocks(ui, &self.blocks, content_width)
                                    })
                            } else {
                                ui.column()
                                    .w(available)
                                    .gap(5.0)
                                    .children_with_response(|ui| {
                                        view.blocks(ui, &self.blocks, available)
                                    })
                            };
                            if let Some(response) = view.highlighted.take() {
                                ui.scroll_into_view(&response);
                            }
                            if self.info.kind == "word" {
                                let position = selection.map(|s| s.head);
                                let paper_height =
                                    paper.rect().h.max(if word_page { height } else { 32.0 });
                                let canvas = ui.canvas(laid_width, paper_height).aria_label(
                                    if self.editor.as_ref().is_some_and(|editor| editor.writable) {
                                        tr("Word 正文编辑")
                                    } else {
                                        tr("Word 正文")
                                    },
                                );
                                let editable =
                                    self.editor.as_ref().is_some_and(|editor| editor.writable);
                                let canvas = if editable {
                                    canvas.ime().aria_role(cpui::accesskit::Role::TextInput)
                                } else {
                                    canvas
                                        .keys(&[Key::Copy, Key::SelectAll])
                                        .aria_role(cpui::accesskit::Role::Document)
                                };
                                target = Some(canvas.paint(|painter| {
                                    if let Some(position) = position.filter(|_| editable) {
                                        geometry.paint_caret(
                                            painter,
                                            &fonts,
                                            position,
                                            selection.is_some_and(|s| s.anchor == s.head),
                                        );
                                    }
                                }));
                            }
                        });
                    })
                    .1
            })
        });
        if let Some(target) = target {
            self.edit_page(ui, &scroll, viewport.rect(), &target, &geometry);
        }
        if word_page && self.pages > 1 && !editing {
            self.scroll_word_page(ui, &scroll, viewport.rect(), reveal);
        } else {
            self.wheel_edges = (false, false);
            self.wheel_landing = None;
        }
        if epub && focused {
            let up = ui.key_pressed(Key::Up) || ui.shortcut_pressed(Shortcut::new('w'));
            let down = ui.key_pressed(Key::Down) || ui.shortcut_pressed(Shortcut::new('s'));
            let step = (i32::from(down) - i32::from(up)) as f32 * 72.0;
            let pages =
                i32::from(ui.key_pressed(Key::PageDown)) - i32::from(ui.key_pressed(Key::PageUp));
            if step != 0.0 || pages != 0 {
                ui.set_scroll_offset(
                    &scroll,
                    ui.scroll_offset(&scroll) + step + pages as f32 * viewport.rect().h * 0.9,
                );
            }
        }
    }

    fn scroll_word_page(
        &mut self,
        ui: &mut Ui<'_>,
        scroll: &Response,
        viewport: cpui::Rect,
        reveal: bool,
    ) {
        // cpui may have applied this event already. Let the reader see the
        // edge before a subsequent wheel event turns the page.
        let (was_top, was_bottom) = self.wheel_edges;
        self.wheel_edges = ui.scroll_metrics(scroll).map_or((false, false), |metrics| {
            (
                metrics.offset <= 0.5,
                metrics.offset >= metrics.max_offset() - 0.5,
            )
        });
        if let Some(from) = self.wheel_landing.take() {
            if !reveal {
                if from > self.page {
                    ui.scroll_to_end(scroll);
                } else {
                    ui.set_scroll_offset(scroll, 0.0);
                }
            }
            return;
        }
        let input = ui.input();
        let delta = input.scroll;
        if delta == 0.0
            || input.command
            || input.shift
            || input.down
            || reveal
            || ui.elapsed() < self.next_wheel_turn
            || !ui.pointer().is_some_and(|(x, y)| viewport.contains(x, y))
        {
            return;
        }
        let from = self.page;
        let destination =
            if delta > 0.0 && was_bottom && self.wheel_edges.1 && from + 1 < self.pages {
                from + 1
            } else if delta < 0.0 && was_top && self.wheel_edges.0 && from > 0 {
                from - 1
            } else {
                return;
            };
        // A single trackpad gesture can deliver many events on a page that fits.
        self.next_wheel_turn = ui.elapsed() + std::time::Duration::from_millis(250);
        match self.navigate(destination) {
            Ok(()) => {
                self.reset_selection();
                self.wheel_landing = Some(from);
            }
            Err(error) => self.error = error,
        }
        ui.request_repaint();
    }

    pub fn view_controls(&mut self, ui: &mut Ui<'_>) {
        if self.has_slides() {
            self.slide_controls(ui);
            return;
        }
        if !self.can_save() {
            return;
        }
        let editing = self.editor.as_ref().is_some_and(|editor| editor.writable);
        let enter = mode_button(ui, tr("编辑正文"), IconName::Edit, editing);
        let read = mode_button(ui, tr("阅读"), IconName::Eye, !editing);
        if enter && !editing {
            self.editor = Some(Editor {
                writable: true,
                ..Editor::default()
            });
            ui.request_repaint();
        } else if read && editing {
            self.editor = Some(Editor::default());
            if self.pagination_pending {
                self.repaginate();
                self.error = self.load_page(self.page).err().unwrap_or_default();
            }
            ui.request_repaint();
        }
    }
}

struct OfficePaper {
    slide: Option<quireloft_office::Slide>,
    blocks: Vec<Block>,
    images: HashMap<String, Option<PageImage>>,
    header: Vec<Block>,
    footer: Vec<Block>,
    paper: Paper,
    bounds: [f32; 6],
    body_scale: f32,
}

impl OfficePaper {
    const SCALE: f32 = 4. / 3.;

    fn new(doc: &mut OfficeDocument) -> Result<Self, String> {
        let mut header = Vec::new();
        let mut footer = Vec::new();
        let mut bounds = doc.info.paper.pixels(f32::INFINITY);
        let slide = doc.slide().filter(|slide| slide.editable()).cloned();
        if let Some(slide) = &slide {
            [bounds[0], bounds[1]] = slide.size.map(|n| n as f32 / 12700. * Self::SCALE);
        } else if doc.info.kind == "word" {
            let paper = doc.info.paper;
            for (variants, region) in [
                (&doc.info.margins.header, &mut header),
                (&doc.info.margins.footer, &mut footer),
            ] {
                let variant = match doc.page {
                    0 if paper.first => variants.get("first"),
                    page if page % 2 == 1 => {
                        variants.get("even").or_else(|| variants.get("default"))
                    }
                    _ => variants.get("default"),
                };
                for value in variant.into_iter().flatten() {
                    let block = WordBlock::deserialize(value).map_err(|error| error.to_string())?;
                    region.extend(doc.word_block(block));
                }
            }
            let mut images = HashMap::new();
            if let Some(file) = &mut doc.file {
                let mut previous = std::mem::take(&mut doc.images);
                collect_images(&header, file, &mut previous, &mut images);
                collect_images(&footer, file, &mut previous, &mut images);
                doc.images = previous;
            }
            doc.images.extend(images);
        } else if matches!(
            doc.extension.as_str(),
            "ppt"
                | "pptx"
                | "pptm"
                | "pot"
                | "potx"
                | "potm"
                | "pps"
                | "ppsx"
                | "ppsm"
                | "odp"
                | "otp"
                | "fodp"
                | "dps"
                | "dpt"
                | "key"
        ) {
            bounds.swap(0, 1);
        }
        Ok(Self {
            slide,
            blocks: std::mem::take(&mut doc.blocks),
            images: doc.images.clone(),
            header,
            footer,
            paper: doc.info.paper,
            bounds,
            body_scale: 1.,
        })
    }

    fn render(mut self) -> Result<quireloft_pdf::imposition::ImagePage, String> {
        let [width, height, ..] = self.bounds;
        print::render_page(
            &mut self,
            (width / Self::SCALE, height / Self::SCALE),
            Self::SCALE,
        )
    }
}

impl cpui::App for OfficePaper {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let [width, height, left, right, top, bottom] = self.bounds;
        if let Some(slide) = &self.slide {
            slides::draw(ui, slide, &self.blocks, &self.images, width, height, None);
            return;
        }
        let body_width = width - left - right;
        let body_height = height - top - bottom;
        let paper = self.paper;
        let mut geometry = EditPage::default();
        let mut view = WordView {
            images: &self.images,
            zoom: self.body_scale,
            mark: None,
            text_index: 0,
            selection: HashMap::new(),
            geometry: &mut geometry,
            highlighted: None,
        };
        ui.stack()
            .w(width)
            .h(height)
            .overflow_hidden()
            .children(|ui| {
                let (_, body) = ui.key("body", |ui| {
                    ui.column()
                        .w(body_width)
                        .offset(left, top)
                        .self_start()
                        .justify_self_start()
                        .gap(5. * self.body_scale)
                        .children_with_response(|ui| view.blocks(ui, &self.blocks, body_width))
                });
                if body.rect().h > body_height + 1. && self.body_scale > 0.05 {
                    self.body_scale *= (body_height / body.rect().h).clamp(0.25, 0.95);
                    ui.request_repaint();
                }
                view.zoom = 1.;
                for (key, blocks, y, at_bottom) in [
                    (
                        "header",
                        &self.header,
                        paper.header.clamp(0., top / Self::SCALE),
                        false,
                    ),
                    (
                        "footer",
                        &self.footer,
                        -paper.footer.clamp(0., bottom / Self::SCALE),
                        true,
                    ),
                ] {
                    if blocks.is_empty() {
                        continue;
                    }
                    ui.key(key, |ui| {
                        let region = ui
                            .column()
                            .w(body_width)
                            .offset(left, y * Self::SCALE)
                            .justify_self_start();
                        let region = if at_bottom {
                            region.self_end()
                        } else {
                            region.self_start()
                        };
                        region
                            .gap(4.)
                            .children(|ui| view.blocks(ui, blocks, body_width));
                    });
                }
            });
    }
}

fn read_file(path: &Path, extension: &str) -> Result<OfficeFile, String> {
    OfficeFile::new(
        fs::read(path).map_err(|error| error.to_string())?,
        extension,
    )
}

fn read_unit(block: &serde_json::Value, slice: Slice) -> Result<WordBlock, serde_json::Error> {
    use serde_json::Value;
    fn selected<T: serde::de::DeserializeOwned>(
        block: &Value,
        key: &str,
        from: usize,
        to: usize,
    ) -> Result<Vec<T>, serde_json::Error> {
        block[key]
            .as_array()
            .and_then(|items| items.get(from..to))
            .unwrap_or_default()
            .iter()
            .map(T::deserialize)
            .collect()
    }
    match slice {
        Slice::Whole => WordBlock::deserialize(block),
        Slice::Spans { from, to } => Ok(WordBlock::Paragraph {
            spans: selected(block, "spans", from, to)?,
            style: Option::<RunStyle>::deserialize(&block["style"])?,
            pid: block.get("pid").cloned(),
        }),
        Slice::Rows { from, to } => Ok(WordBlock::Table {
            rows: selected(block, "rows", from, to)?,
            grid: Option::<Vec<Option<f32>>>::deserialize(&block["grid"])?.unwrap_or_default(),
        }),
    }
}

fn page_image(bytes: Vec<u8>) -> Option<PageImage> {
    let (bitmap, dimensions) = decode_thumbnail(Cursor::new(bytes), IMAGE_PREVIEW_EDGE).ok()?;
    Some(PageImage { bitmap, dimensions })
}

fn collect_images(
    blocks: &[Block],
    file: &mut OfficeFile,
    previous: &mut HashMap<String, Option<PageImage>>,
    images: &mut HashMap<String, Option<PageImage>>,
) {
    for block in blocks {
        match block {
            Block::Image(id, _, _) => {
                images.entry(id.clone()).or_insert_with(|| {
                    if let Some(bitmap) = previous.remove(id) {
                        return bitmap;
                    }
                    page_image(file.image(id).ok()?)
                });
            }
            Block::Table { rows, .. } => {
                for cell in rows.iter().flatten() {
                    collect_images(&cell.blocks, file, previous, images);
                }
            }
            _ => {}
        }
    }
}

struct OrderedSelection {
    first: (usize, usize),
    last: (usize, usize),
}

impl OrderedSelection {
    fn new(runs: &[EditableRun], selection: Option<Selection>) -> Option<Self> {
        let Selection { anchor, head } = selection?;
        let offset = |position: Position| {
            let index = runs.iter().position(|run| run.id == position.id)?;
            (position.byte <= runs[index].text.len()
                && runs[index].text.is_char_boundary(position.byte))
            .then_some((index, position.byte))
        };
        let (anchor, head) = (offset(anchor)?, offset(head)?);
        Some(Self {
            first: anchor.min(head),
            last: anchor.max(head),
        })
    }

    fn range(&self, index: usize, len: usize) -> Range<usize> {
        let from = if index == self.first.0 {
            self.first.1
        } else {
            0
        };
        let to = if index == self.last.0 {
            self.last.1
        } else {
            len
        };
        from..to
    }
}

struct WordView<'a> {
    images: &'a HashMap<String, Option<PageImage>>,
    zoom: f32,
    mark: Option<Mark<'a>>,
    text_index: usize,
    selection: HashMap<usize, Range<usize>>,
    geometry: &'a mut EditPage,
    highlighted: Option<Response>,
}

impl WordView<'_> {
    fn blocks(&mut self, ui: &mut Ui<'_>, blocks: &[Block], width: f32) {
        for (index, block) in blocks.iter().enumerate() {
            let highlight = if matches!(
                block,
                Block::Text(_) | Block::Heading(_) | Block::Paragraph(..)
            ) {
                let index = self.text_index;
                self.text_index += 1;
                self.mark.filter(|mark| mark.block == index)
            } else {
                None
            };
            ui.key(index, |ui| {
                let response = match block {
                    Block::Text(text) | Block::Heading(text) => {
                        let heading = matches!(block, Block::Heading(_));
                        if let Some(mark) = highlight {
                            Some(
                                ui.rich_text::<()>(|rich| {
                                    for (part, marked) in marked_parts(text, 0, Some(mark)) {
                                        if part.is_empty() {
                                            continue;
                                        }
                                        let run = rich.text(part);
                                        if marked {
                                            run.bg(Color::hex(0xfde68a))
                                                .text_color(Color::hex(0x25221b));
                                        }
                                    }
                                })
                                .text_size(if heading {
                                    22.0 * self.zoom
                                } else {
                                    14.0 * self.zoom
                                })
                                .w(width)
                                .selectable()
                                .response(),
                            )
                        } else {
                            if heading {
                                ui.heading(text).w(width).text_size(22.0 * self.zoom);
                            } else {
                                ui.text(text)
                                    .w(width)
                                    .text_size(14.0 * self.zoom)
                                    .selectable();
                            }
                            None
                        }
                    }
                    Block::Paragraph(spans, alignment) => {
                        Some(self.paragraph(ui, spans, alignment.as_deref(), width, highlight))
                    }
                    Block::Table { rows, grid } => {
                        self.table(ui, rows, grid, width);
                        None
                    }
                    Block::Image(id, alt, declared) => {
                        if let Some(Some(image)) = self.images.get(id) {
                            let (w, h) = image.dimensions;
                            let (w, h) = declared
                                .filter(|(w, h)| {
                                    w.is_finite() && h.is_finite() && *w > 0.0 && *h > 0.0
                                })
                                .unwrap_or((w as f32, h as f32));
                            let scale = (width / w).min(self.zoom);
                            ui.image(&image.bitmap).size(w * scale, h * scale).alt(alt);
                        } else {
                            ui.text(alt).muted();
                        }
                        None
                    }
                };
                if highlight.is_some_and(|mark| mark.reveal) {
                    self.highlighted = response;
                }
            });
        }
    }

    fn paragraph(
        &mut self,
        ui: &mut Ui<'_>,
        spans: &[WordSpan],
        align: Option<&str>,
        width: f32,
        mark: Option<Mark<'_>>,
    ) -> Response {
        let align = word_editor::Alignment::from_word(align);
        let theme = ui.theme();
        let runs: Vec<_> = spans
            .iter()
            .map(|span| {
                let style = &span.style;
                let size = (style.size.unwrap_or(11.0) * 4.0 / 3.0).clamp(1.0, 540.0) as f32;
                let mut font = Font::new(
                    font_kind(style.font.as_deref()),
                    size * theme.text_scale * self.zoom,
                );
                if style.bold == Some(true) {
                    font = font.bold();
                }
                if style.italic == Some(true) {
                    font = font.italic();
                }
                word_editor::Run {
                    text: &span.text,
                    position: span.position,
                    font,
                    color: style
                        .color
                        .as_deref()
                        .and_then(parse_color)
                        .unwrap_or(theme.foreground),
                    underline: style.underline == Some(true),
                    strike: style.strike == Some(true),
                }
            })
            .collect();
        let fonts = ui.font_system().clone();
        let paragraph = word_editor::Paragraph::new(&fonts, &runs, width, align);
        let response = ui.canvas(width, paragraph.height).paint(|painter| {
            paragraph.paint(
                painter,
                &fonts,
                |position, bytes| {
                    let selected = self.selection.get(&position.id)?;
                    let range = position.byte + bytes.start..position.byte + bytes.end;
                    word_editor::intersect(&range, selected)
                        .map(|range| range.start - position.byte..range.end - position.byte)
                },
                mark.map(|mark| mark.offset..mark.offset + mark.query.len()),
            );
        });
        if response.rect().w > 0.0 {
            self.geometry
                .lines
                .extend(paragraph.hit_lines(response.rect()));
        }
        response
    }
}

fn font_kind(name: Option<&str>) -> FontKind {
    if name.is_some_and(|name| {
        ["Consolas", "Courier New", "JetBrains Mono"]
            .iter()
            .any(|font| name.eq_ignore_ascii_case(font))
    }) {
        FontKind::Mono
    } else {
        crate::theme::word_font(name)
    }
}

fn marked_parts<'a>(text: &'a str, start: usize, mark: Option<Mark<'_>>) -> [(&'a str, bool); 3] {
    let plain = [(text, false), ("", false), ("", false)];
    let Some(mark) = mark else { return plain };
    let from = mark.offset.saturating_sub(start).min(text.len());
    let to = (mark.offset + mark.query.len())
        .saturating_sub(start)
        .min(text.len());
    if from < to && text.is_char_boundary(from) && text.is_char_boundary(to) {
        [
            (&text[..from], false),
            (&text[from..to], true),
            (&text[to..], false),
        ]
    } else {
        plain
    }
}

fn visit_text(
    blocks: &[Block],
    index: &mut usize,
    visit: &mut impl FnMut(usize, &str) -> bool,
) -> bool {
    for block in blocks {
        let visited = match block {
            Block::Text(text) | Block::Heading(text) => {
                let visited = visit(*index, text);
                *index += 1;
                visited
            }
            Block::Paragraph(runs, ..) => {
                let mut text = String::new();
                for span in runs {
                    text.push_str(&span.text);
                }
                let visited = visit(*index, &text);
                *index += 1;
                visited
            }
            Block::Table { rows, .. } => place_cells(rows)
                .0
                .into_iter()
                .all(|cell| visit_text(&cell.cell.blocks, index, visit)),
            Block::Image(..) => true,
        };
        if !visited {
            return false;
        }
    }
    true
}

struct PlacedCell<'a> {
    row: usize,
    end_row: usize,
    col: usize,
    end_col: usize,
    cell: &'a Cell,
}

fn place_cells(rows: &[Vec<Cell>]) -> (Vec<PlacedCell<'_>>, usize) {
    const MAX_COLUMNS: usize = 256;
    let mut occupied = [0; MAX_COLUMNS];
    let mut width = 1;
    let mut placed = Vec::new();
    for (row, cells) in rows.iter().enumerate() {
        let mut next = 0;
        for cell in cells {
            let mut col = cell.column.unwrap_or(next).max(next);
            while col < MAX_COLUMNS {
                let span = cell.span.clamp(1, MAX_COLUMNS - col);
                let Some(blocked) = occupied[col..col + span]
                    .iter()
                    .position(|&until| until > row)
                else {
                    break;
                };
                col += blocked + 1;
            }
            if col >= MAX_COLUMNS {
                break;
            }
            let end_col = col + cell.span.clamp(1, MAX_COLUMNS - col);
            let end_row = row + cell.row_span.clamp(1, rows.len() - row);
            occupied[col..end_col].fill(end_row);
            width = width.max(end_col);
            next = end_col;
            placed.push(PlacedCell {
                row,
                end_row,
                col,
                end_col,
                cell,
            });
        }
    }
    (placed, width)
}

impl WordView<'_> {
    fn table(&mut self, ui: &mut Ui<'_>, rows: &[Vec<Cell>], grid: &[Option<f32>], width: f32) {
        let (cells, columns) = place_cells(rows);
        let columns = columns.max(grid.len().min(256));
        let mut weights: Vec<_> = (0..columns)
            .map(|i| grid.get(i).copied().flatten())
            .collect();
        for cell in &cells {
            if let Some(width) = cell
                .cell
                .width
                .filter(|width| width.is_finite() && *width > 0.)
            {
                for weight in &mut weights[cell.col..cell.end_col] {
                    weight.get_or_insert(width / (cell.end_col - cell.col) as f32);
                }
            }
        }
        let weights: Vec<_> = weights
            .into_iter()
            .map(|w| w.unwrap_or(72.).clamp(1., 3000.))
            .collect();
        let total: f32 = weights.iter().sum();
        let xs = word_layout::offsets(weights.iter().map(|w| *w * width / total));
        let measured = ui.local("table-height", || vec![24.; cells.len()]);
        let mut heights = vec![24_f32; rows.len()];
        for (i, cell) in cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.end_row == cell.row + 1)
        {
            heights[cell.row] = heights[cell.row].max(measured.get(i).copied().unwrap_or(24.));
        }
        for (i, cell) in cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.end_row > cell.row + 1)
        {
            word_layout::grow_rows(
                &mut heights,
                cell.row..cell.end_row,
                measured.get(i).copied().unwrap_or(24.),
            );
        }
        let ys = word_layout::offsets(heights);
        let theme = ui.theme();
        let mut updated = Vec::with_capacity(cells.len());
        ui.stack().w(width).h(*ys.last().unwrap()).children(|ui| {
            for (index, cell) in cells.iter().enumerate() {
                let cell_width = xs[cell.end_col] - xs[cell.col];
                let cell_height = ys[cell.end_row] - ys[cell.row];
                let padding = if cell_width >= 20. { 5. } else { 1. };
                let fill = cell.cell.fill.unwrap_or(theme.surface);
                ui.key(index, |ui| {
                    ui.column()
                        .w(cell_width)
                        .h(cell_height)
                        .offset(xs[cell.col], ys[cell.row])
                        .self_start()
                        .justify_self_start()
                        .bg(fill)
                        .border(1., theme.border)
                        .children(|ui| {
                            let (_, response) = ui
                                .column()
                                .w_fill()
                                .p(padding)
                                .gap(3.)
                                .children_with_response(|ui| {
                                    self.blocks(
                                        ui,
                                        &cell.cell.blocks,
                                        (cell_width - padding * 2.0 - 2.0).max(1.0),
                                    );
                                });
                            let h = response.rect().h;
                            updated.push(if h > 0. {
                                h + 2.
                            } else {
                                measured.get(index).copied().unwrap_or(24.)
                            });
                        });
                });
            }
        });
        if measured.len() != updated.len()
            || measured
                .iter()
                .zip(&updated)
                .any(|(a, b)| (a - b).abs() > 0.25)
        {
            ui.local_mut("table-height", Vec::<f32>::new, |value| *value = updated);
            ui.request_repaint();
        }
    }
}

impl OfficeDocument {
    fn selection(&self) -> Option<Selection> {
        self.editor.as_ref()?.selection
    }

    fn reset_selection(&mut self) {
        if let Some(editor) = &mut self.editor {
            *editor = Editor {
                writable: editor.writable,
                ..Editor::default()
            };
        }
    }

    fn validate_selection(&mut self) {
        if OrderedSelection::new(&self.runs, self.selection()).is_none() {
            self.reset_selection();
        }
    }

    fn edit_page(
        &mut self,
        ui: &mut Ui<'_>,
        scroll: &Response,
        viewport: cpui::Rect,
        target: &Response,
        geometry: &EditPage,
    ) {
        let fonts = ui.font_system().clone();
        ui.grab(target);
        let input = ui.input();
        let (down, pressed, released, cancel, shift) = (
            input.down,
            input.pressed,
            input.released,
            input.cancel,
            input.shift,
        );
        let mut selection_changed = false;
        let editor = self.editor.as_mut().unwrap();
        if std::mem::take(&mut editor.focus) {
            ui.focus(target);
        }
        if target.hovered() || editor.dragging {
            ui.set_cursor(CursorIcon::Text);
        }
        if let Some((x, y)) = ui.pointer() {
            if pressed && target.pressed() {
                if let Some(position) = geometry.hit(&fonts, x, y) {
                    let anchor = editor
                        .selection
                        .filter(|_| shift)
                        .map_or(position, |s| s.anchor);
                    editor.selection = Some(Selection {
                        anchor,
                        head: position,
                    });
                    editor.dragging = true;
                    selection_changed = true;
                }
            } else if editor.dragging && (down || released) && !cancel {
                let top = viewport.y + 4.0;
                let bottom = (viewport.y + viewport.h - 4.0).max(top);
                if let Some(head) = geometry.hit(&fonts, x, y.clamp(top, bottom)) {
                    if let Some(selection) = &mut editor.selection {
                        selection_changed = selection.head != head;
                        selection.head = head;
                    }
                }
                let delta = (y - y.clamp(top, bottom)).clamp(-28.0, 28.0);
                if down && viewport.h > 8.0 && delta.abs() > 0.5 {
                    let offset = ui.scroll_offset(scroll);
                    let max = (target.rect().h + 36.0 - viewport.h).max(0.0);
                    let next = (offset + delta).clamp(0.0, max);
                    if (next - offset).abs() > 0.5 {
                        ui.set_scroll_offset(scroll, next);
                        ui.request_repaint_after(std::time::Duration::from_millis(16));
                    }
                }
            }
            if target.double_clicked() {
                if let Some((run, position)) = geometry.hit(&fonts, x, y).and_then(|p| {
                    self.runs
                        .iter()
                        .find(|run| run.id == p.id)
                        .map(|run| (run, p))
                }) {
                    let before = position.byte.saturating_sub(1);
                    if let Some((at, word)) = run
                        .text
                        .split_word_bound_indices()
                        .find(|&(at, word)| at <= before && before < at + word.len())
                    {
                        editor.selection = Some(Selection {
                            anchor: Position {
                                byte: at,
                                ..position
                            },
                            head: Position {
                                byte: at + word.len(),
                                ..position
                            },
                        });
                        selection_changed = true;
                    }
                }
            }
        }
        if !down || cancel {
            editor.dragging = false;
        }
        if selection_changed {
            editor.typing = Format::default();
            editor.preferred_x = None;
            ui.request_repaint();
        }
        let reveal = std::mem::take(&mut editor.reveal);
        if reveal {
            if let Some(caret) = editor
                .selection
                .and_then(|s| geometry.caret_rect(&fonts, s.head))
            {
                let delta = if caret.y < viewport.y + 8.0 {
                    caret.y - viewport.y - 8.0
                } else {
                    (caret.y + caret.h - viewport.y - viewport.h + 8.0).max(0.0)
                };
                if delta != 0.0 {
                    ui.set_scroll_offset(scroll, ui.scroll_offset(scroll) + delta);
                }
            }
        }
        if !target.focused() {
            return;
        }
        if !editor.writable {
            if ui.key_pressed_on(target, Key::SelectAll) {
                self.select_all();
                ui.request_repaint();
            }
            if ui.key_pressed_on(target, Key::Copy) {
                if let Some(text) = self
                    .selection()
                    .and_then(|selection| self.selected_text(selection))
                {
                    ui.copy_text(text);
                }
            }
            return;
        }
        let mut action = || -> Result<bool, String> {
            let command = Shortcut::command;
            let undo = ui.shortcut_pressed(command('z'));
            let redo =
                ui.shortcut_pressed(command('y')) || ui.shortcut_pressed(command('z').shift());
            if undo || redo {
                self.history(undo)?;
                return Ok(true);
            }
            if let Some(field) = ['b', 'i', 'u']
                .into_iter()
                .find(|key| ui.shortcut_pressed(command(*key)))
            {
                let Some((_, style)) = self.selected_style() else {
                    return Ok(false);
                };
                let mut patch = Format::default();
                match field {
                    'b' => patch.bold = Some(style.bold != Some(true)),
                    'i' => patch.italic = Some(style.italic != Some(true)),
                    _ => patch.underline = Some(style.underline != Some(true)),
                }
                self.apply_format(&patch, None)?;
                return Ok(true);
            }
            let Some(mut selection) = self.selection().or_else(|| {
                self.runs.first().map(|run| {
                    Selection::caret(Position {
                        id: run.id,
                        byte: 0,
                    })
                })
            }) else {
                return Ok(false);
            };
            if ui.key_pressed_on(target, Key::SelectAll) {
                self.select_all();
                return Ok(true);
            }
            let cut = ui.key_pressed_on(target, Key::Cut);
            if cut || ui.key_pressed_on(target, Key::Copy) {
                if let Some(text) = self.selected_text(selection) {
                    ui.copy_text(text);
                    if cut {
                        self.replace_selection(selection, "")?;
                    }
                }
                return Ok(cut);
            }
            let text = ui.ime_on(target).map_or("", |ime| ime.text());
            if !text.is_empty() {
                self.replace_selection(selection, text)?;
                return Ok(true);
            }
            if ui
                .ime_on(target)
                .is_some_and(|ime| !ime.preedit().is_empty())
            {
                return Ok(false);
            }
            for (key, text) in [(Key::Enter, "\n"), (Key::Backspace, ""), (Key::Delete, "")] {
                if !ui.key_pressed_on(target, key) {
                    continue;
                }
                if key != Key::Enter && selection.anchor == selection.head {
                    selection.head =
                        self.adjacent(selection.head, key == Key::Delete, ui.input().command);
                }
                self.replace_selection(selection, text)?;
                return Ok(true);
            }
            let movement = [
                Key::Left,
                Key::Right,
                Key::WordLeft,
                Key::WordRight,
                Key::Home,
                Key::End,
                Key::Up,
                Key::Down,
            ]
            .into_iter()
            .find(|key| ui.key_pressed_on(target, *key));
            let Some(key) = movement else {
                return Ok(false);
            };
            let forward = matches!(key, Key::Right | Key::WordRight | Key::Down | Key::End);
            let vertical = matches!(key, Key::Up | Key::Down);
            let head = match key {
                Key::Up | Key::Down => geometry
                    .vertical(
                        &fonts,
                        selection.head,
                        if forward { 1 } else { -1 },
                        &mut self.editor.as_mut().unwrap().preferred_x,
                    )
                    .unwrap_or(selection.head),
                Key::Home | Key::End => {
                    if ui.input().command {
                        let run = if forward {
                            self.runs.last().unwrap()
                        } else {
                            self.runs.first().unwrap()
                        };
                        Position {
                            id: run.id,
                            byte: if forward { run.text.len() } else { 0 },
                        }
                    } else {
                        geometry
                            .edge(&fonts, selection.head, forward)
                            .unwrap_or(selection.head)
                    }
                }
                _ if !shift && selection.anchor != selection.head => {
                    let ordered = OrderedSelection::new(&self.runs, Some(selection)).unwrap();
                    let (index, byte) = if forward { ordered.last } else { ordered.first };
                    Position {
                        id: self.runs[index].id,
                        byte,
                    }
                }
                _ => self.adjacent(
                    selection.head,
                    forward,
                    matches!(key, Key::WordLeft | Key::WordRight),
                ),
            };
            self.set_selection(
                Selection {
                    anchor: if shift { selection.anchor } else { head },
                    head,
                },
                vertical,
            );
            Ok(true)
        };
        match action() {
            Ok(false) => {}
            result => {
                self.error = result.err().unwrap_or_default();
                ui.request_repaint();
            }
        }
    }

    fn select_all(&mut self) {
        if let (Some(first), Some(last)) = (self.runs.first(), self.runs.last()) {
            self.set_selection(
                Selection {
                    anchor: Position {
                        id: first.id,
                        byte: 0,
                    },
                    head: Position {
                        id: last.id,
                        byte: last.text.len(),
                    },
                },
                false,
            );
        }
    }

    fn set_selection(&mut self, selection: Selection, vertical: bool) {
        if let Some(editor) = &mut self.editor {
            editor.selection = Some(selection);
            editor.typing = Format::default();
            if !vertical {
                editor.preferred_x = None;
            }
            editor.reveal = true;
        }
    }

    fn adjacent(&self, position: Position, forward: bool, word: bool) -> Position {
        let Some(index) = self.runs.iter().position(|run| run.id == position.id) else {
            return position;
        };
        let text = &self.runs[index].text;
        let byte = position.byte;
        if forward && byte < text.len() {
            let tail = &text[byte..];
            let step = if word {
                tail.split_word_bounds().next()
            } else {
                tail.graphemes(true).next()
            };
            return Position {
                byte: byte + step.map_or(0, str::len),
                ..position
            };
        }
        if !forward && byte > 0 {
            let before = &text[..byte];
            let step = if word {
                before.split_word_bounds().next_back()
            } else {
                before.graphemes(true).next_back()
            };
            return Position {
                byte: byte - step.map_or(0, str::len),
                ..position
            };
        }
        let candidates = if forward {
            &self.runs[index + 1..]
        } else {
            &self.runs[..index]
        };
        let next = if forward {
            candidates
                .iter()
                .find(|run| run.paragraph != self.runs[index].paragraph || !run.text.is_empty())
        } else {
            candidates
                .iter()
                .rev()
                .find(|run| run.paragraph != self.runs[index].paragraph || !run.text.is_empty())
        };
        let Some(next) = next else { return position };
        let edge = Position {
            id: next.id,
            byte: if forward { 0 } else { next.text.len() },
        };
        if next.paragraph == self.runs[index].paragraph {
            self.adjacent(edge, forward, word)
        } else {
            edge
        }
    }

    fn selected_text(&self, selection: Selection) -> Option<String> {
        if selection.anchor == selection.head {
            return None;
        }
        let ordered = OrderedSelection::new(&self.runs, Some(selection))?;
        let mut text = String::new();
        let mut previous = self.runs[ordered.first.0].paragraph;
        for index in ordered.first.0..=ordered.last.0 {
            let run = &self.runs[index];
            if run.paragraph != previous {
                text.push('\n');
                previous = run.paragraph;
            }
            text.push_str(&run.text[ordered.range(index, run.text.len())]);
        }
        Some(text)
    }

    fn replace_selection(&mut self, selection: Selection, text: &str) -> Result<(), String> {
        let Some(ordered) = OrderedSelection::new(&self.runs, Some(selection)) else {
            return Ok(());
        };
        let line_endings = crate::encoding::normalize_lines(text);
        let inserted: String = line_endings
            .chars()
            .filter(|c| {
                matches!(c, '\n' | '\t') || (*c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}'))
            })
            .collect();
        if inserted.len() > 2 * 1024 * 1024 {
            return Err(tr("单次最多插入 2 MiB 文字。").into());
        }
        let typing = self
            .editor
            .as_ref()
            .map(|editor| &editor.typing)
            .cloned()
            .unwrap_or_default();
        let mut changes = Vec::new();
        for index in ordered.first.0..=ordered.last.0 {
            let run = &self.runs[index];
            let range = ordered.range(index, run.text.len());
            let value = if index == ordered.first.0 {
                &inserted
            } else {
                ""
            };
            if range.is_empty() && value.is_empty() {
                continue;
            }
            let before = self.change_at(run.id, run.paragraph);
            let mut after = before.clone();
            let text = format!(
                "{}{value}{}",
                &run.text[..range.start],
                &run.text[range.end..]
            );
            let bytes = run.text[..range.start].encode_utf16().count();
            let old_end = bytes + run.text[range.clone()].encode_utf16().count();
            let new_end = bytes + value.encode_utf16().count();
            let mut formats = replace_formats(
                before.formats.as_deref().unwrap_or_default(),
                bytes,
                old_end,
                new_end,
                text.is_empty(),
            );
            if new_end > bytes && typing != Format::default() {
                formats = format_range(&formats, bytes, new_end, &typing);
            }
            after.formats = (!formats.is_empty()).then_some(formats);
            if text != run.text {
                after.text = Some(text);
            }
            if after != before {
                changes.push(RunChange {
                    id: run.id,
                    paragraph: run.paragraph,
                    before,
                    after,
                });
            }
        }
        let position = Position {
            id: self.runs[ordered.first.0].id,
            byte: ordered.first.1 + inserted.len(),
        };
        self.commit(changes, Some(Selection::caret(position)))?;
        if let Some(editor) = &mut self.editor {
            editor.typing = typing;
        }
        Ok(())
    }

    fn selected_style(&self) -> Option<(&EditableRun, RunStyle)> {
        let selection = self.selection()?;
        let order = OrderedSelection::new(&self.runs, Some(selection))?;
        let run = &self.runs[order.first.0];
        let at = run.text[..order.first.1].encode_utf16().count();
        let formats = self
            .edits
            .formats
            .get(&run.id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut style = format_at(formats, at)
            .map_or_else(|| run.base.clone(), |seg| run.base.with_format(&seg.style));
        if selection.anchor == selection.head {
            style = style.with_format(&self.editor.as_ref()?.typing);
        }
        Some((run, style))
    }

    fn format_toolbar(&mut self, ui: &mut Ui<'_>) {
        let selected = self.selected_style();
        let effective = selected
            .as_ref()
            .map(|(_, style)| style.clone())
            .unwrap_or_default();
        let mut align = selected
            .and_then(|(run, _)| {
                self.edits
                    .paragraphs
                    .get(&run.paragraph)
                    .map(String::as_str)
                    .or(run.base.align.as_deref())
            })
            .unwrap_or("left");
        let mut patch = Format::default();
        patch.bold = mode_button(
            ui,
            tr("加粗 (Ctrl+B)"),
            IconName::Bold,
            effective.bold == Some(true),
        )
        .then_some(effective.bold != Some(true));
        patch.italic = mode_button(
            ui,
            tr("斜体 (Ctrl+I)"),
            IconName::Italic,
            effective.italic == Some(true),
        )
        .then_some(effective.italic != Some(true));
        patch.underline = mode_button(
            ui,
            tr("下划线 (Ctrl+U)"),
            IconName::Underline,
            effective.underline == Some(true),
        )
        .then_some(effective.underline != Some(true));
        let mut size = effective.size.unwrap_or(11.0).clamp(1.0, 400.0);
        if ui
            .number_input(&mut size, 1.0..=400.0)
            .step(0.5)
            .decimals(1)
            .w(72)
            .aria_label(tr("字号（磅）"))
            .changed()
        {
            patch.size = Some((size * 2.0).round() / 2.0);
        }
        let mut color = effective
            .color
            .as_deref()
            .and_then(parse_color)
            .unwrap_or(Color::hex(0x000000));
        if ui
            .color_picker(&mut color)
            .aria_label(tr("文字颜色"))
            .changed()
        {
            let [r, g, b] = [color.r, color.g, color.b].map(|value| (value * 255.0).round() as u8);
            patch.color = Some(format!("{r:02X}{g:02X}{b:02X}"));
        }
        let mut font = effective.font.as_deref().unwrap_or("");
        let mut fonts = vec![
            ("", tr("字体")),
            ("Noto Sans SC", "Noto Sans SC"),
            ("Calibri", "Calibri"),
            ("Arial", "Arial"),
            ("Consolas", "Consolas"),
            ("宋体", "宋体"),
            ("微软雅黑", "微软雅黑"),
            ("等线", "等线"),
        ];
        if !fonts.iter().any(|(family, _)| *family == font) {
            fonts.push((font, font));
        }
        if ui
            .select(&mut font, &fonts)
            .small()
            .w(100)
            .aria_label(tr("字体"))
            .changed()
            && !font.is_empty()
        {
            patch.font = Some(font.to_owned());
        }
        let alignment = ui
            .select(
                &mut align,
                &[
                    ("left", tr("左对齐")),
                    ("center", tr("居中")),
                    ("right", tr("右对齐")),
                    ("both", tr("两端对齐")),
                ],
            )
            .small()
            .w(104)
            .aria_label(tr("段落对齐"))
            .changed()
            .then(|| align.to_owned());
        if patch != Format::default() || alignment.is_some() {
            self.error = self
                .apply_format(&patch, alignment)
                .err()
                .unwrap_or_default();
            self.editor.as_mut().unwrap().focus = patch.size.is_none();
            ui.request_repaint();
        }
    }

    fn apply_format(&mut self, patch: &Format, align: Option<String>) -> Result<(), String> {
        let selection = self.selection();
        let Some(order) = OrderedSelection::new(&self.runs, selection) else {
            return Ok(());
        };
        let mut changes = Vec::new();
        let mut previous = None;
        let typing = self
            .editor
            .as_ref()
            .map(|editor| editor.typing.clone())
            .unwrap_or_default();
        for index in order.first.0..=order.last.0 {
            let run = &self.runs[index];
            let before = self.change_at(run.id, run.paragraph);
            let mut after = before.clone();
            let range = order.range(index, run.text.len());
            if !range.is_empty() && *patch != Format::default() {
                let from = run.text[..range.start].encode_utf16().count();
                let to = from + run.text[range].encode_utf16().count();
                after.formats = Some(format_range(
                    before.formats.as_deref().unwrap_or_default(),
                    from,
                    to,
                    patch,
                ));
            }
            if align.is_some() && previous != Some(run.paragraph) {
                after.align.clone_from(&align);
                previous = Some(run.paragraph);
            }
            if after != before {
                changes.push(RunChange {
                    id: run.id,
                    paragraph: run.paragraph,
                    before,
                    after,
                });
            }
        }
        self.commit(changes, selection)?;
        if order.first == order.last {
            if let Some(editor) = &mut self.editor {
                editor.typing = patch_format(typing, patch);
            }
        }
        Ok(())
    }

    fn commit(
        &mut self,
        changes: Vec<RunChange>,
        selection: Option<Selection>,
    ) -> Result<(), String> {
        if changes.is_empty() {
            if selection != self.selection() {
                if let Some(selection) = selection {
                    self.set_selection(selection, false);
                }
            }
            return Ok(());
        }
        let command = Command {
            changes,
            page: self.page,
            section: self.section,
            anchor: self
                .layout
                .get(self.page)
                .and_then(|page| page.first())
                .copied(),
            before_selection: self.selection(),
            after_selection: selection,
        };
        self.apply_command(&command, false);
        if let Err(error) = self.load_page(self.page) {
            self.apply_command(&command, true);
            self.load_page(self.page)?;
            return Err(error);
        }
        self.redo.clear();
        let bytes = command.size();
        if bytes > 16 * 1024 * 1024 {
            self.undo.clear();
        } else {
            self.undo.push_back(command);
            let mut size = self.undo.iter().map(Command::size).sum::<usize>();
            while self.undo.len() > 64 || size > 16 * 1024 * 1024 {
                size -= self.undo.pop_front().unwrap().size();
            }
        }
        Ok(())
    }

    fn apply_command(&mut self, command: &Command, undo: bool) {
        self.find.invalidate();
        self.pagination_pending |= command.section == 0;
        for change in &command.changes {
            let state = if undo { &change.before } else { &change.after };
            put(&mut self.edits.text, change.id, &state.text);
            put(&mut self.edits.formats, change.id, &state.formats);
            put(&mut self.edits.paragraphs, change.paragraph, &state.align);
        }
        if let Some(editor) = &mut self.editor {
            editor.typing = Format::default();
            editor.selection = if undo {
                command.before_selection
            } else {
                command.after_selection
            };
            editor.preferred_x = None;
            editor.reveal = true;
        }
    }

    fn change_at(&self, id: usize, paragraph: usize) -> Change {
        Change {
            text: self.edits.text.get(&id).cloned(),
            formats: self.edits.formats.get(&id).cloned(),
            align: self.edits.paragraphs.get(&paragraph).cloned(),
        }
    }

    fn history(&mut self, undo: bool) -> Result<(), String> {
        let command = if undo {
            self.undo.pop_back()
        } else {
            self.redo.pop()
        };
        let Some(command) = command else {
            return Ok(());
        };
        let (previous_section, previous_selection) = (self.section, self.selection());
        self.apply_command(&command, undo);
        self.section = command.section;
        let result = self.load_page(self.page_for(command.page, command.anchor));
        if result.is_err() {
            self.apply_command(&command, !undo);
            self.section = previous_section;
            if let Some(editor) = &mut self.editor {
                editor.selection = previous_selection;
            }
        }
        if undo == result.is_ok() {
            self.redo.push(command);
        } else {
            self.undo.push_back(command);
        }
        self.validate_selection();
        result
    }
}

impl Command {
    fn size(&self) -> usize {
        self.changes
            .iter()
            .flat_map(|run| [&run.before, &run.after])
            .map(|change| {
                change.text.as_ref().map_or(0, String::len)
                    + change.formats.as_ref().map_or(0, |segments| {
                        segments
                            .iter()
                            .map(|seg| {
                                std::mem::size_of::<Segment>()
                                    + seg.style.font.as_ref().map_or(0, String::len)
                            })
                            .sum()
                    })
            })
            .sum()
    }
}

fn put<T: Clone>(map: &mut std::collections::BTreeMap<usize, T>, id: usize, value: &Option<T>) {
    if let Some(value) = value {
        map.insert(id, value.clone());
    } else {
        map.remove(&id);
    }
}

fn editable_runs(block: &WordBlock, edits: &WordChanges, result: &mut Vec<EditableRun>) {
    match block {
        WordBlock::Paragraph { spans, style, pid } => {
            let mut text_runs = spans
                .iter()
                .filter_map(|run| run.text_slot().map(|(id, text)| (id, text, run)));
            let Some(paragraph) = pid
                .as_ref()
                .and_then(serde_json::Value::as_u64)
                .map(|id| id as usize)
                .or_else(|| text_runs.clone().next().map(|(id, _, _)| id))
            else {
                return;
            };
            let base = style.as_ref().cloned().unwrap_or_default();
            result.extend(text_runs.by_ref().map(|(id, text, run)| EditableRun {
                id,
                paragraph,
                text: edits.text.get(&id).map_or(text, String::as_str).to_owned(),
                base: base.overlay(run.style.as_ref()),
            }));
        }
        WordBlock::Table { rows, .. } => {
            for block in rows.iter().flatten().flat_map(|cell| &cell.blocks) {
                editable_runs(block, edits, result);
            }
        }
        WordBlock::Unsupported => {}
    }
}

fn parse_color(color: &str) -> Option<Color> {
    u32::from_str_radix(color.trim_start_matches('#'), 16)
        .ok()
        .map(Color::hex)
}

fn append_runs(
    runs: &mut Vec<WordSpan>,
    text: &str,
    id: Option<usize>,
    base: &RunStyle,
    formats: &[Segment],
) {
    let mut append = |range: Range<usize>, style| {
        runs.push(WordSpan {
            position: id.map(|id| Position {
                id,
                byte: range.start,
            }),
            text: text[range].to_owned(),
            style,
        });
    };
    if formats.is_empty() || text.is_empty() {
        let style = formats
            .iter()
            .find(|seg| seg.from == 0 && seg.to == 0)
            .map_or_else(|| base.clone(), |seg| base.with_format(&seg.style));
        append(0..text.len(), style);
        return;
    }
    let mut bytes = vec![Some(0)];
    for (at, character) in text.char_indices() {
        if character.len_utf16() == 2 {
            bytes.push(None);
        }
        bytes.push(Some(at + character.len_utf8()));
    }
    let mut cursor = 0;
    for seg in formats {
        let (Some(&Some(from)), Some(&Some(to))) = (bytes.get(seg.from), bytes.get(seg.to)) else {
            continue;
        };
        if from < cursor || from > to {
            continue;
        }
        if from > cursor {
            append(cursor..from, base.clone());
        }
        if from < to {
            append(from..to, base.with_format(&seg.style));
        }
        cursor = to;
    }
    if cursor < text.len() {
        append(cursor..text.len(), base.clone());
    }
}

fn format_range(formats: &[Segment], from: usize, to: usize, patch: &Format) -> Vec<Segment> {
    let mut edges = vec![from, to];
    edges.extend(formats.iter().flat_map(|seg| [seg.from, seg.to]));
    edges.sort_unstable();
    edges.dedup();
    if edges.len() == 1 {
        let style = formats
            .first()
            .map(|seg| seg.style.clone())
            .unwrap_or_default();
        return vec![Segment {
            from,
            to,
            style: patch_format(style, patch),
        }];
    }
    let mut result = Vec::new();
    for edge in edges.windows(2) {
        let a = edge[0];
        let b = edge[1];
        let style = formats
            .iter()
            .find(|seg| seg.from <= a && seg.to >= b)
            .map(|seg| seg.style.clone())
            .unwrap_or_default();
        let style = if a >= from && b <= to {
            patch_format(style, patch)
        } else {
            style
        };
        push_segment(&mut result, a, b, style);
    }
    result
}

fn patch_format(mut base: Format, patch: &Format) -> Format {
    base.bold = patch.bold.or(base.bold);
    base.italic = patch.italic.or(base.italic);
    base.underline = patch.underline.or(base.underline);
    base.size = patch.size.or(base.size);
    base.color = patch.color.clone().or(base.color);
    base.font = patch.font.clone().or(base.font);
    base
}

fn push_segment(out: &mut Vec<Segment>, from: usize, to: usize, style: Format) {
    if from >= to || style == Format::default() {
        return;
    }
    if let Some(last) = out
        .last_mut()
        .filter(|last| last.to == from && last.style == style)
    {
        last.to = to;
    } else {
        out.push(Segment { from, to, style });
    }
}

fn format_at(formats: &[Segment], at: usize) -> Option<&Segment> {
    formats
        .iter()
        .find(|seg| seg.from <= at && at < seg.to)
        .or_else(|| formats.iter().find(|seg| seg.to == at))
}

fn replace_formats(
    formats: &[Segment],
    start: usize,
    end: usize,
    new_end: usize,
    empty: bool,
) -> Vec<Segment> {
    let inherited = format_at(formats, start);
    let mut result = Vec::new();
    for seg in formats {
        push_segment(&mut result, seg.from, seg.to.min(start), seg.style.clone());
    }
    if let Some(seg) = inherited {
        push_segment(&mut result, start, new_end, seg.style.clone());
    }
    for seg in formats.iter().filter(|seg| seg.to > end) {
        push_segment(
            &mut result,
            new_end + seg.from.max(end) - end,
            new_end + seg.to - end,
            seg.style.clone(),
        );
    }
    if empty {
        if let Some(seg) = inherited {
            result.push(Segment {
                from: 0,
                to: 0,
                style: seg.style.clone(),
            });
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_turns_word_pages_only_at_the_edge() {
        struct Reader(OfficeDocument, PathBuf, FileVersion);
        impl cpui::App for Reader {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(ui, &self.1, &self.2, false, 1.0, true);
            }
        }
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../验收样本/图文笔记.docx");
        let version = FileVersion::read(&path).unwrap();
        let mut doc = OfficeDocument::open(&path, "docx").unwrap();
        doc.layout.resize(3, doc.layout[0].clone());
        doc.pages = doc.layout.len();
        let mut app = Reader(doc, path, version);
        let mut surface = cpui::Offscreen::new(480., 300., 1.).unwrap();
        let mut ctx = cpui::Context::new(cpui::Theme {
            motion: 0.,
            ..cpui::Theme::light()
        });
        ctx.input.pointer = Some((200., 170.));
        for _ in 0..3 {
            ctx.frame(&mut surface, &mut app);
        }
        ctx.input.scroll = 50.;
        ctx.frame(&mut surface, &mut app);
        assert_eq!(app.0.page, 0);
        ctx.input.scroll = 5000.;
        ctx.frame(&mut surface, &mut app);
        assert_eq!(app.0.page, 0);
        for _ in 0..2 {
            ctx.input.scroll = 5000.;
            ctx.frame(&mut surface, &mut app);
        }
        assert_eq!(app.0.page, 1);
        ctx.frame(&mut surface, &mut app);
        app.0.next_wheel_turn = std::time::Duration::ZERO;
        ctx.input.scroll = -5000.;
        ctx.frame(&mut surface, &mut app);
        ctx.input.scroll = -50.;
        ctx.frame(&mut surface, &mut app);
        assert_eq!(app.0.page, 0);
        assert!(!app.0.dirty());
    }

    #[test]
    fn epub_displays_the_body_heading_once_and_uses_the_title_for_unheaded_chapters() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reader.epub");
        let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for (path, contents) in [
            (
                "META-INF/container.xml",
                r#"<container><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>"#,
            ),
            (
                "book.opf",
                r#"<package><manifest><item id="one" href="one.xhtml"/><item id="two" href="two.xhtml"/></manifest><spine><itemref idref="one"/><itemref idref="two"/></spine></package>"#,
            ),
            (
                "one.xhtml",
                "<html><head><title>书名 · 第一章</title></head><body><h1>第一章</h1><p>正文一</p></body></html>",
            ),
            (
                "two.xhtml",
                "<html><head><title>第二章</title></head><body><p>正文二</p></body></html>",
            ),
        ] {
            archive.start_file(path, zip::write::SimpleFileOptions::default()).unwrap();
            archive.write_all(contents.as_bytes()).unwrap();
        }
        archive.finish().unwrap();

        let mut doc = OfficeDocument::open(&path, "epub").unwrap();
        assert!(matches!(doc.blocks.as_slice(),
            [Block::Heading(heading), Block::Text(body)] if heading == "第一章" && body == "正文一"
        ));
        doc.restore_page(1).unwrap();
        assert!(matches!(doc.blocks.as_slice(),
            [Block::Heading(heading), Block::Text(body)] if heading == "第二章" && body == "正文二"
        ));
    }

    fn replace_run(doc: &mut OfficeDocument, id: usize, text: &str) {
        let run = doc.runs.iter().find(|run| run.id == id).unwrap();
        let selection = Selection {
            anchor: Position { id, byte: 0 },
            head: Position {
                id,
                byte: run.text.len(),
            },
        };
        doc.editor.get_or_insert_with(Editor::default).selection = Some(selection);
        doc.replace_selection(selection, text).unwrap();
    }

    #[test]
    fn searches_word_pages_tables_and_margins_with_draft_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("查找.docx");
        fs::write(&path, include_bytes!("../../验收样本/图文笔记.docx")).unwrap();
        let mut doc = OfficeDocument::open(&path, "docx").unwrap();
        let cancel = AtomicBool::new(false);
        let mut find = Find::default();
        let across_formats = doc.scan("春天的记录，请", &cancel).unwrap();
        let hit = find.accept(Ok(across_formats), true).unwrap();
        assert_eq!(hit.page, 0);
        let mut index = 0;
        visit_text(&doc.blocks, &mut index, &mut |block, text| {
            if block == hit.offset.block {
                assert!(text[hit.offset.byte..].starts_with("春天的记录，请"));
            }
            true
        });
        assert_eq!(
            find.accept(doc.scan("山茶初开", &cancel), true)
                .unwrap()
                .page,
            0
        );
        let header = find.accept(doc.scan("验收", &cancel), false).unwrap();
        assert!(header.page >= doc.pages);
        let id = doc
            .runs
            .iter()
            .find(|run| run.text == "纸上花园")
            .unwrap()
            .id;
        replace_run(&mut doc, id, "新草稿关键字");
        assert!(find
            .accept(doc.scan("新草稿关键字", &cancel), true)
            .is_some());
        assert!(find.accept(doc.scan("纸上花园", &cancel), true).is_none());

        cancel.store(true, Ordering::Relaxed);
        assert!(find
            .accept(doc.scan("新草稿关键字", &cancel), true)
            .is_none());
    }

    #[test]
    fn marks_utf8_across_adjacent_styled_runs() {
        let mark = Mark {
            block: 0,
            offset: "甲".len(),
            query: "😀乙",
            reveal: false,
        };
        assert_eq!(
            marked_parts("甲😀", 0, Some(mark)),
            [("甲", false), ("😀", true), ("", false)],
        );
        assert_eq!(
            marked_parts("乙丙", "甲😀".len(), Some(mark)),
            [("", false), ("乙", true), ("丙", false)],
        );
    }

    #[test]
    fn hidden_word_preserves_history_and_edit_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("大文档.docx");
        let mut bytes = vec![0; LARGE_DOCUMENT_BYTES as usize];
        bytes.extend_from_slice(include_bytes!("../../验收样本/图文笔记.docx"));
        fs::write(&path, bytes).unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let source_version = version.clone();
        let mut doc = OfficeDocument::open(&path, "docx").unwrap();
        doc.section = 1;
        doc.load_page(0).unwrap();
        let id = doc
            .runs
            .iter()
            .find(|run| run.text.contains("验收"))
            .unwrap()
            .id;
        replace_run(&mut doc, id, "第一次修改");
        replace_run(&mut doc, id, "第二次修改");
        assert!(doc.release_hidden(&version));
        assert!(doc.file.is_none() && doc.images.is_empty());
        assert!(doc.blocks.is_empty() && doc.layout.is_empty());
        assert_eq!(doc.draft().text[&id], "第二次修改");
        assert_eq!(doc.undo.len(), 2);

        let restored = doc.restore_from_disk(path.clone(), version.clone())().unwrap();
        doc.install(restored);
        assert_eq!(doc.section, 1);
        assert_eq!(doc.draft().text[&id], "第二次修改");
        doc.history(true).unwrap();
        assert_eq!(doc.draft().text[&id], "第一次修改");
        doc.history(false).unwrap();
        assert_eq!(doc.draft().text[&id], "第二次修改");

        let output = dir.path().join("副本.docx");
        doc.save(
            SaveTarget {
                source: &path,
                destination: Some(&output),
            },
            &mut version,
        )
        .unwrap();
        let mut saved = OfficeDocument::open(&output, "docx").unwrap();
        saved.section = 1;
        saved.load_page(0).unwrap();
        assert!(saved.runs.iter().any(|run| run.text == "第二次修改"));
        assert!(!doc.dirty());

        fs::write(&path, b"external edit").unwrap();
        assert!(doc.restore_from_disk(path, source_version)().is_err());
    }

    #[test]
    fn legacy_word_edits_and_drafts_are_saved_as_docx_without_touching_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("旧版笔记.doc");
        let destination = dir.path().join("新笔记.docx");
        let original = include_bytes!("../../验收样本/旧版笔记.doc");
        fs::write(&source, original).unwrap();
        let mut version = FileVersion::read(&source).unwrap();
        let mut doc = OfficeDocument::open(&source, "doc").unwrap();
        assert!(doc.can_save());
        assert_eq!(doc.conversion_extension(), Some("docx"));

        let id = doc.runs.iter().find(|run| !run.text.is_empty()).unwrap().id;
        replace_run(&mut doc, id, "迁移后的笔记");
        let edits = doc.draft();
        let mut restored = OfficeDocument::open(&source, "doc").unwrap();
        restored.restore(&edits).unwrap();
        assert!(restored
            .save(SaveTarget::in_place(&source), &mut version)
            .is_err());
        fs::write(&destination, b"occupied").unwrap();
        let target = SaveTarget {
            source: &source,
            destination: Some(&destination),
        };
        assert!(restored.save(target, &mut version).is_err());
        assert!(restored.dirty());
        assert_eq!(fs::read(&destination).unwrap(), b"occupied");
        fs::remove_file(&destination).unwrap();
        restored.save(target, &mut version).unwrap();

        assert_eq!(fs::read(&source).unwrap(), original.as_slice());
        assert_eq!(restored.conversion_extension(), None);
        assert!(!restored.dirty());
        let reopened = OfficeDocument::open(&destination, "docx").unwrap();
        assert!(reopened.runs.iter().any(|run| run.text == "迁移后的笔记"));
    }

    #[test]
    fn formats_survive_draft_undo_and_editing_a_saved_split_run() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("图文.docx");
        fs::write(&path, include_bytes!("../../验收样本/图文笔记.docx")).unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut doc = OfficeDocument::open(&path, "docx").unwrap();
        let id = doc
            .runs
            .iter()
            .find(|run| run.text == "纸上花园")
            .unwrap()
            .id;
        replace_run(&mut doc, id, "甲😀乙");
        doc.set_selection(
            Selection {
                anchor: Position {
                    id,
                    byte: "甲".len(),
                },
                head: Position {
                    id,
                    byte: "甲😀".len(),
                },
            },
            false,
        );
        let patch = Format {
            underline: Some(true),
            color: Some("0B7F54".into()),
            ..Format::default()
        };
        doc.apply_format(&patch, Some("right".into())).unwrap();
        assert_eq!(
            (doc.edits.formats[&id][0].from, doc.edits.formats[&id][0].to),
            (1, 3)
        );
        doc.history(true).unwrap();
        assert!(doc.edits.formats.is_empty());
        doc.history(true).unwrap();
        assert!(!doc.dirty());
        doc.history(false).unwrap();
        doc.history(false).unwrap();
        let draft = serde_json::to_vec(&doc.draft()).unwrap();
        let mut recovered = OfficeDocument::open(&path, "docx").unwrap();
        recovered
            .restore(&serde_json::from_slice(&draft).unwrap())
            .unwrap();
        recovered
            .save(SaveTarget::in_place(&path), &mut version)
            .unwrap();
        assert!(!recovered.dirty());
        let glyph = recovered.runs.iter().find(|run| run.text == "😀").unwrap();
        assert_eq!(glyph.base.underline, Some(true));
        assert_eq!(glyph.base.color.as_deref(), Some("0B7F54"));
        assert_eq!(glyph.base.align.as_deref(), Some("right"));
        assert!(recovered.images.values().any(Option::is_some));
        let id = glyph.id;
        replace_run(&mut recovered, id, "原生");
        recovered
            .save(SaveTarget::in_place(&path), &mut version)
            .unwrap();
        let reopened = OfficeDocument::open(&path, "docx").unwrap();
        let run = reopened.runs.iter().find(|run| run.text == "原生").unwrap();
        assert_eq!(run.base.underline, Some(true));
        assert!(reopened.runs.iter().any(|run| run.text == "甲"));
        assert!(reopened.runs.iter().any(|run| run.text == "乙"));
        assert!(reopened.images.values().any(Option::is_some));
    }

    #[test]
    fn replaces_across_runs_and_removes_a_saved_line_break() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("正文.docx");
        fs::write(&path, include_bytes!("../../验收样本/图文笔记.docx")).unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut doc = OfficeDocument::open(&path, "docx").unwrap();
        let start = doc
            .runs
            .iter()
            .find(|run| run.text == "春天的记录")
            .unwrap();
        let end = doc
            .runs
            .iter()
            .find(|run| run.text.starts_with("，请把这句"))
            .unwrap();
        let (first, second) = (start.id, end.id);
        let selection = Selection {
            anchor: Position {
                id: first,
                byte: "春天".len(),
            },
            head: Position {
                id: second,
                byte: "，请".len(),
            },
        };
        assert_eq!(doc.selected_text(selection).as_deref(), Some("的记录，请"));
        doc.set_selection(selection, false);
        doc.replace_selection(selection, "😀\n新").unwrap();
        assert_eq!(doc.draft().text[&first], "春天😀\n新");
        assert!(doc.draft().text[&second].starts_with("把这句"));
        doc.history(true).unwrap();
        assert!(!doc.dirty());
        doc.history(false).unwrap();
        doc.save(SaveTarget::in_place(&path), &mut version).unwrap();
        let line_break = doc.runs.iter().find(|run| run.text == "\n").unwrap();
        let id = line_break.id;
        assert_eq!(
            doc.adjacent(Position { id, byte: 0 }, true, false),
            Position { id, byte: 1 }
        );
        replace_run(&mut doc, id, "");
        doc.save(SaveTarget::in_place(&path), &mut version).unwrap();
        assert!(!doc.runs.iter().any(|run| run.text == "\n"));
        let result = doc.scan("春天😀新把这句", &AtomicBool::new(false)).unwrap();
        assert!(Find::default().accept(Ok(result), true).is_some());
        assert!(doc.images.values().any(Option::is_some));
    }

    #[test]
    fn editing_before_a_styled_emoji_moves_utf16_boundaries() {
        let seg = Segment {
            from: 1,
            to: 3,
            style: Format {
                bold: Some(true),
                ..Format::default()
            },
        };
        let adjusted = replace_formats(&[seg], 0, 0, 2, false);
        assert_eq!((adjusted[0].from, adjusted[0].to), (3, 5));
    }

    #[test]
    fn header_edits_follow_the_active_part_during_undo_and_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("页眉.docx");
        fs::write(&path, include_bytes!("../../验收样本/图文笔记.docx")).unwrap();
        let mut version = FileVersion::read(&path).unwrap();
        let mut doc = OfficeDocument::open(&path, "docx").unwrap();
        doc.section = 1;
        doc.load_page(0).unwrap();
        let id = doc
            .runs
            .iter()
            .find(|run| run.text.contains("验收"))
            .unwrap()
            .id;
        replace_run(&mut doc, id, "页眉改动");
        doc.section = 0;
        doc.load_page(0).unwrap();
        doc.history(true).unwrap();
        assert_eq!(doc.section, 1);
        assert!(!doc.dirty());
        doc.history(false).unwrap();
        doc.save(SaveTarget::in_place(&path), &mut version).unwrap();
        assert_eq!(doc.section, 1);
        assert!(doc.runs.iter().any(|run| run.text == "页眉改动"));
        doc.section = 0;
        doc.load_page(0).unwrap();
        assert!(doc.runs.iter().any(|run| run.text == "纸上花园"));
    }

    #[test]
    fn vertical_spans_leave_room_for_cells_on_following_rows() {
        let cell = |column, span, row_span| Cell {
            blocks: Vec::new(),
            column,
            span,
            row_span,
            width: None,
            fill: None,
        };
        let rows = vec![
            vec![cell(Some(0), 2, 2), cell(Some(2), 1, 1)],
            vec![cell(Some(2), 1, 1)],
            vec![cell(None, 1, 1), cell(None, 2, 1)],
        ];
        let (placed, width) = place_cells(&rows);
        assert_eq!(width, 3);
        let coordinates: Vec<_> = placed
            .iter()
            .map(|c| (c.row, c.end_row, c.col, c.end_col))
            .collect();
        assert_eq!(
            coordinates,
            [
                (0, 2, 0, 2),
                (0, 1, 2, 3),
                (1, 2, 2, 3),
                (2, 3, 0, 1),
                (2, 3, 1, 3)
            ]
        );
    }

    #[test]
    fn split_paragraph_opens_the_run_on_the_visible_page() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("分页.docx");
        fs::write(&path, include_bytes!("../../验收样本/图文笔记.docx")).unwrap();
        let doc = OfficeDocument::open(&path, "docx").unwrap();
        let raw = serde_json::json!({
            "type":"p", "pid":12, "style":{"marker":"1."},
            "spans":[{"id":12,"text":"前页"},{"type":"page"},{"id":13,"text":"后页"}]
        });
        let blocks = doc.word_block(read_unit(&raw, Slice::Spans { from: 2, to: 3 }).unwrap());
        let Block::Paragraph(runs, _) = &blocks[0] else {
            panic!("expected a paragraph")
        };
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].position, Some(Position { id: 13, byte: 0 }));
        assert_eq!(runs[0].text, "后页");
    }
}
