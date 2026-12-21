use crate::code_editor::{CodeEditor, EditorMode, Span};
use crate::editor_find::EditorView;
use cpui::Ui;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use syntect::highlighting::{HighlightState, Highlighter, RangedHighlightIterator, ThemeSet};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};

const MAX_HIGHLIGHT_LINE_BYTES: usize = 8192;
const _: () = assert!(MAX_HIGHLIGHT_LINE_BYTES <= u16::MAX as usize);
const BLOCK_BYTES: usize = 2048;
const MAX_CHECKPOINT_DEPTH: usize = 64;
const HIDDEN_CACHE_BYTES: usize = 256 * 1024;
const EDIT_DELAY: Duration = Duration::from_millis(65);

fn syntaxes() -> &'static SyntaxSet {
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    SYNTAXES.get_or_init(SyntaxSet::load_defaults_newlines)
}

pub struct SourceCode {
    syntax: &'static SyntaxReference,
    editor: CodeEditor,
    input: Option<(u64, usize)>,
    pending: Option<HighlightTask>,
    cache: Option<(CacheKey, Arc<Highlighted>)>,
    highlight_after: Duration,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CacheKey {
    revision: u64,
    dark: bool,
}

struct HighlightTask {
    key: CacheKey,
    result: Receiver<Highlighted>,
    cancel: Arc<AtomicBool>,
}

impl Drop for HighlightTask {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, PartialEq, Eq)]
struct State {
    styles: HighlightState,
    parser: ParseState,
}

impl State {
    fn new(syntax: &SyntaxReference, highlighter: &Highlighter<'_>) -> Self {
        Self {
            styles: HighlightState::new(highlighter, ScopeStack::new()),
            parser: ParseState::new(syntax),
        }
    }
}

#[derive(Default)]
struct Highlighted {
    blocks: Vec<Block>,
    rows: usize,
    bytes: usize,
}

struct Block {
    row: usize,
    data: Arc<BlockData>,
}

struct BlockData {
    source: Box<str>,
    lines: Box<[Line]>,
    spans: Box<[Span]>,
    after: State,
}

struct Line {
    end: usize,
    span_end: usize,
}

impl Highlighted {
    fn push(&mut self, data: Arc<BlockData>) {
        let row = self.rows;
        self.rows += data.lines.len();
        self.bytes += data.source.len()
            + std::mem::size_of_val(&*data.lines)
            + std::mem::size_of_val(&*data.spans)
            + std::mem::size_of::<BlockData>();
        self.blocks.push(Block { row, data });
    }

    fn colors(&self, row: usize, check: Option<&str>) -> &[Span] {
        let index = self.blocks.partition_point(|block| block.row <= row);
        let Some(block) = self.blocks[..index].last() else {
            return &[];
        };
        let data = &block.data;
        let local = row - block.row;
        let Some(line) = data.lines.get(local) else {
            return &[];
        };
        let previous = data.lines[..local].last();
        if let Some(current) = check {
            let start = previous.map_or(0, |line| line.end);
            let saved = &data.source[start..line.end];
            if saved.strip_suffix('\n').unwrap_or(saved) != current {
                return &[];
            }
        }
        &data.spans[previous.map_or(0, |line| line.span_end)..line.span_end]
    }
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
        self.pending = None;
        self.cache = None;
        self.highlight_after = Duration::ZERO;
    }

    pub fn release_hidden(&mut self) -> bool {
        let cancelled = self.pending.take().is_some();
        let released = self.editor.release_large_index(HIDDEN_CACHE_BYTES);
        if self
            .cache
            .as_ref()
            .is_some_and(|(_, cached)| cached.bytes >= HIDDEN_CACHE_BYTES)
        {
            self.cache = None;
            true
        } else {
            cancelled || released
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
        self.show_with_mode(
            ui,
            text,
            generation,
            page,
            first_line,
            zoom,
            search,
            focus,
            EditorMode::Editable,
        )
    }

    pub fn show_with_mode(
        &mut self,
        ui: &mut Ui<'_>,
        text: &mut String,
        generation: u64,
        page: usize,
        first_line: u64,
        zoom: f32,
        search: &mut EditorView,
        focus: &mut bool,
        mode: EditorMode,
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
            if pending.key != key {
                self.pending = None;
            } else {
                match pending.result.try_recv() {
                    Ok(result) => {
                        self.cache = Some((key, Arc::new(result)));
                        self.pending = None;
                    }
                    Err(TryRecvError::Disconnected) => self.pending = None,
                    Err(TryRecvError::Empty) => {}
                }
            }
        }
        let cached = self
            .cache
            .as_ref()
            .filter(|(cached, _)| cached.dark == key.dark);
        let replacing = search.edit.is_some();
        let changed = self.editor.show_with_mode(
            ui,
            text,
            first_line,
            zoom,
            search,
            focus,
            mode,
            |row, line| {
                let Some((version, cached)) = cached else {
                    return &[];
                };
                cached.colors(row, (replacing || *version != key).then_some(line))
            },
        );
        if changed {
            self.pending = None;
            self.highlight_after = ui.elapsed() + EDIT_DELAY;
        }
        if self.pending.is_none() && (changed || cached.is_none_or(|(cached, _)| *cached != key)) {
            let wait = self.highlight_after.saturating_sub(ui.elapsed());
            if wait.is_zero() {
                let (send, receive) = mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                self.pending = Some(HighlightTask {
                    key,
                    result: receive,
                    cancel: cancel.clone(),
                });
                let previous = cached.map(|(_, data)| data.clone());
                let text = text.clone();
                let syntax = self.syntax;
                let wake = ui.waker();
                std::thread::spawn(move || {
                    if let Some(result) =
                        highlight(&text, syntax, key.dark, previous.as_deref(), &cancel)
                    {
                        if send.send(result).is_ok() {
                            wake.wake();
                        }
                    }
                });
            } else {
                ui.request_repaint_after(wait);
            }
        }
        changed
    }
}

