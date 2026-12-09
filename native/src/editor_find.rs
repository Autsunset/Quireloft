use crate::locale::{localized, tr};
use crate::theme::icon_action;
use cpui::{IconName, Key, Ui};
use regex::{Captures, Regex, RegexBuilder};
use std::ops::Range;

const MAX_MATCHES: usize = 100_000;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Open {
    #[default]
    None,
    Find,
    Replace,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Step(bool),
    ReplaceOne,
    ReplaceAll,
    Close,
}

#[derive(Clone, Copy, Debug, Default, PartialOrd, Ord, PartialEq, Eq)]
pub struct Position(pub usize, pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub start: Position,
    pub end: Position,
}

impl Hit {
    pub fn on_page(self, page: usize, len: usize) -> Range<usize> {
        let start = if self.start.0 < page { 0 } else { self.start.1 };
        let end = if self.end.0 > page { len } else { self.end.1 };
        start..end
    }
}

#[derive(Default)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub capped: bool,
}

impl Results {
    pub fn push(&mut self, start: Position, end: Position) -> bool {
        if self.hits.len() == MAX_MATCHES {
            self.capped = true;
            return false;
        }
        self.hits.push(Hit { start, end });
        true
    }
}

#[derive(Clone)]
pub struct Pattern {
    regex: Regex,
    expand: bool,
    whole_word: bool,
}

impl Pattern {
    pub fn new(query: &str, case: bool, word: bool, regex: bool) -> Result<Self, regex::Error> {
        let pattern = if regex {
            query.to_owned()
        } else {
            regex::escape(query)
        };
        Ok(Self {
            regex: RegexBuilder::new(&pattern)
                .case_insensitive(!case)
                .multi_line(true)
                .build()?,
            expand: regex,
            whole_word: word,
        })
    }

    pub fn ranges<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        self.regex
            .find_iter(text)
            .map(|matched| matched.range())
            .filter(|range| self.accepts(text, range))
    }

    pub fn replacements<'a>(
        &'a self,
        text: &'a str,
        replacement: &'a str,
    ) -> impl Iterator<Item = (Range<usize>, String)> + 'a {
        let template = self.expand.then(|| replacement_template(replacement));
        self.regex.captures_iter(text).filter_map(move |captures| {
            let range = captures.get(0).unwrap().range();
            self.accepts(text, &range)
                .then(|| (range, expand(&captures, replacement, template.as_deref())))
        })
    }

    pub fn replacement_at(
        &self,
        text: &str,
        range: Range<usize>,
        replacement: &str,
    ) -> Option<Edit> {
        let captures = self.regex.captures_at(text, range.start)?;
        if captures.get(0)?.range() != range || !self.accepts(text, &range) {
            return None;
        }
        let template = self.expand.then(|| replacement_template(replacement));
        let value = expand(&captures, replacement, template.as_deref());
        (text[range.clone()] != value).then_some(Edit { range, value })
    }

    fn accepts(&self, text: &str, range: &Range<usize>) -> bool {
        if !self.whole_word {
            return true;
        }
        let inside = &text[range.clone()];
        let joined = |left: Option<char>, right: Option<char>| {
            left.is_some_and(word_char) && right.is_some_and(word_char)
        };
        !joined(
            text[..range.start].chars().next_back(),
            inside.chars().next(),
        ) && !joined(inside.chars().next_back(), text[range.end..].chars().next())
    }
}

fn word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn expand(captures: &Captures<'_>, replacement: &str, template: Option<&str>) -> String {
    let Some(template) = template else {
        return replacement.to_owned();
    };
    let mut value = String::new();
    captures.expand(template, &mut value);
    value
}

fn replacement_template(replacement: &str) -> String {
    let mut template = String::with_capacity(replacement.len());
    let mut chars = replacement.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.peek().copied() {
                Some('n') => template.push('\n'),
                Some('t') => template.push('\t'),
                Some('\\') => template.push('\\'),
                Some(digit @ '0'..='9') => {
                    template.push_str("${");
                    template.push(digit);
                    template.push('}');
                }
                _ => {
                    template.push(ch);
                    continue;
                }
            }
            chars.next();
        } else {
            template.push(ch);
        }
    }
    template
}

pub struct Edit {
    pub range: Range<usize>,
    pub value: String,
}

