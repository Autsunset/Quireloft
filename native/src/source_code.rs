use crate::code_editor::{CodeEditor, Span};
use crate::editor_find::EditorView;
use cpui::{Color, Ui};
use std::ops::Range;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::OnceLock;
use std::time::Duration;
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::{SyntaxReference, SyntaxSet};

const MAX_HIGHLIGHT_LINE_BYTES: usize = 8192;
const EDIT_DELAY: Duration = Duration::from_millis(65);

fn syntaxes() -> &'static SyntaxSet {
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    SYNTAXES.get_or_init(SyntaxSet::load_defaults_newlines)
}

pub struct SourceCode {
    syntax: &'static SyntaxReference,
    editor: CodeEditor,
    input: Option<(u64, usize)>,
    pending: Option<Receiver<(CacheKey, Highlighted)>>,
    cache: Option<(CacheKey, Highlighted)>,
    highlight_after: Duration,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CacheKey {
    revision: u64,
    dark: bool,
}

struct Highlighted {
    source: String,
    lines: Vec<Line>,
    spans: Vec<Span>,
}

struct Line {
    bytes: Range<usize>,
    spans: Range<usize>,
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
                    "jsonc" | "json5" | "geojson" | "code-workspace" | "webmanifest" => "json",
                    "xhtml" | "shtml" => "html",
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
            editor: CodeEditor::default(),
            input: None,
            pending: None,
            cache: None,
            highlight_after: Duration::ZERO,
        })
    }

    pub fn invalidate(&mut self) {
        self.input = None;
        self.cache = None;
        self.highlight_after = Duration::ZERO;
    }

    pub fn release_hidden(&mut self) -> bool {
        // Keep the previous colors for ordinary code tabs so switching back
        // does not run the parser again. Large pages can be highlighted again.
        if self.cache.as_ref().is_some_and(|(_, cached)| {
            cached.source.len()
                + cached.spans.len() * std::mem::size_of::<Span>()
                + cached.lines.len() * std::mem::size_of::<Line>()
                >= 1024 * 1024
        }) {
            self.cache = None;
            true
        } else {
            false
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        text: &mut String,
        generation: u64,
        page: usize,
        first_line: u64,
        zoom: f32,
        search: &mut EditorView,
        focus: &mut bool,
    ) -> bool {
        if self.input != Some((generation, page)) {
            self.invalidate();
            self.editor.reset(text);
            self.input = Some((generation, page));
        }
        let key = CacheKey {
            revision: self.editor.revision(),
            dark: ui.theme().is_dark(),
        };
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    if result.0.dark == key.dark && result.0.revision == key.revision {
                        self.cache = Some(result);
                    }
                }
                Err(TryRecvError::Disconnected) => self.pending = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let cached = self
            .cache
            .as_ref()
            .filter(|(cached, _)| cached.dark == key.dark);
        let replacing = search.edit.is_some();
        let changed = self
            .editor
            .show(ui, text, first_line, zoom, search, focus, |row, line| {
                let Some((version, cached)) = cached else {
                    return &[];
                };
                let Some(saved) = cached.lines.get(row) else {
                    return &[];
                };
                if (!replacing && *version == key) || &cached.source[saved.bytes.clone()] == line {
                    &cached.spans[saved.spans.clone()]
                } else {
                    &[]
                }
            });
        if changed {
            self.highlight_after = ui.elapsed() + EDIT_DELAY;
        }
        if self.pending.is_none() && (changed || cached.is_none_or(|(cached, _)| *cached != key)) {
            let wait = self.highlight_after.saturating_sub(ui.elapsed());
            if wait.is_zero() {
                let (send, receive) = mpsc::channel();
                self.pending = Some(receive);
                let text = text.clone();
                let syntax = self.syntax;
                let wake = ui.waker();
                std::thread::spawn(move || {
                    let result = highlight(text, syntax, key.dark);
                    if send.send((key, result)).is_ok() {
                        wake.wake();
                    }
                });
            } else {
                ui.request_repaint_after(wait);
            }
        }
        changed
    }
}

fn highlight(source: String, syntax: &SyntaxReference, dark: bool) -> Highlighted {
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
    let mut start = 0;
    for line in source.split_inclusive('\n') {
        let visible = line.strip_suffix('\n').unwrap_or(line);
        let first = spans.len();
        if line.len() <= MAX_HIGHLIGHT_LINE_BYTES {
            match engine.highlight_line(line, syntaxes()) {
                Ok(runs) => {
                    let mut at = 0;
                    for (style, text) in runs {
                        let next = (at + text.len()).min(visible.len());
                        if at < next {
                            let c = style.foreground;
                            let ink = Color::hex(u32::from_be_bytes([0, c.r, c.g, c.b]));
                            spans.push(Span {
                                bytes: at..next,
                                ink,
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
            bytes: start..start + visible.len(),
            spans: first..spans.len(),
        });
        start += line.len();
    }
    if source.is_empty() || source.ends_with('\n') {
        lines.push(Line {
            bytes: start..start,
            spans: 0..0,
        });
    }
    Highlighted {
        source,
        lines,
        spans,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_multiline_syntax_and_utf8_byte_ranges() {
        let source = "/* 一\n二 */\nfn main() { println!(\"页间\"); }\n";
        let code = SourceCode::for_path(Path::new("demo.rs")).unwrap();
        let rendered = highlight(source.to_owned(), code.syntax, false);
        assert_eq!(rendered.lines.len(), 4);
        let line = &rendered.lines[2];
        let runs = &rendered.spans[line.spans.clone()];
        let source_line = &source[line.bytes.clone()];
        assert_eq!(
            runs.iter()
                .map(|span| &source_line[span.bytes.clone()])
                .collect::<String>(),
            source_line
        );
        assert!(runs.iter().any(|span| span.ink != runs[0].ink));
        assert_eq!(
            rendered.spans[0].ink,
            rendered.spans[rendered.lines[1].spans.start].ink
        );
    }
}