fn highlight(
    mut source: &str,
    syntax: &SyntaxReference,
    dark: bool,
    previous: Option<&Highlighted>,
    cancel: &AtomicBool,
) -> Option<Highlighted> {
    let old = previous.map_or(&[][..], |cache| cache.blocks.as_slice());
    let mut output = Highlighted::default();
    for (index, block) in old.iter().enumerate() {
        let saved = &*block.data.source;
        if !saved.ends_with('\n') || (index + 1 == old.len() && saved.len() < BLOCK_BYTES) {
            break;
        }
        let Some(rest) = source.strip_prefix(saved) else {
            break;
        };
        output.push(block.data.clone());
        source = rest;
    }
    let mut suffix = old.len();
    let mut changed = source;
    while suffix > output.blocks.len() {
        let Some(before) = changed.strip_suffix(&*old[suffix - 1].data.source) else {
            break;
        };
        if !before.is_empty() && (!before.ends_with('\n') || before.len() < BLOCK_BYTES) {
            break;
        }
        suffix -= 1;
        changed = before;
    }

    static THEMES: OnceLock<ThemeSet> = OnceLock::new();
    let themes = THEMES.get_or_init(ThemeSet::load_defaults);
    let theme = if dark {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    };
    let highlighter = Highlighter::new(&themes.themes[theme]);
    let mut state = output.blocks.last().map_or_else(
        || State::new(syntax, &highlighter),
        |block| block.data.after.clone(),
    );
    let mut remaining = changed.len();
    while !source.is_empty() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        if remaining == 0 {
            let unchanged = match old[..suffix].last() {
                Some(block) => block.data.after == state,
                None => state == State::new(syntax, &highlighter),
            };
            if unchanged {
                for block in &old[suffix..] {
                    output.push(block.data.clone());
                }
                break;
            }
            remaining = old[suffix].data.source.len();
            suffix += 1;
        }
        let data = render_block(
            &source[..remaining],
            syntax,
            &highlighter,
            &mut state,
            cancel,
        )?;
        remaining -= data.source.len();
        source = &source[data.source.len()..];
        output.push(Arc::new(data));
    }
    Some(output)
}