pub fn merge_edits(text: &str, mut edits: impl Iterator<Item = Edit>) -> Option<Edit> {
    let first = edits.next()?;
    let start = first.range.start;
    let mut end = first.range.end;
    let mut value = first.value;
    for edit in edits {
        value.push_str(&text[end..edit.range.start]);
        value.push_str(&edit.value);
        end = edit.range.end;
    }
    (text[start..end] != value).then_some(Edit {
        range: start..end,
        value,
    })
}

#[derive(Default)]
pub struct EditorView {
    pub reveal: Option<Range<usize>>,
    pub highlights: Vec<Range<usize>>,
    pub edit: Option<Edit>,
    pub selection: Option<Range<usize>>,
    pub focused: bool,
}

#[derive(Default)]
pub struct EditorFind {
    pub open: bool,
    expanded: bool,
    query: String,
    pub replacement: String,
    case: bool,
    word: bool,
    regex: bool,
    pub pattern: Option<Pattern>,
    pub results: Option<Results>,
    current: usize,
    pub message: String,
    pattern_error: String,
    pub selection: Option<Range<usize>>,
    pub anchor: Option<Position>,
    pub pending_step: Option<bool>,
    pub revision: u64,
}

impl EditorFind {
    pub fn invalidate(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.pending_step = None;
        self.results = None;
        self.message.clear();
    }

