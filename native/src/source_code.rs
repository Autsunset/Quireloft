use crate::document_controls::mode_button;
use crate::locale::tr;
use cpui::{Color, Font, IconName, Ui};
use std::ops::Range;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::{SyntaxReference, SyntaxSet};

const MAX_HIGHLIGHT_LINE_BYTES: usize = 8192;

fn syntaxes() -> &'static SyntaxSet {
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    SYNTAXES.get_or_init(SyntaxSet::load_defaults_newlines)
}

pub struct SourceCode {
    syntax: &'static SyntaxReference,
    pub reading: bool,
    pending: Option<Receiver<(CacheKey, Highlighted)>>,
    cache: Option<(CacheKey, Highlighted)>,
    reveal: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CacheKey {
    generation: u64,
    page: usize,
    dark: bool,
}

struct Highlighted {
    lines: Vec<Line>,
    spans: Vec<Span>,
    columns: usize,
}

struct Line {
    bytes: Range<usize>,
    spans: Range<usize>,
}

struct Span {
    bytes: Range<usize>,
    ink: Color,
}

impl SourceCode {
    pub fn for_path(path: &Path) -> Option<Self> {
        let filename = path.file_name()?.to_str()?;
        let suffix = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
        let suffix = suffix.to_ascii_lowercase();
        if matches!(suffix.as_str(), "txt" | "log" | "csv" | "tsv" | "tab") {
            return None;
        }
        let set = syntaxes();
        let syntax = set
            .find_syntax_by_extension(filename)
            .or_else(|| set.find_syntax_by_extension(&suffix))
            .or_else(|| {
                let fallback = match suffix.as_str() {
                    "ts" | "tsx" | "jsx" | "mjs" | "cjs" | "mts" | "cts" => "js",
                    "jsonc" | "json5" => "json",
                    "yml" => "yaml",
                    "cxx" | "hpp" => "cpp",
                    "zsh" | "bash" => "sh",
                    _ => return None,
                };
                set.find_syntax_by_extension(fallback)
            })?;
        if syntax.name == "Plain Text" {
            return None;
        }
        Some(Self {
            syntax,
            reading: true,
            pending: None,
            cache: None,
            reveal: None,
        })
    }

    pub fn controls(&mut self, ui: &mut Ui<'_>) -> bool {
        let before = self.reading;
        if mode_button(ui, tr("编辑源码"), IconName::Code, !self.reading) {
            self.reading = false;
        }
        if mode_button(ui, tr("带语法高亮的阅读模式"), IconName::Eye, self.reading) {
            self.reading = true;
        }
        before != self.reading
    }

    pub fn invalidate(&mut self) -> bool {
        let released = self.pending.is_some() || self.cache.is_some();
        self.pending = None;
        self.cache = None;
        self.reveal = None;
        released
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        text: &str,
        generation: u64,
        page: usize,
        first_line: u64,
        zoom: f32,
        reveal: Option<usize>,
    ) {
        let theme = ui.theme();
        let key = CacheKey {
            generation,
            page,
            dark: theme.is_dark(),
        };
        if reveal.is_some() {
            self.reveal = reveal;
        }
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    if result.0 == key {
                        self.cache = Some(result);
                    }
                }
                Err(TryRecvError::Disconnected) => self.pending = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let Some((_, highlighted)) = self.cache.as_ref().filter(|(cached, _)| *cached == key)
        else {
            if self.pending.is_none() {
                let (send, receive) = mpsc::channel();
                self.pending = Some(receive);
                let text = text.to_owned();
                let syntax = self.syntax;
                let wake = ui.waker();
                std::thread::spawn(move || {
                    let result = highlight(&text, syntax, key.dark);
                    if send.send((key, result)).is_ok() {
                        wake.wake();
                    }
                });
            }
            ui.column().fill().center().children(|ui| {
                ui.text(tr("正在进行语法高亮…")).text_sm().muted();
            });
            return;
        };
        let size = theme.font_size * zoom;
        let font = Font::mono(size);
        let char_width = ui.font_system().measure(font, "M");
        let gutter = (first_line + highlighted.lines.len() as u64)
            .to_string()
            .len() as f32
            * char_width
            + 20.0;
        let width =
            (gutter + highlighted.columns as f32 * char_width + 24.0).max(ui.available_width());
        let metrics = ui.font_system().metrics(font);
        let row_height = (metrics.ascent + metrics.descent + 3.0 * zoom).ceil();
        ui.scroll().flex_row().fill().children(|ui| {
            ui.column().w(width).h_fill().children(|ui| {
                let list = ui
                    .list(highlighted.lines.len())
                    .row_height(row_height)
                    .fill()
                    .show(|ui, row| {
                        let line = &highlighted.lines[row];
                        ui.row().w_fill().h(row_height).children(|ui| {
                            ui.text(first_line + row as u64)
                                .w(gutter)
                                .mono()
                                .text_size(size * 0.88)
                                .text_align(cpui::Align::Center)
                                .muted();
                            let fragments = &highlighted.spans[line.spans.clone()];
                            if fragments.is_empty() {
                                ui.text(&text[line.bytes.clone()])
                                    .mono()
                                    .text_size(size)
                                    .selectable();
                            } else {
                                ui.rich_text::<()>(|text_ui| {
                                    for span in fragments {
                                        text_ui
                                            .text(&text[span.bytes.clone()])
                                            .mono()
                                            .text_color(span.ink);
                                    }
                                })
                                .text_size(size)
                                .selectable();
                            }
                        });
                    });
                if let Some(offset) = self.reveal.take() {
                    let row = highlighted
                        .lines
                        .partition_point(|line| line.bytes.start <= offset);
                    ui.scroll_to_row(&list, row.saturating_sub(1));
                }
            });
        });
    }
}

