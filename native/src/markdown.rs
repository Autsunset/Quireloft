use crate::locale::tr;
use crate::math_view::{Formula, MathView};
use crate::svg_view::{RasterTarget, SvgImage};
use cpui::{IconName, Ui};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

const BLOCKS_PER_PAGE: usize = 64;
const MAX_PREVIEW_BYTES: usize = 2 * 1024 * 1024;
const MAX_DIAGRAMS_PER_PAGE: usize = 16;
const MAX_DIAGRAM_PIXELS: u64 = 8_000_000;
const BODY_WIDTH: f32 = 780.0;
const EDIT_DELAY: Duration = Duration::from_millis(75);
const MAX_EDIT_DELAY: Duration = Duration::from_millis(300);

type Diagrams = Vec<Result<SvgImage, String>>;
type DiagramPage = (u64, usize, RasterTarget);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    Source,
    #[default]
    Read,
    Split,
}

#[derive(Clone, Copy, Default)]
enum PreviewFormat {
    #[default]
    Markdown,
    Latex,
    Html,
}

impl PreviewFormat {
    fn parse(self, source: &str) -> Result<Parsed, String> {
        match self {
            Self::Markdown => parse(source),
            Self::Latex => parse(&quireloft_office::latex_preview_markdown(source)),
            Self::Html => {
                // Drop the temporary DOM before building the paged reading view.
                let markdown = dom_query::Document::from(source).md(None);
                parse(&markdown)
            }
        }
    }
}

#[derive(Default)]
pub struct Markdown {
    pub mode: Mode,
    pub split_width: f32,
    outline_visible: bool,
    outline_width: f32,
    revision: u64,
    rendered: Option<u64>,
    editing: Option<EditBurst>,
    document: Option<Parsed>,
    task: Option<Receiver<(u64, Result<Parsed, String>)>>,
    error: Option<String>,
    page: usize,
    scroll_to: Option<usize>,
    outline: Option<usize>,
    format: PreviewFormat,
    math: MathView,
    diagrams: Diagrams,
    diagram_page: Option<DiagramPage>,
    diagram_task: Option<Receiver<(DiagramPage, Diagrams)>>,
    asset_page: usize,
    diagram_revision: u64,
    math_revision: u64,
}

struct EditBurst {
    revision: u64,
    first: Duration,
    last: Duration,
}

struct Parsed {
    headings: Vec<(Option<usize>, String)>,
    blocks: Vec<Block>,
}

impl Parsed {
    fn page(&self, page: usize) -> &[Block] {
        let start = (page * BLOCKS_PER_PAGE).min(self.blocks.len());
        &self.blocks[start..(start + BLOCKS_PER_PAGE).min(self.blocks.len())]
    }
}

fn diagrams(blocks: &[Block]) -> impl Iterator<Item = &str> {
    blocks
        .iter()
        .filter_map(|block| match block {
            Block::Diagram(source) => Some(source.as_str()),
            _ => None,
        })
        .take(MAX_DIAGRAMS_PER_PAGE)
}

fn formulas(blocks: &[Block]) -> impl Iterator<Item = &Formula> {
    blocks.iter().flat_map(spans).filter_map(Span::formula)
}

enum Block {
    Text(Line),
    Table(Vec<Row>),
    Code { language: String, source: String },
    Diagram(String),
    Rule,
}

type Row = Vec<Vec<Span>>;

#[derive(Default)]
struct Line {
    depth: usize,
    quote: bool,
    heading: usize,
    spans: Vec<Span>,
}

#[derive(Clone, Copy, Default)]
struct Format {
    bold: bool,
    italic: bool,
    mono: bool,
    link: bool,
}

#[derive(Clone)]
enum Span {
    Text(String, Format),
    Math(Formula),
}

impl Span {
    fn text(&self) -> &str {
        match self {
            Self::Text(text, _) | Self::Math((text, _)) => text,
        }
    }

    fn formula(&self) -> Option<&Formula> {
        match self {
            Self::Math(formula) => Some(formula),
            Self::Text(..) => None,
        }
    }
}

impl Markdown {
    pub fn latex() -> Self {
        Self {
            format: PreviewFormat::Latex,
            ..Self::default()
        }
    }

    pub fn html() -> Self {
        Self {
            format: PreviewFormat::Html,
            ..Self::default()
        }
    }

