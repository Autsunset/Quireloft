use crate::editor_find::{Edit, EditorView};
use crate::locale::tr;
use cpui::{Key, KeyCode, Response, Shortcut, Ui};
use std::collections::HashSet;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    FormatJson,
    MinifyJson,
    SelectLine,
    MoveUp,
    MoveDown,
    CopyUp,
    CopyDown,
    Delete,
    Above,
    Below,
    Join,
    Indent,
    Outdent,
    Spaces,
    Tabs,
    Trim,
    RemoveEmpty,
    RemoveBlank,
    CollapseBlank,
    Sort,
    SortDescending,
    Unique,
    Upper,
    Lower,
}

use Command::*;

pub const GROUPS: &[(&str, &[Command])] = &[
    (
        "行编辑",
        &[
            SelectLine, MoveUp, MoveDown, CopyUp, CopyDown, Delete, Above, Below, Join,
        ],
    ),
    (
        "缩进与空白",
        &[
            Indent,
            Outdent,
            Spaces,
            Tabs,
            Trim,
            RemoveEmpty,
            RemoveBlank,
            CollapseBlank,
        ],
    ),
    ("排序与转换", &[Sort, SortDescending, Unique, Upper, Lower]),
    ("JSON", &[FormatJson, MinifyJson]),
];

impl Command {
    pub fn label(self) -> &'static str {
        tr(match self {
            FormatJson => "格式化 JSON",
            MinifyJson => "压缩 JSON",
            SelectLine => "选中整行",
            MoveUp => "上移行",
            MoveDown => "下移行",
            CopyUp => "向上复制行",
            CopyDown => "向下复制行",
            Delete => "删除整行",
            Above => "在上方插入行",
            Below => "在下方插入行",
            Join => "合并行",
            Indent => "增加缩进",
            Outdent => "减少缩进",
            Spaces => "缩进转为空格",
            Tabs => "缩进转为制表符",
            Trim => "清除行尾空白",
            RemoveEmpty => "删除空行",
            RemoveBlank => "删除空行及纯空白行",
            CollapseBlank => "连续空白行保留一行",
            Sort => "行升序排列",
            SortDescending => "行降序排列",
            Unique => "删除重复行（保留首次）",
            Upper => "转为大写",
            Lower => "转为小写",
        })
    }

    pub fn keys_label(self) -> String {
        if self == Trim {
            format!("{}, {}", Shortcut::command('k'), Shortcut::command('x'))
        } else {
            self.shortcut()
                .map_or_else(|| tr("F1 · 搜索命令名").to_owned(), |key| key.to_string())
        }
    }

    pub fn shortcut(self) -> Option<Shortcut> {
        let copy_line = |key| {
            let keys = Shortcut::new(key).alt().shift();
            if cfg!(target_os = "linux") {
                keys.ctrl()
            } else {
                keys
            }
        };
        Some(match self {
            FormatJson if cfg!(target_os = "linux") => Shortcut::command('i').shift(),
            FormatJson => Shortcut::new('f').alt().shift(),
            SelectLine => Shortcut::command('l'),
            MoveUp => Shortcut::new(Key::Up).alt(),
            MoveDown => Shortcut::new(Key::Down).alt(),
            CopyUp => copy_line(Key::Up),
            CopyDown => copy_line(Key::Down),
            Delete => Shortcut::command('k').shift(),
            Above => Shortcut::command(Key::Enter).shift(),
            Below => Shortcut::command(Key::Enter),
            Indent => Shortcut::command(']'),
            Outdent => Shortcut::command('['),
            Join if cfg!(target_os = "macos") => Shortcut::new('j').ctrl(),
            _ => return None,
        })
    }
}

pub fn palette_key() -> Shortcut {
    Shortcut::command('p').shift()
}

#[derive(Default)]
pub struct TextTools {
    pub editor: Option<Response>,
    chord_until: Option<std::time::Duration>,
    open: bool,
    focus_query: bool,
    query: String,
    selected: usize,
}