    pub fn controls(
        &mut self,
        ui: &mut Ui<'_>,
        open: Open,
        focused: bool,
        text: &str,
        replacing: bool,
    ) -> Option<Action> {
        if open != Open::None {
            if !self.open {
                if let Some(selection) = self.selection.clone() {
                    if let Some(seed) = seed(text, selection) {
                        self.query = seed.to_owned();
                        self.compile();
                    }
                }
            }
            self.open = true;
            self.expanded = open == Open::Replace;
        }
        let mut action = shortcut(ui, focused);
        if !self.open {
            if matches!(action, Some(Action::Step(_))) {
                if self.query.is_empty() {
                    if let Some(seed) = self.selection.clone().and_then(|range| seed(text, range)) {
                        self.query = seed.to_owned();
                        self.compile();
                    }
                }
                return action;
            }
            return None;
        }
        let options = (self.case, self.word, self.regex);
        let can_replace = self.expanded && !replacing && self.current_hit().is_some();
        let can_replace_all = can_replace && self.results.as_ref().is_some_and(|r| !r.capped);
        let replace_all_key = cpui::Shortcut::command(Key::Enter).alt();
        let mut bar_focused = false;
        if focused && can_replace && ui.shortcut_pressed(cpui::Shortcut::command('1').shift()) {
            action = Some(Action::ReplaceOne);
        }
        if focused && can_replace_all && ui.shortcut_pressed(replace_all_key) {
            action = Some(Action::ReplaceAll);
            ui.take_key(Key::Enter);
        }
        let mut focus_query = open != Open::None && (!self.expanded || self.query.is_empty());
        let focus_replacement = open == Open::Replace && !self.query.is_empty();
        let has_matches = self.current_hit().is_some();
        let (label, detail) = self.label();
        let theme = ui.theme();
        ui.key("editor-find", |ui| {
            ui.row()
                .w_fill()
                .px(12)
                .pt(6)
                .justify_center()
                .children(|ui| {
                    let width = (ui.available_width() - 24.0).clamp(0.0, 560.0);
                    ui.column()
                        .w(width)
                        .p(5)
                        .gap(4)
                        .rounded(6)
                        .border(1, theme.border)
                        .bg_surface()
                        .children(|ui| {
                            ui.row().w_fill().gap(2).items_center().children(|ui| {
                                let icon = if self.expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                };
                                if icon_action(ui, icon, tr("展开或收起替换"), true).clicked()
                                {
                                    self.expanded = !self.expanded;
                                    focus_query = !self.expanded;
                                    ui.request_repaint();
                                }
                                let input = ui
                                    .text_input(&mut self.query)
                                    .small()
                                    .w_fill()
                                    .max_length(1024)
                                    .placeholder(tr("查找"))
                                    .aria_label(tr("查找"))
                                    .response();
                                bar_focused |= input.focused();
                                if focus_query {
                                    ui.focus(&input);
                                    ui.select_text(&input, 0..self.query.len());
                                }
                                if input.changed() {
                                    self.compile();
                                }
                                if input.submitted() {
                                    action = Some(Action::Step(!ui.input().shift));
                                }
                                if width >= 380.0 {
                                    self.options(ui);
                                }
                                let count = ui.text(label).text_sm().muted().response();
                                if let Some(detail) = &detail {
                                    ui.tooltip(&count, detail);
                                }
                                if icon_action(ui, IconName::ChevronUp, tr("上一处"), has_matches)
                                    .clicked()
                                {
                                    action = Some(Action::Step(false));
                                }
                                if icon_action(ui, IconName::ChevronDown, tr("下一处"), has_matches)
                                    .clicked()
                                {
                                    action = Some(Action::Step(true));
                                }
                                if icon_action(ui, IconName::Close, tr("关闭查找"), true).clicked()
                                {
                                    action = Some(Action::Close);
                                }
                            });
                            if width < 380.0 {
                                ui.row()
                                    .w_fill()
                                    .justify_end()
                                    .gap(2)
                                    .children(|ui| self.options(ui));
                            }
                            if self.expanded {
                                ui.row().w_fill().gap(2).items_center().children(|ui| {
                                    let input = ui
                                        .text_input(&mut self.replacement)
                                        .small()
                                        .w_fill()
                                        .placeholder(tr("替换为"))
                                        .aria_label(tr("替换为"))
                                        .response();
                                    bar_focused |= input.focused();
                                    if focus_replacement {
                                        ui.focus(&input);
                                        ui.select_text(&input, 0..self.replacement.len());
                                    }
                                    let one = icon_action(
                                        ui,
                                        IconName::Replace,
                                        tr("替换当前匹配"),
                                        can_replace,
                                    )
                                    .clicked();
                                    let all = icon_action(
                                        ui,
                                        IconName::ReplaceAll,
                                        tr("全部替换"),
                                        can_replace_all,
                                    )
                                    .clicked();
                                    if one || (input.submitted() && can_replace) {
                                        action = Some(Action::ReplaceOne);
                                    }
                                    if all {
                                        action = Some(Action::ReplaceAll);
                                    }
                                });
                            }
                            let message = if replacing {
                                tr("正在替换…")
                            } else if self.pattern_error.is_empty() {
                                &self.message
                            } else {
                                &self.pattern_error
                            };
                            if !message.is_empty() {
                                ui.text(message).text_sm().muted();
                            }
                        });
                });
        });
        if focused
            && bar_focused
            && can_replace_all
            && ui.input().shortcuts.contains(&replace_all_key)
        {
            action = Some(Action::ReplaceAll);
        }
        if options != (self.case, self.word, self.regex) {
            self.compile();
        }
        if action == Some(Action::Close) {
            ui.take_key(Key::Escape);
            self.open = false;
            self.revision = self.revision.wrapping_add(1);
            self.message.clear();
            self.pending_step = None;
            ui.request_repaint();
        }
        action
    }

    fn options(&mut self, ui: &mut Ui<'_>) {
        toggle(ui, &mut self.case, None, tr("区分大小写"));
        toggle(
            ui,
            &mut self.word,
            Some(IconName::WholeWord),
            tr("全字匹配"),
        );
        toggle(ui, &mut self.regex, Some(IconName::Regex), tr("正则表达式"));
    }

    fn compile(&mut self) {
        self.invalidate();
        self.pattern = None;
        self.pattern_error.clear();
        if !self.query.is_empty() {
            match Pattern::new(&self.query, self.case, self.word, self.regex) {
                Ok(pattern) => self.pattern = Some(pattern),
                Err(error) => {
                    self.pattern_error = localized!(
                        "无效的正则表达式 · {error}",
                        "Invalid regular expression · {error}",
                        "無效的規則運算式 · {error}"
                    )
                }
            }
        }
    }

    fn label(&self) -> (String, Option<String>) {
        let Some(result) = &self.results else {
            let label = if self.pattern.is_some() && self.message.is_empty() {
                tr("正在查找…")
            } else {
                ""
            };
            return (label.to_owned(), None);
        };
        let count = result.hits.len();
        let detail = if result.capped {
            Some(tr("匹配过多，请缩小查找范围。").to_owned())
        } else if count == 0 {
            Some(tr("未找到匹配项。").to_owned())
        } else {
            None
        };
        let label = if count == 0 {
            tr("无匹配").to_owned()
        } else {
            let suffix = if result.capped { "+" } else { "" };
            format!("{}/{count}{suffix}", self.current + 1)
        };
        (label, detail)
    }

    pub fn current_hit(&self) -> Option<Hit> {
        self.results.as_ref()?.hits.get(self.current).copied()
    }

    pub fn set_results(&mut self, results: Results, anchor: Position) -> Option<Hit> {
        let at = results.hits.partition_point(|hit| hit.start < anchor);
        self.current = if self.pending_step.take() == Some(false) {
            at.checked_sub(1)
                .unwrap_or(results.hits.len().saturating_sub(1))
        } else if at < results.hits.len() {
            at
        } else {
            0
        };
        self.results = Some(results);
        self.current_hit()
    }

    pub fn step(&mut self, forward: bool, anchor: Position) -> Option<Hit> {
        let hits = &self.results.as_ref()?.hits;
        if hits.is_empty() {
            return None;
        }
        self.current = if forward {
            hits.partition_point(|hit| hit.start <= anchor) % hits.len()
        } else {
            hits.partition_point(|hit| hit.start < anchor)
                .checked_sub(1)
                .unwrap_or(hits.len() - 1)
        };
        self.current_hit()
    }

    pub fn highlights(&self, page: usize, len: usize) -> Vec<Range<usize>> {
        let Some(results) = self.results.as_ref().filter(|_| self.open) else {
            return Vec::new();
        };
        let start = results.hits.partition_point(|hit| hit.end.0 < page);
        results.hits[start..]
            .iter()
            .take_while(|hit| hit.start.0 <= page)
            .map(|hit| hit.on_page(page, len))
            .collect()
    }
}

