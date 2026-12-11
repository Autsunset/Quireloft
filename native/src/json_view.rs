use crate::locale::{localized, tr};
use cpui::Ui;
use serde::{de::IgnoredAny, Deserialize};
use std::ops::Range;
use std::sync::mpsc::{self, Receiver, TryRecvError};

type ParseResult = Result<Tree, Problem>;

#[derive(Default)]
pub struct JsonView {
    pub visible: bool,
    split: f32,
    revision: u64,
    parsed: Option<(u64, ParseResult)>,
    task: Option<(u64, Receiver<ParseResult>)>,
    selected: Option<usize>,
}

struct Tree {
    nodes: Vec<Node>,
    visible: Vec<usize>,
}

struct Node {
    label: Label,
    value: Range<usize>,
    kind: Kind,
    depth: usize,
    next: usize,
    children: usize,
    expanded: bool,
}

enum Label {
    Root,
    Key(Range<usize>),
    Item(usize),
}

#[derive(Clone, Copy)]
enum Kind {
    Object,
    Array,
    String,
    Scalar,
}

impl Kind {
    fn collection(self) -> bool {
        matches!(self, Self::Object | Self::Array)
    }
}

struct Problem {
    message: String,
    line: usize,
    column: usize,
}

pub fn supported(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|ext| {
        ["json", "geojson", "webmanifest", "code-workspace"]
            .iter()
            .any(|name| ext.eq_ignore_ascii_case(name))
    })
}