    pub fn is_html(&self) -> bool {
        matches!(self.format, PreviewFormat::Html)
    }

    pub fn release_hidden(&mut self) -> bool {
        let mut released = self.release_previews();
        if self
            .task
            .as_ref()
            .is_some_and(|task| !matches!(task.try_recv(), Err(TryRecvError::Empty)))
        {
            self.task = None;
            released = true;
        }
        if self
            .document
            .as_ref()
            .is_some_and(|doc| self.is_html() || doc.blocks.len() > BLOCKS_PER_PAGE)
        {
            self.document = None;
            self.rendered = None;
            released = true;
        }
        released
    }

    fn release_previews(&mut self) -> bool {
        let released = !self.diagrams.is_empty();
        self.diagrams.clear();
        self.diagram_page = None;
        if let Some(task) = &self.diagram_task {
            if !matches!(task.try_recv(), Err(TryRecvError::Empty)) {
                self.diagram_task = None;
            }
        }
        self.math.release() || released
    }

    fn update_diagrams(&mut self, ui: &Ui<'_>, key: DiagramPage) {
        if let Some(task) = &self.diagram_task {
            match task.try_recv() {
                Ok((rendered_key, diagrams)) => {
                    if rendered_key == key {
                        self.diagram_page = Some(key);
                        self.diagrams = diagrams;
                    }
                }
                Err(TryRecvError::Disconnected) => self.diagram_page = Some(key),
                Err(TryRecvError::Empty) => return,
            }
            self.diagram_task = None;
        }
        if self.diagram_page == Some(key) {
            return;
        }
        self.diagrams.clear();
        let Some(document) = &self.document else {
            return;
        };
        let requests: Vec<_> = diagrams(document.page(self.page))
            .map(str::to_owned)
            .collect();
        if requests.is_empty() {
            self.diagram_page = Some(key);
            return;
        }
        let (send, receive) = mpsc::channel();
        let wake = ui.waker();
        std::thread::spawn(move || {
            let mut pixels = 0;
            let diagrams = requests
                .into_iter()
                .map(|source| {
                    if pixels >= MAX_DIAGRAM_PIXELS {
                        return Err(tr("本页的 Mermaid 位图超过预览上限。").into());
                    }
                    crate::mermaid::render(&source, key.2).and_then(|image| {
                        let (w, h) = image.bitmap.size();
                        pixels += u64::from(w) * u64::from(h);
                        if pixels > MAX_DIAGRAM_PIXELS {
                            Err(tr("本页的 Mermaid 位图超过预览上限。").into())
                        } else {
                            Ok(image)
                        }
                    })
                })
                .collect();
            if send.send((key, diagrams)).is_ok() {
                wake.wake();
            }
        });
        self.diagram_task = Some(receive);
    }

    fn install(&mut self, document: Parsed) {
        self.page = self.page.min(last_page(document.blocks.len()));
        if self
            .outline
            .is_some_and(|index| !document.headings.iter().any(|(id, _)| *id == Some(index)))
        {
            self.outline = None;
        }
        let previous = self.document.as_ref().map(|old| old.page(self.page));
        let next = document.page(self.page);
        if previous.is_none_or(|old| !diagrams(old).eq(diagrams(next))) {
            self.diagram_revision = self.revision;
        }
        if previous.is_none_or(|old| !formulas(old).eq(formulas(next))) {
            self.math_revision = self.revision;
        }
        self.document = Some(document);
        self.error = None;
    }

    fn select_asset_page(&mut self) {
        if self.asset_page != self.page {
            self.asset_page = self.page;
            self.diagram_revision = self.rendered.unwrap_or(0);
            self.math_revision = self.diagram_revision;
        }
    }

    fn preview_delay(&mut self, now: Duration) -> Duration {
        if self.rendered.is_none() {
            return Duration::ZERO;
        }
        let burst = self.editing.get_or_insert(EditBurst {
            revision: self.revision,
            first: now,
            last: now,
        });
        if burst.revision != self.revision {
            burst.revision = self.revision;
            burst.last = now;
        }
        (burst.last + EDIT_DELAY)
            .min(burst.first + MAX_EDIT_DELAY)
            .saturating_sub(now)
    }