impl TextTools {
    fn open(&mut self) {
        self.chord_until = None;
        self.open = true;
        self.focus_query = true;
        self.query.clear();
        self.selected = 0;
    }

    pub fn button(&mut self, ui: &mut Ui<'_>, paged: bool) {
        let label = if paged {
            tr("文本命令（当前块）")
        } else {
            tr("文本命令")
        };
        if ui.button(label).small().ghost().clicked() {
            self.open();
            ui.request_repaint();
        }
    }

    pub fn controls(
        &mut self,
        ui: &mut Ui<'_>,
        active: bool,
        json: bool,
        focus_editor: &mut bool,
    ) -> Option<Command> {
        if active
            && (ui.shortcut_pressed(palette_key()) || ui.shortcut_pressed(Shortcut::new(Key::F1)))
        {
            self.open();
        }
        let commands = || {
            GROUPS
                .iter()
                .flat_map(|(_, items)| items.iter().copied())
                .filter(|cmd| json || !matches!(cmd, FormatJson | MinifyJson))
        };
        if !active || !self.editor.is_some_and(|area| area.focused()) {
            self.chord_until = None;
        }
        if !self.open {
            let editor = self.editor.filter(|area| active && area.focused())?;
            if self.chord_until.is_some_and(|until| ui.elapsed() < until) {
                if ui.input().shortcuts.contains(&Shortcut::command('x'))
                    && ui.key_pressed_on(&editor, Key::Cut)
                {
                    ui.take_key(Key::Cut);
                    self.chord_until = None;
                    return Some(Trim);
                }
                if !ui.input().shortcuts.is_empty() || ui.input().pressed {
                    self.chord_until = None;
                }
            }
            if ui.shortcut_pressed(Shortcut::command('k')) {
                self.chord_until = Some(ui.elapsed() + std::time::Duration::from_secs(5));
                return None;
            }
            for command in commands() {
                let Some(key) = command.shortcut() else {
                    continue;
                };
                if !ui.input().shortcuts.contains(&key) {
                    continue;
                }
                match key.key {
                    KeyCode::Named(named) if ui.key_pressed_on(&editor, named) => {
                        ui.take_key(named);
                    }
                    KeyCode::Char(_) if ui.shortcut_pressed(key) => {}
                    _ => continue,
                }
                return Some(command);
            }
            return None;
        }
        let mut close = false;
        let mut chosen = None;
        ui.key("text-commands", |ui| {
            ui.column().w_fill().px(12).gap(3).children(|ui| {
                let input = ui.row().w_fill().gap(4).children(|ui| {
                    let input = ui
                        .text_input(&mut self.query)
                        .w_fill()
                        .placeholder(tr("搜索文本命令"))
                        .aria_label(tr("搜索文本命令"))
                        .response();
                    close = crate::theme::icon_action(
                        ui,
                        cpui::IconName::Close,
                        tr("关闭文本命令"),
                        true,
                    )
                    .clicked();
                    if ui.key_pressed_on(&input, Key::Escape)
                        || active && ui.shortcut_pressed(Shortcut::new(Key::Escape))
                    {
                        ui.take_key(Key::Escape);
                        close = true;
                    }
                    input
                });
                if std::mem::take(&mut self.focus_query) {
                    ui.focus(&input);
                }
                if input.changed() {
                    self.selected = 0;
                }
                let query = self.query.trim().to_lowercase();
                let matches: Vec<_> = commands()
                    .filter(|cmd| cmd.label().to_lowercase().contains(&query))
                    .collect();
                if matches.is_empty() {
                    ui.text(tr("没有匹配的命令")).muted();
                    return;
                }
                if ui.key_pressed_on(&input, Key::Down) {
                    self.selected = (self.selected + 1) % matches.len();
                }
                if ui.key_pressed_on(&input, Key::Up) {
                    self.selected = (self.selected + matches.len() - 1) % matches.len();
                }
                if input.submitted() {
                    chosen = matches.get(self.selected).copied();
                }
                let start = self.selected.saturating_sub(4);
                ui.scroll().w_fill().h(132).children(|ui| {
                    for (i, cmd) in matches.iter().enumerate().skip(start) {
                        let row = ui.button(cmd.label()).small().w_fill();
                        if (if i == self.selected {
                            row.outline()
                        } else {
                            row.ghost()
                        })
                        .clicked()
                        {
                            chosen = Some(*cmd);
                        }
                    }
                });
            });
        });
        if close || chosen.is_some() {
            self.open = false;
            *focus_editor = true;
            ui.request_repaint();
        }
        chosen
    }
}