fn render_block(
    source: &str,
    syntax: &SyntaxReference,
    highlighter: &Highlighter<'_>,
    state: &mut State,
    cancel: &AtomicBool,
) -> Option<BlockData> {
    let mut lines = Vec::new();
    let mut spans = Vec::new();
    let mut end = 0;
    for line in source.split_inclusive('\n') {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let changes = if line.len() <= MAX_HIGHLIGHT_LINE_BYTES {
            state.parser.parse_line(line, syntaxes()).ok()
        } else {
            None
        };
        if let Some(changes) = changes {
            let visible = line.strip_suffix('\n').unwrap_or(line).len();
            for (style, _, range) in
                RangedHighlightIterator::new(&mut state.styles, &changes, line, highlighter)
            {
                let limit = range.end.min(visible);
                if range.start < limit {
                    let color = style.foreground;
                    spans.push(Span {
                        bytes: range.start as u16..limit as u16,
                        rgb: u32::from_be_bytes([0, color.r, color.g, color.b]),
                    });
                }
            }
        } else {
            *state = State::new(syntax, highlighter);
        }
        end += line.len();
        lines.push(Line {
            end,
            span_end: spans.len(),
        });
        if end >= BLOCK_BYTES && state.styles.path.len() <= MAX_CHECKPOINT_DEPTH {
            break;
        }
    }
    Some(BlockData {
        source: source[..end].into(),
        lines: lines.into_boxed_slice(),
        spans: spans.into_boxed_slice(),
        after: state.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(source: &str, previous: Option<&Highlighted>) -> Highlighted {
        let syntax = SourceCode::for_path(Path::new("demo.rs")).unwrap().syntax;
        highlight(source, syntax, false, previous, &AtomicBool::new(false)).unwrap()
    }

    fn check_incremental(source: &str, previous: &Highlighted) -> Highlighted {
        let updated = render(source, Some(previous));
        let fresh = render(source, None);
        assert_eq!(updated.rows, fresh.rows);
        for (row, line) in source.split('\n').enumerate() {
            let expected = fresh.colors(row, None);
            assert_eq!(updated.colors(row, None), expected, "row {row}");
            assert_eq!(updated.colors(row, Some(line)), expected, "row {row}");
        }
        updated
    }

    #[test]
    fn keeps_multiline_syntax_and_utf8_byte_ranges() {
        let source = "/* 一\n二 */\nfn main() { println!(\"页间\"); }\n";
        let rendered = render(source, None);
        let source_line = source.lines().nth(2).unwrap();
        let runs = rendered.colors(2, Some(source_line));
        assert_eq!(
            runs.iter()
                .map(|span| &source_line[usize::from(span.bytes.start)..usize::from(span.bytes.end)])
                .collect::<String>(),
            source_line
        );
        assert!(runs.iter().any(|span| span.rgb != runs[0].rgb));
        assert_eq!(
            rendered.colors(0, None)[0].rgb,
            rendered.colors(1, None)[0].rgb
        );
        assert!(rendered.colors(2, Some("已编辑")).is_empty());
        assert!(rendered.colors(3, None).is_empty());
    }

    #[test]
    fn reuses_unchanged_blocks_after_an_insert_but_not_inside_an_open_comment() {
        let separator = format!("// {}\n", "x".repeat(BLOCK_BYTES));
        let source = format!("{separator}let first = 1;\n{separator}let next = 2;\n{separator}fn last() {{}}\n{separator}");
        let original = render(&source, None);
        let inserted = source.replace("let first", "\nlet renamed");
        let updated = check_incremental(&inserted, &original);
        let shared =
            |index: usize| Arc::ptr_eq(&original.blocks[index].data, &updated.blocks[index].data);
        assert!(shared(0));
        assert!(!shared(1));
        assert!(shared(2));
        assert!(shared(3));

        let commented = inserted.replace("let renamed", "/* let renamed");
        let open = check_incremental(&commented, &updated);
        assert!(!Arc::ptr_eq(&open.blocks[2].data, &updated.blocks[2].data));
        let closed = commented.replace("let next", "*/ let next");
        let restored = check_incremental(&closed, &open);
        check_incremental(&source, &restored);
    }

    #[test]
    fn prepending_a_block_can_change_the_initial_syntax_state() {
        let source = "fn main() {}\n";
        let original = render(source, None);
        let inserted = format!("/* {}\n{source}", "x".repeat(BLOCK_BYTES));
        let updated = check_incremental(&inserted, &original);
        assert_ne!(updated.colors(1, None), original.colors(0, None));
        check_incremental(source, &updated);
    }

    #[test]
    fn appending_to_an_unterminated_line_rechecks_its_tokens_and_length_limit() {
        let source = format!("// {}", "a".repeat(BLOCK_BYTES));
        let original = render(&source, None);
        let extended = check_incremental(&format!("{source}页间"), &original);
        let long = format!(
            "{source}{}\nfn next() {{}}\n",
            "b".repeat(MAX_HIGHLIGHT_LINE_BYTES)
        );
        let skipped = check_incremental(&long, &extended);
        assert!(skipped.colors(0, None).is_empty());
        assert!(!skipped.colors(1, None).is_empty());
        assert!(check_incremental("", &skipped).blocks.is_empty());
    }

    #[test]
    fn hiding_cancels_background_results_and_releases_large_caches() {
        let mut code = SourceCode::for_path(Path::new("demo.rs")).unwrap();
        let key = CacheKey {
            revision: 1,
            dark: false,
        };
        let (send, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        code.pending = Some(HighlightTask {
            key,
            result,
            cancel: cancel.clone(),
        });
        code.cache = Some((key, Arc::new(render(&"x".repeat(HIDDEN_CACHE_BYTES), None))));
        assert!(code.release_hidden());
        assert!(cancel.load(Ordering::Relaxed));
        assert!(send.send(Highlighted::default()).is_err());
        assert!(code.cache.is_none());
        assert!(highlight("fn main() {}", code.syntax, false, None, &cancel).is_none());
        code.cache = Some((key, Arc::new(render("fn main() {}", None))));
        assert!(!code.release_hidden());
        assert!(code.cache.is_some());
    }
}