impl JsonView {
    pub fn invalidate(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.parsed = None;
        self.selected = None;
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        source: &mut String,
        edit: impl FnOnce(&mut Ui<'_>, &mut String, Option<Range<usize>>) -> bool,
    ) -> bool {
        if source.len() as u64 > crate::text_document::MAX_EDIT_BYTES {
            ui.text(tr("结构视图支持最多 2 MiB 的 JSON。")).muted();
            return edit(ui, source, None);
        }
        if let Some((revision, task)) = &self.task {
            let revision = *revision;
            match task.try_recv() {
                Ok(result) => {
                    self.parsed = Some((revision, result));
                    self.task = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.parsed = Some((
                        revision,
                        Err(Problem {
                            message: tr("结构解析中断。").into(),
                            line: 0,
                            column: 0,
                        }),
                    ));
                    self.task = None;
                }
            }
        }
        if self
            .parsed
            .as_ref()
            .is_some_and(|(revision, _)| *revision != self.revision)
        {
            self.parsed = None;
        }
        if self.parsed.is_none() && self.task.is_none() {
            let text = source.to_owned();
            let (send, receive) = mpsc::channel();
            let wake = ui.waker();
            self.task = Some((self.revision, receive));
            std::thread::spawn(move || {
                if send.send(parse(&text)).is_ok() {
                    wake.wake();
                }
            });
        }
        let Some((_, parsed)) = self.parsed.as_mut() else {
            ui.text(tr("正在解析 JSON…")).muted();
            return edit(ui, source, None);
        };
        let tree = match parsed {
            Ok(tree) => tree,
            Err(error) => {
                ui.column().p(16).gap(8).children(|ui| {
                    ui.text(&error.message).w_fill();
                    if error.line > 0 {
                        ui.text(localized!(
                            "第 {} 行，第 {} 字节列",
                            "Line {}, byte column {}",
                            "第 {} 行，第 {} 字節列",
                            error.line,
                            error.column
                        ))
                        .muted();
                        let line = source.split('\n').nth(error.line - 1).unwrap_or("");
                        let column = error.column.saturating_sub(1).min(line.len());
                        let start = line.floor_char_boundary(column.saturating_sub(48));
                        let end = line.floor_char_boundary((column + 96).min(line.len()));
                        ui.text(&line[start..end]).mono().truncate();
                    }
                });
                return edit(ui, source, None);
            }
        };
        if self.split <= 0.0 {
            self.split = ui.available_width() * 0.46;
        }
        let mut selected = self.selected;
        let mut reveal = false;
        let mut toggle = None;
        let split = ui.resizable(&mut self.split).min(140).first(|ui| {
            ui.column().fill().p(12).gap(6).children(|ui| {
                ui.text(tr("结构")).muted();
                ui.list(tree.visible.len())
                    .row_height(30)
                    .fill()
                    .show(|ui, row| {
                        let id = tree.visible[row];
                        let node = &tree.nodes[id];
                        ui.row()
                            .w_fill()
                            .pl((node.depth.min(12) * 12) as f32)
                            .gap(4)
                            .children(|ui| {
                                if node.children > 0
                                    && ui
                                        .button(if node.expanded { "▾" } else { "▸" })
                                        .small()
                                        .ghost()
                                        .w(25)
                                        .aria_label(if node.expanded {
                                            tr("折叠节点")
                                        } else {
                                            tr("展开节点")
                                        })
                                        .clicked()
                                {
                                    toggle = Some(id);
                                }
                                let label = match &node.label {
                                    Label::Root => "$".to_owned(),
                                    Label::Key(range) => excerpt(&source[range.clone()]).to_owned(),
                                    Label::Item(index) => format!("[{index}]"),
                                };
                                let value = match node.kind {
                                    Kind::Object => format!("{{{}}}", node.children),
                                    Kind::Array => format!("[{}]", node.children),
                                    _ => excerpt(&source[node.value.clone()]).to_owned(),
                                };
                                let button =
                                    ui.button(format!("{label}  {value}")).small().w_fill();
                                if (if selected == Some(id) {
                                    button.outline()
                                } else {
                                    button.ghost()
                                })
                                .clicked()
                                {
                                    selected = Some(id);
                                    reveal = true;
                                }
                            });
                    });
            });
        });
        let range = selected
            .filter(|_| reveal)
            .map(|id| tree.nodes[id].value.clone());
        let changed = split.second(|ui| edit(ui, source, range));
        self.selected = selected;
        if let Some(id) = toggle {
            tree.nodes[id].expanded = !tree.nodes[id].expanded;
            tree.refresh();
        }
        if reveal || toggle.is_some() {
            ui.request_repaint();
        }
        changed
    }
}

/// Change only whitespace outside strings. Re-serializing a map would lose duplicate
/// keys and could change large numbers or the spelling of escape sequences.
pub fn format_source(source: &str, pretty: bool) -> Result<String, String> {
    serde_json::from_str::<serde_json::Value>(source).map_err(|error| {
        localized!(
            "JSON 格式错误 · {error}",
            "Invalid JSON · {error}",
            "JSON 格式錯誤 · {error}"
        )
    })?;
    let mut output = String::with_capacity(source.len());
    let mut depth = 0;
    let mut previous = None;
    let mut quoted = false;
    let mut escaped = false;
    for ch in source.chars() {
        if quoted {
            output.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
            continue;
        }
        if ch.is_ascii_whitespace() {
            continue;
        }
        let close = matches!(ch, ']' | '}');
        if close {
            depth -= 1;
        }
        let after_open = matches!(previous, Some('[' | '{'));
        if pretty {
            if (close != after_open) || previous == Some(',') {
                output.push('\n');
                output.extend(std::iter::repeat_n(' ', depth * 2));
            } else if previous == Some(':') {
                output.push(' ');
            }
        }
        output.push(ch);
        quoted = ch == '"';
        if matches!(ch, '[' | '{') {
            depth += 1;
        }
        previous = Some(ch);
    }
    if source.ends_with('\n') {
        output.push('\n');
    }
    Ok(output)
}

fn excerpt(text: &str) -> &str {
    &text[..text.floor_char_boundary(96)]
}

impl Tree {
    fn refresh(&mut self) {
        self.visible.clear();
        let mut index = 0;
        while let Some(node) = self.nodes.get(index) {
            self.visible.push(index);
            index = if node.expanded { index + 1 } else { node.next };
        }
    }
}

fn parse(text: &str) -> ParseResult {
    // Validate without building a second tree. The source spans retain original
    // key order, duplicate keys, and number spelling.
    let mut decoder = serde_json::Deserializer::from_str(text);
    IgnoredAny::deserialize(&mut decoder)
        .and_then(|_| decoder.end())
        .map_err(|error| Problem {
            line: error.line(),
            column: error.column(),
            message: localized!(
                "JSON 格式错误 · {error}",
                "Invalid JSON · {error}",
                "JSON 格式錯誤 · {error}"
            ),
        })?;
    let mut scanner = Scanner {
        bytes: text.as_bytes(),
        at: 0,
        nodes: Vec::new(),
    };
    scanner.scan(Label::Root, 0).map_err(|message| Problem {
        message: message.into(),
        line: 0,
        column: 0,
    })?;
    let mut tree = Tree {
        nodes: scanner.nodes,
        visible: Vec::new(),
    };
    tree.refresh();
    Ok(tree)
}

struct Scanner<'a> {
    bytes: &'a [u8],
    at: usize,
    nodes: Vec<Node>,
}