fn line_start(text: &str, pos: usize) -> usize {
    text[..pos].rfind('\n').map_or(0, |i| i + 1)
}
fn line_end(text: &str, pos: usize) -> usize {
    text[pos..].find('\n').map_or(text.len(), |i| pos + i)
}
fn line_range(text: &str, sel: &Range<usize>) -> Range<usize> {
    let end = if !sel.is_empty() && text[..sel.end].ends_with('\n') {
        sel.end - 1
    } else {
        sel.end
    };
    line_start(text, sel.start)..line_end(text, end)
}

fn blank(s: &str) -> bool {
    s.trim_matches([' ', '\t']).is_empty()
}
fn indentation(s: &str) -> &str {
    &s[..s.len() - s.trim_start_matches([' ', '\t']).len()]
}

// Work with LF-normalized source. The document writer owns on-disk encoding and line endings.
impl Command {
    pub fn apply(
        self,
        text: &str,
        sel: Range<usize>,
        scope: Range<usize>,
        more: bool,
        view: &mut EditorView,
    ) {
        if text.get(sel.clone()).is_none() || matches!(self, FormatJson | MinifyJson) {
            return;
        }
        if matches!(self, Upper | Lower) {
            let word = |c: char| c.is_alphanumeric() || c == '_';
            let range = if sel.is_empty() {
                let before = text[..sel.start].trim_end_matches(word).len();
                before..text.len() - text[sel.end..].trim_start_matches(word).len()
            } else {
                sel
            };
            let value = if self == Upper {
                text[range.clone()].to_uppercase()
            } else {
                text[range.clone()].to_lowercase()
            };
            let reveal = range.start..range.start + value.len();
            apply_edit(text, range, value, reveal, view);
            return;
        }
        let bulk = matches!(
            self,
            Spaces
                | Tabs
                | Trim
                | RemoveEmpty
                | RemoveBlank
                | CollapseBlank
                | Sort
                | SortDescending
                | Unique
        );
        let Some(source) = text.get(scope.clone()) else {
            return;
        };
        let whole = bulk && sel.is_empty();
        let sel = if bulk && !whole {
            let clipped = sel.start.max(scope.start)..sel.end.min(scope.end);
            if clipped.is_empty() {
                return;
            }
            clipped
        } else {
            sel
        };
        if !whole
            && (sel.start < scope.start || sel.end > scope.end || more && sel.start == scope.end)
        {
            return;
        }
        let local = sel.start.saturating_sub(scope.start)..sel.end.saturating_sub(scope.start);
        let mut lines = if whole {
            0..source.strip_suffix('\n').unwrap_or(source).len()
        } else {
            line_range(source, &local)
        };
        let block = &source[lines.clone()];
        let has_newline = lines.end < source.len();
        let after = lines.end + usize::from(has_newline);
        let selection = |range: Range<usize>| range.start + scope.start..range.end + scope.start;
        let last = local.end.min(lines.end);
        let (value, reveal) = match self {
            SelectLine => {
                let end =
                    if local.start == lines.start && local.end == after && after < source.len() {
                        (line_end(source, after) + 1).min(source.len())
                    } else {
                        after
                    };
                view.reveal = Some(selection(lines.start..end));
                return;
            }
            Delete => {
                if has_newline {
                    lines.end = after;
                } else if lines.start > 0 {
                    lines.start -= 1;
                }
                (String::new(), lines.start..lines.start)
            }
            CopyUp | CopyDown => {
                let at = if self == CopyUp {
                    lines.start
                } else {
                    lines.start + block.len() + 1
                };
                let delta = at - lines.start;
                (
                    format!("{block}\n{block}"),
                    local.start + delta..last + delta,
                )
            }
            MoveUp => {
                if lines.start == 0 {
                    return;
                }
                let prev = line_start(source, lines.start - 1);
                let delta = lines.start - prev;
                let value = format!("{block}\n{}", &source[prev..lines.start - 1]);
                lines.start = prev;
                (value, local.start - delta..last - delta)
            }
            MoveDown => {
                if !has_newline || more && after == source.len() {
                    return;
                }
                let end = line_end(source, after);
                let next = &source[after..end];
                let delta = next.len() + 1;
                lines.end = end;
                (
                    format!("{next}\n{block}"),
                    local.start + delta..last + delta,
                )
            }
            Above | Below => {
                let at = if self == Above {
                    lines.start
                } else {
                    lines.end
                };
                let indent = indentation(if self == Above {
                    block
                } else {
                    block.rsplit('\n').next().unwrap_or("")
                });
                lines = at..at;
                let caret = at + indent.len() + usize::from(self == Below);
                (
                    if self == Above {
                        format!("{indent}\n")
                    } else {
                        format!("\n{indent}")
                    },
                    caret..caret,
                )
            }
            Join => {
                if !block.contains('\n') {
                    if !has_newline || more && after == source.len() {
                        return;
                    }
                    lines.end = line_end(source, after);
                }
                let mut rows = source[lines.clone()].split('\n');
                let mut value = rows.next().unwrap_or("").to_owned();
                for row in rows {
                    let row = row.trim_start_matches([' ', '\t']);
                    if !value.is_empty() && !value.ends_with(char::is_whitespace) && !row.is_empty()
                    {
                        value.push(' ');
                    }
                    value.push_str(row);
                }
                let caret = lines.start + value.len();
                (value, caret..caret)
            }
            _ => {
                let (value, no_lines) = self.rewrite_lines(block);
                if no_lines && has_newline {
                    lines.end = after;
                }
                let reveal = if local.is_empty() && matches!(self, Indent | Outdent) {
                    let column = (local.start - lines.start)
                        .saturating_add_signed(value.len() as isize - block.len() as isize);
                    let at = lines.start + column;
                    at..at
                } else if whole {
                    let at = value.floor_char_boundary(local.start.min(value.len()));
                    at..at
                } else {
                    lines.start..lines.start + value.len()
                };
                (value, reveal)
            }
        };
        apply_edit(text, selection(lines), value, selection(reveal), view);
    }