    fn update(&mut self, source: &str, ui: &mut Ui<'_>) {
        if let Some(task) = &self.task {
            match task.try_recv() {
                Ok((revision, result)) => {
                    self.task = None;
                    if revision == self.revision {
                        match result {
                            Ok(document) => self.install(document),
                            Err(error) => {
                                self.document = None;
                                self.error = Some(error);
                            }
                        }
                        self.rendered = Some(revision);
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.task = None;
                    self.rendered = Some(self.revision);
                    self.error = Some(tr("生成预览的任务已中断。").into());
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.task.is_none()
            && self.rendered != Some(self.revision)
            && source.len() <= MAX_PREVIEW_BYTES
        {
            let delay = self.preview_delay(ui.elapsed());
            if !delay.is_zero() {
                ui.request_repaint_after(delay);
                return;
            }
            self.editing = None;
            let (tx, rx) = mpsc::channel();
            let text = source.to_owned();
            let format = self.format;
            let revision = self.revision;
            let wake = ui.waker();
            std::thread::spawn(move || {
                if tx.send((revision, format.parse(&text))).is_ok() {
                    wake.wake();
                }
            });
            self.task = Some(rx);
        }
    }

    pub fn invalidate(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    fn has_outline(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|document| document.headings.len() > 1)
    }

    pub fn outline_control(&mut self, ui: &mut Ui<'_>) {
        if !self.has_outline() {
            return;
        }
        if crate::document_controls::mode_button(
            ui,
            tr("标题目录"),
            IconName::ListTree,
            self.outline_visible,
        ) {
            self.outline_visible = !self.outline_visible;
            ui.request_repaint();
        }
    }

    fn select_heading(&mut self, index: usize) {
        self.outline = Some(index);
        self.page = index / BLOCKS_PER_PAGE;
        self.scroll_to = Some(index);
    }

    fn outline_panel(&mut self, ui: &mut Ui<'_>) {
        let Some(document) = self.document.as_ref().filter(|_| self.has_outline()) else {
            return;
        };
        let mut clicked = None;
        let mut close = false;
        ui.column().fill().p(10).gap(6).children(|ui| {
            ui.row().w_fill().h(28).gap(6).children(|ui| {
                ui.icon(IconName::ListTree).size(15);
                ui.text(tr("标题目录")).font_semibold();
                ui.spacer();
                close = crate::theme::icon_action(ui, IconName::Close, tr("关闭"), true).clicked();
            });
            ui.list(document.headings.len() - 1)
                .row_height(30)
                .fill()
                .show(|ui, row| {
                    let (index, label) = &document.headings[row + 1];
                    let current = self.outline == *index;
                    let theme = ui.theme();
                    let entry = ui.stack().w_fill().h(27).rounded(5);
                    let entry = if current {
                        entry.bg(theme.selection)
                    } else {
                        entry
                    };
                    entry.children(|ui| {
                        let hit = ui
                            .button("")
                            .small()
                            .ghost()
                            .w_fill()
                            .aria_label(label)
                            .response();
                        ui.row().w_fill().h(27).px(7).children(|ui| {
                            let text = ui.text(label).text_sm().w_fill().truncate();
                            if current {
                                text.font_semibold();
                            }
                        });
                        if hit.hovered() {
                            ui.tooltip(&hit, label);
                        }
                        if hit.clicked() {
                            clicked = *index;
                        }
                    });
                });
        });
        if close {
            self.outline_visible = false;
            ui.request_repaint();
        }
        if let Some(index) = clicked {
            self.select_heading(index);
            ui.request_repaint();
        }
    }

    pub fn with_outline(&mut self, ui: &mut Ui<'_>, show: impl FnOnce(&mut Ui<'_>, &mut Self)) {
        if !self.outline_visible || !self.has_outline() {
            show(ui, self);
            return;
        }
        let available = ui.available_width();
        let min = (available / 2.0 - 4.0).clamp(0.0, 150.0);
        let max = (available - 180.0).max(min);
        if self.outline_width <= 0.0 {
            self.outline_width = (available * 0.24).clamp(180.0, 280.0);
        }
        let mut width = self.outline_width;
        let split = ui
            .resizable(&mut width)
            .min(min)
            .max(max)
            .first(|ui| self.outline_panel(ui));
        split.second(|ui| show(ui, self));
        self.outline_width = width;
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, source: &str, zoom: f32) {
        if source.len() > MAX_PREVIEW_BYTES {
            self.document = None;
            self.rendered = None;
            self.error = None;
            self.release_previews();
        }
        self.update(source, ui);
        let Some(document) = &self.document else {
            self.release_previews();
            ui.column().fill().center().children(|ui| {
                ui.text(if source.len() > MAX_PREVIEW_BYTES {
                    tr("预览支持最多 2 MiB 的源码。")
                } else {
                    self.error.as_deref().unwrap_or(tr("正在生成预览…"))
                })
                .muted();
            });
            return;
        };
        let last = last_page(document.blocks.len());
        if last > 0 {
            ui.row().w_fill().px(16).py(6).gap(8).children(|ui| {
                if ui
                    .button(tr("上一段"))
                    .outline()
                    .small()
                    .disabled(self.page == 0)
                    .clicked()
                {
                    self.page -= 1;
                    self.outline = None;
                }
                if ui
                    .button(tr("下一段"))
                    .outline()
                    .small()
                    .disabled(self.page == last)
                    .clicked()
                {
                    self.page += 1;
                    self.outline = None;
                }
                ui.text(format!("{}/{}", self.page + 1, last + 1))
                    .text_sm()
                    .muted();
            });
        }
        if document.blocks.is_empty() {
            self.release_previews();
            ui.column().fill().center().children(|ui| {
                ui.text(tr("文档为空")).muted();
            });
            return;
        }
        let start = self.page * BLOCKS_PER_PAGE;
        let end = (start + BLOCKS_PER_PAGE).min(document.blocks.len());
        self.select_asset_page();
        let width = (ui.available_width() - 44.0).clamp(140.0, BODY_WIDTH * zoom);
        let diagram_key = (
            self.diagram_revision,
            self.page,
            RasterTarget::fit(width, f32::INFINITY, ui.scale_factor()),
        );
        self.update_diagrams(ui, diagram_key);
        let Some(document) = &self.document else {
            return;
        };
        self.math.prepare(
            ui,
            self.math_revision,
            self.page,
            zoom,
            formulas(&document.blocks[start..end]),
        );
        let mut jumped = false;
        ui.key(self.page, |ui| {
            ui.scroll()
                .fill()
                .items_center()
                .px(18)
                .py(22)
                .children(|ui| {
                    ui.column().w(width).gap(16).children(|ui| {
                        let mut rendered = self.diagrams.iter();
                        for (offset, block) in document.blocks[start..end].iter().enumerate() {
                            let index = start + offset;
                            let diagram = if self.diagram_page == Some(diagram_key)
                                && matches!(block, Block::Diagram(_))
                            {
                                rendered.next()
                            } else {
                                None
                            };
                            let (_, response) = ui.key(index, |ui| {
                                ui.column().w_fill().children_with_response(|ui| {
                                    render(
                                        ui,
                                        block,
                                        &self.math,
                                        diagram,
                                        self.diagram_task.is_some(),
                                        zoom,
                                    )
                                })
                            });
                            if self.scroll_to == Some(index) {
                                ui.scroll_into_view(&response);
                                jumped = true;
                            }
                        }
                    });
                });
        });
        if jumped {
            self.scroll_to = None;
        }
    }
}

fn last_page(blocks: usize) -> usize {
    blocks.saturating_sub(1) / BLOCKS_PER_PAGE
}

fn spans(block: &Block) -> impl Iterator<Item = &Span> {
    let (line, rows): (&[Span], &[Row]) = match block {
        Block::Text(line) => (&line.spans, &[]),
        Block::Table(rows) => (&[], rows),
        _ => (&[], &[]),
    };
    line.iter().chain(rows.iter().flatten().flatten())
}

fn render(
    ui: &mut Ui<'_>,
    block: &Block,
    math: &MathView,
    diagram: Option<&Result<SvgImage, String>>,
    pending: bool,
    zoom: f32,
) {
    let theme = ui.theme();
    match block {
        Block::Text(line) => {
            ui.column()
                .w_fill()
                .pl(line.depth.min(8) as f32 * 13.0 + if line.quote { 12.0 } else { 0.0 })
                .children(|ui| {
                    let size = match line.heading {
                        0 => 16.0,
                        1 => 30.0,
                        2 => 23.0,
                        3 => 19.0,
                        _ => 17.0,
                    };
                    rich_with_math(
                        ui,
                        &line.spans,
                        size * zoom,
                        line.heading != 0,
                        line.quote,
                        math,
                        zoom,
                    );
                });
        }
        Block::Table(rows) => {
            let width = ui.available_width();
            let columns = rows.first().map_or(1, |row| row.len().max(1));
            let cell_width = ((width - (columns - 1) as f32) / columns as f32).max(1.0);
            for (index, row) in rows.iter().enumerate() {
                ui.row().gap(1).children(|ui| {
                    for cell in row {
                        ui.column()
                            .w(cell_width)
                            .px(10.min((cell_width / 4.0) as u32))
                            .py(6)
                            .bg(if index == 0 {
                                theme.muted
                            } else {
                                theme.surface
                            })
                            .border(1, theme.border)
                            .children(|ui| {
                                rich_with_math(
                                    ui,
                                    cell,
                                    14.5 * zoom,
                                    index == 0,
                                    false,
                                    math,
                                    zoom,
                                );
                            });
                    }
                });
            }
        }
        Block::Code { language, source } => {
            ui.column()
                .w_fill()
                .p(12)
                .gap(5)
                .border(1, theme.border)
                .bg(theme.surface)
                .children(|ui| {
                    if !language.is_empty() {
                        ui.text(language).text_sm().muted();
                    }
                    ui.rich_text::<()>(|text| {
                        text.text(source).mono();
                    })
                    .w_fill()
                    .text_size(14.0 * zoom)
                    .line_height(22.0 * zoom)
                    .selectable();
                });
        }
        Block::Rule => ui.separator(),
        Block::Diagram(source) => {
            if let Some(Ok(image)) = diagram {
                let (w, h) = image.fit(ui.available_width(), f32::INFINITY);
                ui.column().w_fill().items_center().children(|ui| {
                    ui.image(&image.bitmap).size(w, h).alt(tr("Mermaid 图表"));
                });
            } else {
                ui.column().w_fill().p(10).gap(4).bordered().children(|ui| {
                    let label = diagram.and_then(|result| result.as_ref().err()).map_or(
                        if pending {
                            tr("正在绘制 Mermaid…")
                        } else {
                            tr("此 Mermaid 图表暂无预览。")
                        },
                        String::as_str,
                    );
                    ui.text(label).muted();
                    if !pending {
                        let sample = &source[..source.floor_char_boundary(2048)];
                        ui.text(sample).mono().w_fill().selectable();
                    }
                });
            }
        }
    }
}

fn rich_with_math(
    ui: &mut Ui<'_>,
    spans: &[Span],
    size: f32,
    bold: bool,
    muted: bool,
    math: &MathView,
    zoom: f32,
) {
    if spans.iter().all(|span| matches!(span, Span::Text(..))) {
        rich(ui, spans, size, bold, muted, true);
        return;
    }
    let width = ui.available_width().max(20.0);
    if let [Span::Math(formula @ (_, true))] = spans {
        ui.column()
            .w_fill()
            .items_center()
            .py(4)
            .children(|ui| math.show(ui, formula, width, zoom));
        return;
    }
    ui.flow().w_fill().items_center().gap(3).children(|ui| {
        let mut start = 0;
        for (index, span) in spans.iter().enumerate() {
            if let Span::Math(formula) = span {
                if index > start {
                    rich(ui, &spans[start..index], size, bold, muted, false);
                }
                math.show(ui, formula, width, zoom);
                start = index + 1;
            }
        }
        if start < spans.len() {
            rich(ui, &spans[start..], size, bold, muted, false);
        }
    });
}

fn rich(ui: &mut Ui<'_>, spans: &[Span], size: f32, bold: bool, muted: bool, fill: bool) {
    let accent = ui.theme().accent;
    let text = ui
        .rich_text::<()>(|text| {
            for span in spans {
                let format = match span {
                    Span::Text(_, format) => *format,
                    Span::Math(_) => Format::default(),
                };
                let mut run = text.text(span.text());
                if bold || format.bold {
                    run = run.font_weight(if format.bold {
                        cpui::FontWeight::BOLD
                    } else {
                        cpui::FontWeight::SEMIBOLD
                    });
                }
                if format.italic {
                    run = run.italic();
                }
                if format.mono {
                    run = run.mono();
                }
                if format.link {
                    run = run.underline().text_color(accent);
                }
                if muted {
                    run.muted();
                }
            }
        })
        .text_size(size)
        .line_height(size * if bold && size > 17.0 { 1.34 } else { 1.65 });
    if fill {
        text.w_fill().selectable();
    } else {
        text.selectable();
    }
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    line: Line,
    lists: Vec<Option<u64>>,
    quote_depth: usize,
    formats: Vec<Format>,
    code: Option<(String, String)>,
    table: Vec<Row>,
    row: Row,
    in_cell: bool,
}

fn parse(source: &str) -> Result<Parsed, String> {
    let mut build = Builder::default();
    let options = Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_MATH;
    for (count, event) in Parser::new_ext(source, options).enumerate() {
        if count >= 240_000 || matches!(&event, Event::Start(Tag::Table(cols)) if cols.len() > 128)
        {
            return Err(tr("这份 Markdown 的结构过于复杂，请切换到源码视图。").into());
        }
        match event {
            Event::Start(tag) => build.start(tag),
            Event::End(tag) => build.end(tag),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                build.push(&text, false)
            }
            Event::Code(code) => build.push(&code, true),
            Event::InlineMath(code) => build.math(&code, false),
            Event::DisplayMath(code) => build.math(&code, true),
            Event::SoftBreak => build.push(" ", false),
            Event::HardBreak => build.push("\n", false),
            Event::Rule => {
                build.flush();
                build.blocks.push(Block::Rule);
            }
            Event::TaskListMarker(checked) => build.push(if checked { "☑ " } else { "☐ " }, false),
            _ => {}
        }
    }
    build.flush();
    let mut headings = vec![(None, tr("标题目录").into())];
    for (index, block) in build.blocks.iter().enumerate() {
        if let Block::Text(line) = block {
            if line.heading > 0 {
                let name = line.spans.iter().map(Span::text).collect::<String>();
                let name = &name[..name.floor_char_boundary(180)];
                headings.push((
                    Some(index),
                    format!("{}{name}", "　".repeat(line.heading - 1)),
                ));
            }
        }
    }
    Ok(Parsed {
        headings,
        blocks: build.blocks,
    })
}

impl Builder {
    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { level, .. } => {
                self.flush();
                self.line.heading = level as usize;
            }
            Tag::HtmlBlock | Tag::Table(_) => self.flush(),
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote_depth += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_owned()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((language, String::new()));
            }
            Tag::List(from) => {
                self.flush();
                self.lists.push(from);
            }
            Tag::Item => {
                self.flush();
                let label = self
                    .lists
                    .last_mut()
                    .and_then(Option::as_mut)
                    .map(|number| {
                        let label = format!("{number}. ");
                        *number = number.saturating_add(1);
                        label
                    });
                self.push(label.as_deref().unwrap_or("• "), false);
            }
            Tag::TableCell => self.in_cell = true,
            Tag::Strong => self.add_format(|format| format.bold = true),
            Tag::Emphasis => self.add_format(|format| format.italic = true),
            Tag::Link { .. } => self.add_format(|format| format.link = true),
            Tag::Image { .. } => self.push("［图片 ", false),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Heading(_) | TagEnd::Paragraph | TagEnd::HtmlBlock | TagEnd::Item => {
                self.flush()
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                if let Some((language, source)) = self.code.take() {
                    let mut rest = source.trim_end_matches('\n');
                    if language.eq_ignore_ascii_case("mermaid") {
                        self.blocks.push(Block::Diagram(source));
                        return;
                    }
                    while rest.len() > 4000 {
                        let limit = rest.floor_char_boundary(4000);
                        let boundary = rest[..limit].rfind('\n').map_or(limit, |index| index + 1);
                        let (part, remaining) = rest.split_at(boundary);
                        self.blocks.push(Block::Code {
                            language: language.clone(),
                            source: part.trim_end_matches('\n').to_owned(),
                        });
                        rest = remaining;
                    }
                    if !rest.is_empty() {
                        self.blocks.push(Block::Code {
                            language,
                            source: rest.to_owned(),
                        });
                    }
                }
            }
            TagEnd::TableCell => {
                self.in_cell = false;
                self.row.push(std::mem::take(&mut self.line.spans));
            }
            TagEnd::TableHead | TagEnd::TableRow => self.table.push(std::mem::take(&mut self.row)),
            TagEnd::Table => {
                let mut rows = std::mem::take(&mut self.table).into_iter();
                if let Some(header) = rows.next() {
                    let mut part = vec![header.clone()];
                    for row in rows {
                        if part.len() == 25 {
                            self.blocks.push(Block::Table(part));
                            part = vec![header.clone()];
                        }
                        part.push(row);
                    }
                    self.blocks.push(Block::Table(part));
                }
            }
            TagEnd::Strong | TagEnd::Emphasis | TagEnd::Link => {
                self.formats.pop();
            }
            TagEnd::Image => self.push("］", false),
            _ => {}
        }
    }

    fn add_format(&mut self, update: impl FnOnce(&mut Format)) {
        let mut format = self.formats.last().copied().unwrap_or_default();
        update(&mut format);
        self.formats.push(format);
    }

    fn push(&mut self, text: &str, mono: bool) {
        if let Some((_, source)) = &mut self.code {
            source.push_str(text);
            return;
        }
        let mut format = self.formats.last().copied().unwrap_or_default();
        format.mono |= mono;
        let mut text = text;
        while text.len() > 4096 && !self.in_cell {
            let boundary = text.floor_char_boundary(4096);
            let (part, remaining) = text.split_at(boundary);
            self.line.spans.push(Span::Text(part.to_owned(), format));
            self.flush();
            text = remaining;
        }
        if !text.is_empty() {
            self.line.spans.push(Span::Text(text.to_owned(), format));
        }
    }

    fn math(&mut self, source: &str, display: bool) {
        let separate = display && !self.in_cell && self.line.heading == 0;
        if separate {
            self.flush();
        }
        self.line
            .spans
            .push(Span::Math((source.to_owned(), display)));
        if separate {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if !self.line.spans.is_empty() {
            self.line.depth = self.lists.len() + self.quote_depth.saturating_sub(1);
            self.line.quote = self.quote_depth > 0;
            self.blocks
                .push(Block::Text(std::mem::take(&mut self.line)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_preview_extracts_headings_and_body_without_scripts_or_styles() {
        let doc = PreviewFormat::Html
            .parse(
                "<head><title>hidden</title><style>body {color:red}</style></head>
             <body><h1>目录</h1><script>hidden()</script><p>A &amp; B</p></body>",
            )
            .unwrap();
        assert_eq!(doc.headings[1], (Some(0), "目录".into()));
        assert_eq!(doc.blocks.len(), 2);
        let Block::Text(line) = &doc.blocks[1] else {
            panic!()
        };
        assert_eq!(
            line.spans.iter().map(Span::text).collect::<String>(),
            "A & B"
        );
    }

    #[test]
    fn hiding_a_long_preview_drops_blocks_and_preserves_outline_position() {
        let mut view = Markdown::default();
        let source = "# Heading\n\nBody\n\n".repeat(BLOCKS_PER_PAGE);
        view.install(parse(&source).unwrap());
        view.rendered = Some(0);
        view.select_heading(BLOCKS_PER_PAGE);
        assert!(view.release_hidden());
        assert!(view.document.is_none());
        assert!(view.rendered.is_none());
        view.install(parse(&source).unwrap());
        assert_eq!(view.page, 1);
        assert_eq!(view.outline, Some(BLOCKS_PER_PAGE));
    }

    #[test]
    fn preview_coalesces_typing_without_delaying_the_first_render() {
        let mut view = Markdown::default();
        assert_eq!(view.preview_delay(Duration::ZERO), Duration::ZERO);
        view.rendered = Some(0);
        for millis in [0, 55, 110, 165, 220] {
            view.invalidate();
            assert_eq!(
                view.preview_delay(Duration::from_millis(millis)),
                EDIT_DELAY
            );
        }
        view.invalidate();
        assert_eq!(
            view.preview_delay(Duration::from_millis(275)),
            Duration::from_millis(25)
        );
        assert_eq!(view.preview_delay(MAX_EDIT_DELAY), Duration::ZERO);
    }

    #[test]
    fn prose_changes_reuse_only_unchanged_preview_assets() {
        let mut view = Markdown::default();
        let source = "正文 $x$\n\n```mermaid\ngraph LR\nA-->B\n```\n";
        let edit = |view: &mut Markdown, text: &str| {
            view.invalidate();
            view.install(parse(text).unwrap());
            view.rendered = Some(view.revision);
            view.select_asset_page();
            (view.diagram_revision, view.math_revision)
        };
        assert_eq!(edit(&mut view, source), (1, 1));
        assert_eq!(edit(&mut view, &format!("新段落\n\n{source}")), (1, 1));
        assert_eq!(edit(&mut view, &source.replace('x', "y")), (1, 3));
        assert_eq!(edit(&mut view, &source.replace("A-->", "C-->")), (4, 4));
        let paged = format!("{}{source}", "正文\n\n".repeat(BLOCKS_PER_PAGE));
        edit(&mut view, &paged);
        edit(&mut view, &paged.replace('x', "z"));
        view.page = 1;
        view.select_asset_page();
        assert_eq!((view.diagram_revision, view.math_revision), (6, 6));
    }

    #[test]
    fn keeps_mermaid_fences_as_diagram_blocks() {
        let parsed =
            parse("```mermaid\nflowchart LR\nA --> B\n```\n\n```text\nA --> B\n```").unwrap();
        assert!(
            matches!(&parsed.blocks[..], [Block::Diagram(source), Block::Code { language, .. }]
            if source.contains("A --> B") && language == "text")
        );
    }

    #[test]
    fn outline_navigation_keeps_the_sidebar_open_across_pages() {
        let source = (0..=BLOCKS_PER_PAGE)
            .map(|index| format!("## 标题 {index}\n\n正文\n\n"))
            .collect::<String>();
        let document = parse(&source).unwrap();
        let target = document
            .headings
            .last()
            .and_then(|(index, _)| *index)
            .unwrap();
        let mut view = Markdown {
            outline_visible: true,
            ..Markdown::default()
        };
        view.install(document);

        view.select_heading(target);

        assert!(view.outline_visible);
        assert_eq!(view.outline, Some(target));
        assert_eq!(view.page, target / BLOCKS_PER_PAGE);
        assert_eq!(view.scroll_to, Some(target));
        assert!(view.page > 0);
    }

    #[test]
    fn parses_latex_outline_and_both_formula_styles() {
        let markdown = quireloft_office::latex_preview_markdown(
            r"\section{推导}
正文 $x^2$ 后继续。

\[
\frac{a}{b}
\]

\begin{equation}
a^2+b^2=c^2
\end{equation}",
        );
        let parsed = parse(&markdown).unwrap();
        assert!(parsed
            .headings
            .iter()
            .any(|(_, name)| name.contains("推导")));
        let formulas: Vec<_> = parsed
            .blocks
            .iter()
            .flat_map(spans)
            .filter_map(Span::formula)
            .collect();
        assert_eq!(formulas.len(), 3, "{markdown}");
        assert_eq!(formulas[0], &("x^2".into(), false));
        assert!(formulas[1].1 && formulas[1].0.contains(r"\frac{a}{b}"));
        assert!(formulas[2].1 && formulas[2].0.contains(r"\begin{equation}"));
    }

    #[test]
    fn preserves_markdown_structure_without_interpreting_html_or_loading_images() {
        let document = parse(
            "# 标题\n\n**粗体** 和 *斜体*，`code`\n\n\
            > 引文\n\n3. 第一项\n4. 第二项\n\n\
            - [x] 已完成\n\n\
            | 名称 | 数量 |\n| --- | ---: |\n| 雪花 | 3 |\n\n\
            ```rust\nfn main() {}\n```\n\n\
            ![插图](https://example.invalid/photo.png)\n\n<script>alert(1)</script>\n",
        )
        .unwrap();
        assert_eq!(document.headings[1], (Some(0), "标题".into()));
        let lines: Vec<_> = document
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Text(line) => Some(line),
                _ => None,
            })
            .collect();
        assert!(lines[1]
            .spans
            .iter()
            .any(|span| matches!(span, Span::Text(text, format) if text == "粗体" && format.bold)));
        assert!(lines[1].spans.iter().any(
            |span| matches!(span, Span::Text(text, format) if text == "斜体" && format.italic)
        ));
        assert!(lines[2].quote);
        assert_eq!(lines[3].spans[0].text(), "3. ");
        assert_eq!(lines[4].spans[0].text(), "4. ");
        assert!(document.blocks.iter().any(|block| matches!(block, Block::Code { language, source } if language == "rust" && source == "fn main() {}")));
        assert!(document.blocks.iter().any(|block| matches!(block, Block::Table(rows) if rows.len() == 2 && rows[1][0][0].text() == "雪花")));
        let plain = lines
            .iter()
            .flat_map(|line| line.spans.iter().map(Span::text))
            .collect::<String>();
        assert!(plain.contains("［图片 插图］"));
        assert!(plain.contains("<script>alert(1)</script>"));
        assert!(!plain.contains("example.invalid"));
    }
}