fn toggle(ui: &mut Ui<'_>, value: &mut bool, icon: Option<IconName>, label: &str) {
    let button = if let Some(icon) = icon {
        ui.button(label).icon(icon).icon_only()
    } else {
        ui.button("Aa").aria_label(label)
    }
    .small()
    .tooltip(label);
    let button = if *value { button } else { button.ghost() };
    if button.clicked() {
        *value = !*value;
        ui.request_repaint();
    }
}

fn seed(text: &str, selection: Range<usize>) -> Option<&str> {
    if !selection.is_empty() {
        return text
            .get(selection)
            .filter(|seed| seed.chars().count() < 200 && !seed.contains('\n'));
    }
    let (before, after) = (text.get(..selection.start)?, text.get(selection.start..)?);
    let start = before
        .rfind(|ch| !word_char(ch))
        .map_or(0, |at| before.ceil_char_boundary(at + 1));
    let end = after.find(|ch| !word_char(ch)).unwrap_or(after.len()) + selection.start;
    text.get(start..end)
        .filter(|seed| !seed.is_empty() && seed.chars().count() < 200)
}

pub fn shortcut(ui: &Ui<'_>, focused: bool) -> Option<Action> {
    use cpui::Shortcut;
    if !focused {
        return None;
    }
    if ui.key_pressed(Key::Escape) || ui.shortcut_pressed(Shortcut::new(Key::Escape)) {
        Some(Action::Close)
    } else if ui.shortcut_pressed(Shortcut::new(Key::F3).shift())
        || cfg!(target_os = "macos") && ui.shortcut_pressed(Shortcut::command('g').shift())
    {
        Some(Action::Step(false))
    } else if ui.shortcut_pressed(Shortcut::new(Key::F3))
        || cfg!(target_os = "macos") && ui.shortcut_pressed(Shortcut::command('g'))
    {
        Some(Action::Step(true))
    } else {
        None
    }
}

pub fn replaced(count: usize) -> String {
    localized!(
        "已替换 {count} 处",
        "Replaced {count} matches",
        "已取代 {count} 處"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_word_respects_unicode_and_punctuation() {
        let text = "猫猫 猫 Élan éLAN_ ÉLAN x->y";
        let matches = |query| {
            Pattern::new(query, false, true, false)
                .unwrap()
                .ranges(text)
                .map(|range| &text[range])
                .collect::<Vec<_>>()
        };
        assert_eq!(matches("猫"), ["猫"]);
        assert_eq!(matches("élan"), ["Élan", "ÉLAN"]);
        assert_eq!(matches("->"), ["->"]);
    }

    #[test]
    fn regex_replaces_captures_and_literal_backslashes() {
        let pattern = Pattern::new(r"(?P<name>\w+)=(\d+)", true, false, true).unwrap();
        let text = "猫=42";
        let edit = pattern
            .replacement_at(text, 0..text.len(), r"$name \2\t\\n")
            .unwrap();
        assert_eq!(edit.value, "猫 42\t\\n");
        let literal = Pattern::new("猫", true, false, false).unwrap();
        assert_eq!(literal.replacements(text, "$1").next().unwrap().1, "$1");
    }
}