    fn rewrite_lines(self, block: &str) -> (String, bool) {
        let mut rows: Vec<_> = block.split('\n').collect();
        match self {
            Sort => rows.sort_unstable(),
            SortDescending => rows.sort_unstable_by(|a, b| b.cmp(a)),
            Unique => {
                let mut seen = HashSet::new();
                rows.retain(|row| seen.insert(*row));
            }
            RemoveEmpty => rows.retain(|row| !row.is_empty()),
            RemoveBlank => rows.retain(|row| !blank(row)),
            CollapseBlank => rows.dedup_by(|a, b| blank(a) && blank(b)),
            _ => {}
        }
        let mut value = String::with_capacity(block.len());
        for (i, &row) in rows.iter().enumerate() {
            if i > 0 {
                value.push('\n');
            }
            match self {
                Trim => value.push_str(row.trim_end_matches([' ', '\t'])),
                Indent => {
                    value.push_str("    ");
                    value.push_str(row);
                }
                Outdent => {
                    let spaces = row.bytes().take(4).take_while(|b| *b == b' ').count();
                    value.push_str(row.strip_prefix('\t').unwrap_or(&row[spaces..]));
                }
                Spaces | Tabs => {
                    let prefix = indentation(row);
                    let width = prefix
                        .bytes()
                        .fold(0, |n, b| n + if b == b'\t' { 4 - n % 4 } else { 1 });
                    if self == Tabs {
                        value.extend(std::iter::repeat_n('\t', width / 4));
                    }
                    value.extend(std::iter::repeat_n(
                        ' ',
                        if self == Tabs { width % 4 } else { width },
                    ));
                    value.push_str(&row[prefix.len()..]);
                }
                _ => value.push_str(row),
            }
        }
        (value, rows.is_empty())
    }
}