impl Scanner<'_> {
    fn peek(&mut self) -> Option<u8> {
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
        self.bytes.get(self.at).copied()
    }

    fn string(&mut self) -> Range<usize> {
        let start = self.at;
        self.at += 1;
        loop {
            let byte = self.bytes[self.at];
            self.at += 1;
            match byte {
                b'"' => break,
                b'\\' => self.at += 1,
                _ => {}
            }
        }
        start..self.at
    }

    fn scan(&mut self, label: Label, depth: usize) -> Result<(), &'static str> {
        if depth >= 128 || self.nodes.len() >= 150_000 {
            return Err(tr("JSON 结构超过可展开的深度或节点数量。"));
        }
        let kind = match self.peek() {
            Some(b'{') => Kind::Object,
            Some(b'[') => Kind::Array,
            Some(b'"') => Kind::String,
            _ => Kind::Scalar,
        };
        let id = self.nodes.len();
        let start = self.at;
        self.nodes.push(Node {
            label,
            value: start..start,
            kind,
            depth,
            next: id + 1,
            children: 0,
            expanded: depth == 0,
        });
        let mut children = 0;
        if kind.collection() {
            self.at += 1;
            while !matches!(self.peek(), Some(b']' | b'}')) {
                let label = if matches!(kind, Kind::Object) {
                    let key = self.string();
                    self.peek();
                    self.at += 1;
                    Label::Key(key)
                } else {
                    Label::Item(children)
                };
                self.scan(label, depth + 1)?;
                children += 1;
                if self.peek() == Some(b',') {
                    self.at += 1;
                }
            }
            self.at += 1;
        } else if matches!(kind, Kind::String) {
            self.string();
        } else {
            self.at += self.bytes[self.at..]
                .iter()
                .take_while(|&&byte| {
                    !byte.is_ascii_whitespace() && !matches!(byte, b',' | b']' | b'}')
                })
                .count();
        }
        let next = self.nodes.len();
        let node = &mut self.nodes[id];
        node.value.end = self.at;
        node.next = next;
        node.children = children;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting_preserves_tokens_and_rejects_incomplete_input() {
        let raw = r#"{"z":123456789012345678901,"z":[" x, \" ",{},[]]}"#;
        let pretty = format_source(raw, true).unwrap();
        assert!(pretty.starts_with("{\n  \"z\": 123456789012345678901,\n"));
        assert_eq!(format_source(&pretty, false).unwrap(), raw);
        assert!(format_source("{\"x\":}", true).is_err());
    }

    #[test]
    fn retains_original_json_spans_order_duplicate_keys_and_long_integers() {
        let input = "{\n  \"😀\": [9007199254740993123, \"quoted\\\" text\"],\n  \"😀\": null\n}";
        let mut tree = parse(input).ok().unwrap();
        assert_eq!(tree.visible, [0, 1, 4]);
        tree.nodes[1].expanded = true;
        tree.refresh();
        assert_eq!(tree.visible, [0, 1, 2, 3, 4]);
        assert_eq!(&input[tree.nodes[2].value.clone()], "9007199254740993123");
        assert_eq!(&input[tree.nodes[3].value.clone()], r#""quoted\" text""#);
    }

    #[test]
    fn rejects_non_json_before_indexing() {
        for input in ["{\"x\":}", "[1,]", "01", "null true", "\"a\\x\"", ""] {
            assert!(parse(input).is_err(), "{input}");
        }
        assert!(parse(&format!("{}0{}", "[".repeat(129), "]".repeat(129))).is_err());
    }
}