fn highlight(source: &str, syntax: &SyntaxReference, dark: bool) -> Highlighted {
    static THEMES: OnceLock<ThemeSet> = OnceLock::new();
    let themes = THEMES.get_or_init(ThemeSet::load_defaults);
    let theme = if dark {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    };
    let theme = &themes.themes[theme];
    let mut engine = HighlightLines::new(syntax, theme);
    let mut lines = Vec::new();
    let mut spans = Vec::new();
    let mut columns = 0;
    let mut start = 0;
    for line in source.split_inclusive('\n') {
        let visible = line.strip_suffix('\n').unwrap_or(line);
        let end = start + visible.len();
        let first = spans.len();
        if line.len() <= MAX_HIGHLIGHT_LINE_BYTES {
            match engine.highlight_line(line, syntaxes()) {
                Ok(runs) => {
                    let mut at = start;
                    for (style, text) in runs {
                        let next = (at + text.len()).min(end);
                        if at < next {
                            let ink = style.foreground;
                            spans.push(Span {
                                bytes: at..next,
                                ink: Color::hex(u32::from_be_bytes([0, ink.r, ink.g, ink.b])),
                            });
                        }
                        at = next;
                    }
                }
                Err(_) => engine = HighlightLines::new(syntax, theme),
            }
        } else {
            engine = HighlightLines::new(syntax, theme);
        }
        lines.push(Line {
            bytes: start..end,
            spans: first..spans.len(),
        });
        columns = columns.max(
            visible
                .chars()
                .map(|c| if c == '\t' || !c.is_ascii() { 2 } else { 1 })
                .sum(),
        );
        start += line.len();
    }
    if source.is_empty() || source.ends_with('\n') {
        lines.push(Line {
            bytes: start..start,
            spans: 0..0,
        });
    }
    Highlighted {
        lines,
        spans,
        columns,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_multiline_syntax_and_utf8_byte_ranges() {
        let source = "/* 一\n二 */\nfn main() { println!(\"页间\"); }\n";
        let code = SourceCode::for_path(Path::new("demo.rs")).unwrap();
        let rendered = highlight(source, code.syntax, false);
        assert_eq!(rendered.lines.len(), 4);
        let line = &rendered.lines[2];
        let runs = &rendered.spans[line.spans.clone()];
        assert_eq!(
            runs.iter()
                .map(|span| &source[span.bytes.clone()])
                .collect::<String>(),
            &source[line.bytes.clone()],
        );
        assert!(runs.iter().any(|span| span.ink != runs[0].ink));
        assert_eq!(
            rendered.spans[0].ink,
            rendered.spans[rendered.lines[1].spans.start].ink
        );
    }
}