fn apply_edit(
    text: &str,
    range: Range<usize>,
    value: String,
    reveal: Range<usize>,
    view: &mut EditorView,
) {
    if text[range.clone()] != value {
        view.edit = Some(Edit { range, value });
    }
    view.reveal = Some(reveal);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(cmd: Command, source: &str, selected: Range<usize>) -> (String, Range<usize>) {
        let mut view = EditorView::default();
        cmd.apply(source, selected.clone(), 0..source.len(), false, &mut view);
        let mut result = source.to_string();
        if let Some(edit) = view.edit {
            result.replace_range(edit.range, &edit.value);
        }
        let cursor = view.reveal.unwrap_or(selected);
        assert!(result.get(cursor.clone()).is_some());
        (result, cursor)
    }

    #[test]
    fn cleanup_preserves_final_newline_and_limits_edits_to_selected_rows() {
        assert_eq!(run(RemoveEmpty, "\n \t\nX\n\n", 0..0).0, " \t\nX\n");
        assert_eq!(run(RemoveBlank, " \t\n\n", 0..0).0, "");
        assert_eq!(run(CollapseBlank, "x\n\n\t\n\ny", 0..0).0, "x\n\ny");
        assert_eq!(run(Unique, "乙\n甲\n乙\n", 0..0).0, "乙\n甲\n");
        assert_eq!(run(Sort, "z\nc\nb\na", 2..6).0, "z\nb\nc\na");
        assert_eq!(run(Trim, "a  \nb \n", 4..5).0, "a  \nb\n");
        assert_eq!(run(Tabs, "  \t  ü \t x", 0..0).0, "\t  ü \t x");
        assert_eq!(run(Spaces, "  \t  ü \t x", 0..0).0, "      ü \t x");
        assert_eq!(run(Upper, "ß😀", 0..2), ("SS😀".into(), 0..2));
    }

    #[test]
    fn line_commands_keep_multibyte_selections_valid() {
        assert_eq!(run(MoveDown, "甲\n乙\nx", 0..4), ("乙\n甲\nx".into(), 4..7));
        assert_eq!(run(MoveUp, "x\n猫", 2..5), ("猫\nx".into(), 0..3));
        assert_eq!(run(CopyDown, "x\n猫", 2..5), ("x\n猫\n猫".into(), 6..9));
        assert_eq!(run(Delete, "x\n猫", 2..2).0, "x");
        assert_eq!(run(Join, "甲\n  乙", 0..0).0, "甲 乙");
        assert_eq!(run(Below, "  猫", 2..2), ("  猫\n  ".into(), 8..8));
        assert_eq!(run(SelectLine, "a\nb\nc", 0..2).1, 0..4);
    }

    #[test]
    fn bulk_commands_exclude_partial_lines_of_a_page() {
        let source = "tail\nz\nb\nhead";
        let mut view = EditorView::default();
        Sort.apply(source, 0..0, 5..9, true, &mut view);
        let edit = view.edit.unwrap();
        assert_eq!(edit.range, 5..8);
        assert_eq!(edit.value, "b\nz");
        let mut view = EditorView::default();
        MoveDown.apply(source, 7..7, 5..9, true, &mut view);
        assert!(view.edit.is_none());
    }
}
