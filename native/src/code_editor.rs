use crate::editor_find::{EditorView, Highlights};
use crate::encoding::normalize_lines;
use crate::locale::tr;
use cpui::{Color, CursorIcon, Font, FontSystem, Key, Painter, Rect, Response, Shortcut, Ui};
use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;

const TAB: &str = "    ";
const PADDING: f32 = 8.;
const HISTORY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub struct CodeEditor {
    revision: u64,
    lines: Lines,
    selection: Selection,
    history: History,
    scroll: Option<Response>,
    viewport: Rect,
    preferred_x: Option<f32>,
    dragging: bool,
    scroll_at: Duration,
}

/// Controls whether a source view accepts edits while retaining navigation
/// and selection behavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditorMode {
    #[default]
    Editable,
    ReadOnly,
}

impl EditorMode {
    fn is_editable(self) -> bool {
        matches!(self, Self::Editable)
    }
}

#[derive(Default)]
struct Lines {
    starts: Vec<usize>,
    width_counts: BTreeMap<usize, usize>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Selection {
    anchor: usize,
    caret: usize,
}

#[derive(Default)]
struct History {
    edits: VecDeque<Edit>,
    next: usize,
    bytes: usize,
}

struct Edit {
    start: usize,
    removed: String,
    inserted: String,
    before: Selection,
    after: Selection,
}

#[derive(Clone, Copy)]
struct Layout {
    font: Font,
    line_height: f32,
    text_top: f32,
    gutter: f32,
    cell: f32,
    first_line: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Span {
    pub bytes: Range<u16>,
    pub rgb: u32,
}

impl CodeEditor {
    pub fn reset(&mut self, text: &str) {
        let revision = self.revision.wrapping_add(1);
        *self = Self {
            revision,
            lines: Lines::new(text),
            ..Self::default()
        };
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn release_large_index(&mut self, minimum_bytes: usize) -> bool {
        if self.lines.starts.capacity() * std::mem::size_of::<usize>() < minimum_bytes {
            return false;
        }
        self.lines = Lines::default();
        true
    }

    pub fn show<'a>(
        &mut self,
        ui: &mut Ui<'_>,
        text: &mut String,
        first_line: u64,
        zoom: f32,
        search: &mut EditorView,
        focus: &mut bool,
        colors: impl Fn(usize, &str) -> &'a [Span],
    ) -> bool {
        self.show_with_mode(
            ui,
            text,
            first_line,
            zoom,
            search,
            focus,
            EditorMode::Editable,
            colors,
        )
    }

    pub fn show_with_mode<'a>(
        &mut self,
        ui: &mut Ui<'_>,
        text: &mut String,
        first_line: u64,
        zoom: f32,
        search: &mut EditorView,
        focus: &mut bool,
        mode: EditorMode,
        colors: impl Fn(usize, &str) -> &'a [Span],
    ) -> bool {
        let editable = mode.is_editable();
        if self.lines.starts.is_empty() {
            self.lines.rebuild(text);
        }
        let revision = self.revision;
        let mut redraw = false;
        if let Some(edit) = search.edit.take() {
            if editable {
                redraw = self.replace_range(text, edit.range, &edit.value);
            }
            search.highlights = Highlights::default();
        }
        let theme = ui.theme();
        let font = Font::mono(theme.font_size * zoom);
        let metrics = ui.font_system().metrics(font);
        let glyphs = (metrics.ascent + metrics.descent).ceil();
        let cell = ui.font_system().measure(font, "M");
        let layout = Layout {
            font,
            line_height: (glyphs + 4. * zoom).ceil(),
            text_top: (2. * zoom).round(),
            gutter: (first_line + self.lines.starts.len() as u64 - 1)
                .to_string()
                .len() as f32
                * cell
                + 2. * PADDING,
            cell,
            first_line,
        };
        let previous_scroll = self.scroll;
        let size = if self.viewport.h > 0. {
            (self.viewport.w, self.viewport.h)
        } else {
            (ui.available_width(), ui.window_size().1)
        };
        let offset = previous_scroll.map_or((0., 0.), |scroll| {
            (ui.scroll_offset_x(&scroll), ui.scroll_offset(&scroll))
        });
        let width = (layout.gutter + self.lines.columns() as f32 * cell + 3. * PADDING).max(size.0);
        let height =
            (2. * PADDING + self.lines.starts.len() as f32 * layout.line_height).max(size.1);
        if let Some(range) = search
            .reveal
            .take()
            .filter(|range| text.get(range.clone()).is_some())
        {
            self.selection = Selection {
                anchor: range.start,
                caret: range.end,
            };
            if self.revision != revision {
                if let Some(edit) = self.history.edits.back_mut() {
                    edit.after = self.selection;
                }
            }
            self.preferred_x = None;
            redraw = true;
        }
        let frame = ui.column().fill().p(12);
        let ((area, scroll), viewport) = frame.children(|ui| {
            ui.column()
                .fill()
                .rounded(6)
                .border(1, theme.border)
                .p(1)
                .overflow_hidden()
                .children_with_response(|ui| {
                    ui.scroll().both_axes().fill().children_with_response(|ui| {
                        ui.canvas(width, height)
                            .ime()
                            .keys(&[Key::PageUp, Key::PageDown])
                            .aria_role(cpui::accesskit::Role::MultilineTextInput)
                            .aria_label(tr("文档正文"))
                            .paint(|painter| {
                                self.paint(
                                    painter,
                                    text,
                                    layout,
                                    offset,
                                    size,
                                    &colors,
                                    &search.highlights,
                                )
                            })
                    })
                })
        });
        self.scroll = Some(scroll);
        let view = viewport.rect().inset(1., 1.);
        if (view.w, view.h) != (self.viewport.w, self.viewport.h) {
            ui.request_repaint();
        }
        self.viewport = view;
        if std::mem::take(focus) {
            ui.focus(&area);
            ui.request_repaint();
        }
        ui.grab(&area);
        if area.hovered() || area.pressed() {
            ui.set_cursor(CursorIcon::Text);
        }
        if ui.input().pressed {
            self.dragging = area.pressed();
            if self.dragging && !ui.input().shift {
                if let Some((x, y)) = ui.pointer() {
                    self.selection = Selection::caret(self.byte_at(
                        ui.font_system(),
                        text,
                        layout,
                        area.rect(),
                        x,
                        y,
                    ));
                }
            }
        }
        let mut drag_scroll = None;
        if self.dragging && (ui.input().down || ui.input().released) {
            if let Some((x, y)) = ui.pointer() {
                let before = self.selection;
                let mut point = (x, y);
                if ui.input().down && view.h > 0. {
                    point.0 = x.clamp(view.x, view.right());
                    point.1 = y.clamp(view.y, view.bottom() - 1.);
                    let delta = y - point.1;
                    if delta != 0.
                        && !(delta < 0. && offset.1 == 0.)
                        && !(delta > 0. && offset.1 >= height - size.1)
                    {
                        let now = ui.elapsed();
                        if now >= self.scroll_at {
                            let dy = (delta * 0.25).clamp(-40., 40.);
                            drag_scroll = Some(offset.1 + dy);
                            point.1 += dy;
                            self.scroll_at = now + Duration::from_millis(16);
                        }
                        ui.request_repaint_after(self.scroll_at.saturating_sub(now));
                    }
                }
                self.selection.caret = self.byte_at(
                    ui.font_system(),
                    text,
                    layout,
                    area.rect(),
                    point.0,
                    point.1,
                );
                if area.double_clicked() {
                    self.selection = word_at(text, self.selection.caret);
                }
                self.preferred_x = None;
                redraw |= self.selection != before || ui.input().pressed;
            }
        }
        self.dragging &= ui.input().down && !ui.input().cancel;
        if area.focused() {
            redraw |= self.keys(ui, &area, text, layout, size.1, editable);
        }
        if redraw || drag_scroll.is_some() {
            let (x, y) = self.point(ui.font_system(), text, layout, self.selection.caret);
            if view.w > 0. && view.h > 0. {
                let x = offset.0.max(x - view.w + 2. * PADDING).min(x - PADDING);
                let y = offset
                    .1
                    .max(y + layout.line_height - view.h + PADDING)
                    .min(y - PADDING);
                ui.set_scroll_offset_x(&scroll, x);
                ui.set_scroll_offset(&scroll, drag_scroll.unwrap_or(y));
            }
            ui.request_repaint();
        }
        search.selection = Some(self.selection.range());
        search.editor = Some(area);
        search.focused = area.focused();
        revision != self.revision
    }

    fn paint<'a>(
        &self,
        painter: &mut Painter<'_>,
        text: &str,
        layout: Layout,
        offset: (f32, f32),
        size: (f32, f32),
        colors: &impl Fn(usize, &str) -> &'a [Span],
        highlights: &Highlights<'_>,
    ) {
        let theme = *painter.theme();
        let visible = offset.1 / layout.line_height;
        let start = (visible as usize).saturating_sub(2);
        let end = ((visible + size.1 / layout.line_height).ceil() as usize + 2)
            .min(self.lines.starts.len());
        let caret_row = self.lines.row(self.selection.caret);
        let selection = self.selection.range();
        let left = layout.gutter + PADDING;
        if offset.0 < layout.gutter {
            painter.rect(
                Rect::new(0., offset.1 + 5., layout.gutter, (size.1 - 10.).max(0.)),
                theme.muted,
            );
        }
        for row in start..end {
            let y = PADDING + row as f32 * layout.line_height;
            let line = self.lines.range(text, row);
            let source = &text[line.clone()];
            if offset.0 < layout.gutter {
                let number = (layout.first_line + row as u64).to_string();
                let x = layout.gutter - PADDING - painter.measure(layout.font, &number);
                let color = if row == caret_row {
                    theme.foreground
                } else {
                    theme.muted_foreground
                };
                painter.text(layout.font, (x, y + layout.text_top), number, color);
            }
            let plain_ascii = source.len() > 8192
                && !highlights.is_empty()
                && source.bytes().all(|byte| matches!(byte, b' '..=b'~'));
            let first_visible = if plain_ascii {
                line.start + (((offset.0 - left) / layout.cell).floor() as usize).min(source.len())
            } else {
                line.start
            };
            let mut x = left;
            let mut measured = 0;
            for range in highlights.for_line(first_visible, line.end) {
                let from = range.start.max(line.start) - line.start;
                let to = range.end.min(line.end) - line.start;
                let width = if plain_ascii {
                    x = left + from as f32 * layout.cell;
                    (to - from) as f32 * layout.cell
                } else {
                    x += text_width(&source[measured..from], |text| {
                        painter.measure(layout.font, text)
                    });
                    text_width(&source[from..to], |text| painter.measure(layout.font, text))
                };
                if x > offset.0 + size.0 {
                    break;
                }
                if x + width >= offset.0 {
                    painter.rect(
                        Rect::new(x, y, width.max(2.), layout.line_height),
                        theme.warning.alpha(0.32),
                    );
                }
                x += width;
                measured = to;
            }
            if !selection.is_empty() && selection.start <= line.end && selection.end > line.start {
                let from = selection.start.max(line.start) - line.start;
                let to = selection.end.min(line.end) - line.start;
                let x =
                    left + text_width(&source[..from], |text| painter.measure(layout.font, text));
                let mut w =
                    left + text_width(&source[..to], |text| painter.measure(layout.font, text)) - x;
                if selection.end > line.end {
                    w += layout.cell;
                }
                painter.rect(Rect::new(x, y, w, layout.line_height), theme.selection);
            }
            let spans = colors(row, source);
            let y_text = y + layout.text_top;
            let has_caret = row == caret_row && painter.response().focused();
            let preedit = has_caret
                .then(|| painter.ime())
                .flatten()
                .filter(|ime| !ime.preedit().is_empty());
            if let Some(ime) = preedit {
                let byte = self.selection.caret - line.start;
                let x = paint_run(
                    painter,
                    layout,
                    left,
                    y_text,
                    &source[..byte],
                    theme.foreground,
                    offset.0,
                    size.0,
                );
                let composing = ime.preedit();
                let after = paint_run(
                    painter,
                    layout,
                    x,
                    y_text,
                    composing,
                    theme.foreground,
                    offset.0,
                    size.0,
                );
                painter.line(
                    (x, y + layout.line_height - 1.),
                    (after, y + layout.line_height - 1.),
                    1.,
                    theme.accent,
                );
                let byte = ime
                    .preedit_cursor()
                    .map_or(composing.len(), |cursor| cursor.start);
                let caret_x = x + text_width(&composing[..byte], |text| {
                    painter.measure(layout.font, text)
                });
                let caret = Rect::new(caret_x, y, 1., layout.line_height);
                painter.rect(caret, theme.accent);
                painter.ime_caret(caret);
                paint_run(
                    painter,
                    layout,
                    after,
                    y_text,
                    &source[self.selection.caret - line.start..],
                    theme.foreground,
                    offset.0,
                    size.0,
                );
            } else {
                let mut x = left;
                let mut from = 0;
                for span in spans {
                    let start = usize::from(span.bytes.start);
                    let end = usize::from(span.bytes.end);
                    if from < start {
                        x = paint_run(
                            painter,
                            layout,
                            x,
                            y_text,
                            &source[from..start],
                            theme.foreground,
                            offset.0,
                            size.0,
                        );
                    }
                    x = paint_run(
                        painter,
                        layout,
                        x,
                        y_text,
                        &source[start..end],
                        Color::hex(span.rgb),
                        offset.0,
                        size.0,
                    );
                    from = end;
                }
                paint_run(
                    painter,
                    layout,
                    x,
                    y_text,
                    &source[from..],
                    theme.foreground,
                    offset.0,
                    size.0,
                );
                if has_caret {
                    let prefix = &source[..self.selection.caret - line.start];
                    let x = left + text_width(prefix, |text| painter.measure(layout.font, text));
                    let caret = Rect::new(x, y + 1., 1., layout.line_height - 2.);
                    painter.rect(caret, theme.accent);
                    painter.ime_caret(caret);
                }
            }
        }
    }

    fn keys(
        &mut self,
        ui: &mut Ui<'_>,
        area: &Response,
        text: &mut String,
        layout: Layout,
        viewport: f32,
        editable: bool,
    ) -> bool {
        let mut redraw = false;
        if editable
            && (ui.input().keys.contains(&Key::Redo)
                || ui.shortcut_pressed(Shortcut::command('z').shift())
                || ui.shortcut_pressed(Shortcut::command('y')))
        {
            redraw |= self.undo(text, true);
        } else if editable
            && (ui.input().keys.contains(&Key::Undo) || ui.shortcut_pressed(Shortcut::command('z')))
        {
            redraw |= self.undo(text, false);
        }
        if editable {
            if let Some(ime) = ui.ime_on(area) {
                if !ime.text().is_empty() {
                    let value = normalize_lines(ime.text());
                    redraw |= self.replace(text, &value);
                }
                if !ime.preedit().is_empty() {
                    return redraw;
                }
            }
        }
        let shift = ui.input().shift;
        let command = ui.input().command;
        let keys = ui.input().keys.clone();
        for key in keys {
            match key {
                Key::SelectAll => {
                    self.selection = Selection {
                        anchor: 0,
                        caret: text.len(),
                    };
                    self.preferred_x = None;
                    redraw = true;
                }
                Key::Copy | Key::Cut => {
                    let selected = self.selection.range();
                    if !selected.is_empty() {
                        ui.copy_text(&text[selected]);
                        if key == Key::Cut && editable {
                            redraw |= self.replace(text, "");
                        }
                    }
                }
                Key::Enter if editable => redraw |= self.replace(text, "\n"),
                Key::Backspace | Key::Delete => {
                    if !editable {
                        continue;
                    }
                    let selected = self.selection.range();
                    let range = if selected.is_empty() {
                        let caret = self.selection.caret;
                        if key == Key::Backspace {
                            previous(text, caret, command)..caret
                        } else {
                            caret..next(text, caret, command)
                        }
                    } else {
                        selected
                    };
                    redraw |= self.replace_range(text, range, "");
                }
                Key::Left
                | Key::Right
                | Key::WordLeft
                | Key::WordRight
                | Key::Home
                | Key::End
                | Key::Up
                | Key::Down
                | Key::PageUp
                | Key::PageDown => {
                    let caret = self.selection.caret;
                    let range = self.selection.range();
                    let selecting = shift || range.is_empty();
                    let start = self.lines.row(caret);
                    let at = match key {
                        Key::Left if !selecting => range.start,
                        Key::Right if !selecting => range.end,
                        Key::Left | Key::WordLeft => previous(text, caret, key == Key::WordLeft),
                        Key::Right | Key::WordRight => next(text, caret, key == Key::WordRight),
                        Key::Home if command => 0,
                        Key::End if command => text.len(),
                        Key::Home => self.lines.starts[start],
                        Key::End => self.lines.range(text, start).end,
                        _ => {
                            let step = if matches!(key, Key::PageUp | Key::PageDown) {
                                (viewport / layout.line_height).max(1.) as usize
                            } else {
                                1
                            };
                            let row = if matches!(key, Key::Up | Key::PageUp) {
                                start.saturating_sub(step)
                            } else {
                                (start + step).min(self.lines.starts.len() - 1)
                            };
                            let x = self.preferred_x.unwrap_or_else(|| {
                                self.point(ui.font_system(), text, layout, caret).0
                            });
                            self.preferred_x = Some(x);
                            self.byte_on_row(ui.font_system(), text, layout, row, x)
                        }
                    };
                    if !matches!(key, Key::Up | Key::Down | Key::PageUp | Key::PageDown) {
                        self.preferred_x = None;
                    }
                    self.selection.caret = at;
                    if !shift {
                        self.selection.anchor = at;
                    }
                    redraw = true;
                }
                _ => {}
            }
        }
        redraw
    }

    fn replace(&mut self, text: &mut String, value: &str) -> bool {
        self.replace_range(text, self.selection.range(), value)
    }

    fn replace_range(&mut self, text: &mut String, range: Range<usize>, value: &str) -> bool {
        if &text[range.clone()] == value {
            self.selection = Selection::caret(range.end);
            return !range.is_empty();
        }
        let edit = Edit {
            start: range.start,
            removed: text[range.clone()].to_owned(),
            inserted: value.to_owned(),
            before: self.selection,
            after: Selection::caret(range.start + value.len()),
        };
        self.lines.replace(text, range, value);
        self.selection = edit.after;
        self.history.push(edit);
        self.changed();
        true
    }

    fn undo(&mut self, text: &mut String, redo: bool) -> bool {
        let index = if redo {
            self.history.next
        } else if let Some(index) = self.history.next.checked_sub(1) {
            index
        } else {
            return false;
        };
        let Some(edit) = self.history.edits.get(index) else {
            return false;
        };
        let (old, new, selection) = if redo {
            (&edit.removed, &edit.inserted, edit.after)
        } else {
            (&edit.inserted, &edit.removed, edit.before)
        };
        self.lines
            .replace(text, edit.start..edit.start + old.len(), new);
        self.selection = selection;
        self.history.next = index + usize::from(redo);
        self.changed();
        true
    }

    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.preferred_x = None;
    }

    fn point(&self, fonts: &FontSystem, text: &str, layout: Layout, byte: usize) -> (f32, f32) {
        let row = self.lines.row(byte);
        let line = self.lines.range(text, row);
        let width = text_width(&text[line.start..byte], |text| {
            fonts.measure(layout.font, text)
        });
        (
            layout.gutter + PADDING + width,
            PADDING + row as f32 * layout.line_height,
        )
    }

    fn byte_at(
        &self,
        fonts: &FontSystem,
        text: &str,
        layout: Layout,
        area: Rect,
        x: f32,
        y: f32,
    ) -> usize {
        let row = (((y - area.y - PADDING) / layout.line_height) as usize)
            .min(self.lines.starts.len() - 1);
        self.byte_on_row(fonts, text, layout, row, x - area.x)
    }

    fn byte_on_row(
        &self,
        fonts: &FontSystem,
        text: &str,
        layout: Layout,
        row: usize,
        x: f32,
    ) -> usize {
        let line = self.lines.range(text, row);
        let content = &text[line.clone()];
        let mut x = x - layout.gutter - PADDING;
        let tab = fonts.measure(layout.font, TAB);
        let mut at = line.start;
        for piece in content.split('\t') {
            let width = fonts.measure(layout.font, piece);
            if x <= width {
                return at
                    + fonts.index_at(layout.font, piece, cpui::TextDirection::Ltr, x.max(0.));
            }
            x -= width;
            at += piece.len();
            if at == line.end || x <= tab / 2. {
                return at;
            }
            at += 1;
            x -= tab;
        }
        line.end
    }
}

fn paint_run(
    painter: &mut Painter<'_>,
    layout: Layout,
    mut x: f32,
    y: f32,
    source: &str,
    ink: Color,
    offset: f32,
    width: f32,
) -> f32 {
    if source.len() > 8192 && source.bytes().all(|byte| matches!(byte, b' '..=b'~')) {
        // An ASCII run in the monospace font has a fixed advance. Clip
        // minified source before measuring or shaping millions of glyphs.
        let first = (((offset - x) / layout.cell).floor() as usize).min(source.len());
        let last = (((offset + width - x) / layout.cell).ceil() as usize).min(source.len());
        if first < last {
            let at = x + first as f32 * layout.cell;
            painter.text(layout.font, (at, y), &source[first..last], ink);
        }
        return x + source.len() as f32 * layout.cell;
    }
    let tab = layout.cell * TAB.len() as f32;
    for (index, piece) in source.split('\t').enumerate() {
        if index != 0 {
            x += tab;
        }
        let advance = painter.measure(layout.font, piece);
        if !piece.is_empty() && x + advance >= offset && x <= offset + width {
            painter.text(layout.font, (x, y), piece, ink);
        }
        x += advance;
    }
    x
}

fn text_width(source: &str, measure: impl Fn(&str) -> f32) -> f32 {
    let mut pieces = source.split('\t');
    let first = measure(pieces.next().unwrap_or_default());
    let tab = if pieces.clone().next().is_some() {
        measure(TAB)
    } else {
        0.
    };
    first + pieces.map(|piece| tab + measure(piece)).sum::<f32>()
}

impl Lines {
    fn new(text: &str) -> Self {
        let mut result = Self::default();
        result.rebuild(text);
        result
    }

    fn rebuild(&mut self, text: &str) {
        self.starts.clear();
        self.width_counts.clear();
        let mut start = 0;
        for line in text.split('\n') {
            self.starts.push(start);
            self.add_width(line);
            start += line.len() + 1;
        }
    }

    fn columns(&self) -> usize {
        self.width_counts
            .last_key_value()
            .map_or(0, |(&width, _)| width)
    }

    fn width(line: &str) -> usize {
        line.len() + (TAB.len() - 1) * line.matches('\t').count()
    }

    fn add_width(&mut self, line: &str) {
        *self.width_counts.entry(Self::width(line)).or_default() += 1;
    }

    fn replace(&mut self, text: &mut String, range: Range<usize>, value: &str) {
        let first = self.row(range.start);
        let last = self.row(range.end);
        let start = self.starts[first];
        let end = self.range(text, last).end;
        if end - start >= text.len() / 2 {
            text.replace_range(range, value);
            self.rebuild(text);
            return;
        }
        for width in text[start..end].split('\n').map(Self::width) {
            let count = self.width_counts.get_mut(&width).unwrap();
            *count -= 1;
            if *count == 0 {
                self.width_counts.remove(&width);
            }
        }
        if range.len() != value.len() {
            for offset in &mut self.starts[last + 1..] {
                *offset = *offset - range.len() + value.len();
            }
        }
        self.starts.splice(
            first + 1..last + 1,
            value
                .match_indices('\n')
                .map(|(byte, _)| range.start + byte + 1),
        );
        let new_end = end - range.len() + value.len();
        text.replace_range(range, value);
        for line in text[start..new_end].split('\n') {
            self.add_width(line);
        }
    }

    fn row(&self, byte: usize) -> usize {
        self.starts
            .partition_point(|&start| start <= byte)
            .saturating_sub(1)
    }

    fn range(&self, text: &str, row: usize) -> Range<usize> {
        self.starts[row]..self.starts.get(row + 1).map_or(text.len(), |next| next - 1)
    }
}

impl Selection {
    fn caret(byte: usize) -> Self {
        Self {
            anchor: byte,
            caret: byte,
        }
    }

    fn range(self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
}

impl History {
    fn push(&mut self, edit: Edit) {
        while self.edits.len() > self.next {
            self.bytes -= self.edits.pop_back().unwrap().bytes();
        }
        self.bytes += edit.bytes();
        self.edits.push_back(edit);
        while self.edits.len() > 256 || self.bytes > HISTORY_BYTES {
            self.bytes -= self.edits.pop_front().unwrap().bytes();
        }
        self.next = self.edits.len();
    }
}

impl Edit {
    fn bytes(&self) -> usize {
        self.inserted.len() + self.removed.len()
    }
}

fn previous(text: &str, at: usize, word: bool) -> usize {
    let prefix = &text[..at];
    if word {
        prefix
            .unicode_word_indices()
            .next_back()
            .map_or(0, |(start, _)| start)
    } else {
        prefix
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(start, _)| start)
    }
}

fn next(text: &str, at: usize, word: bool) -> usize {
    let suffix = &text[at..];
    if word {
        suffix
            .unicode_word_indices()
            .next()
            .map_or(text.len(), |(start, word)| at + start + word.len())
    } else {
        at + suffix.graphemes(true).next().map_or(0, str::len)
    }
}

fn word_at(text: &str, at: usize) -> Selection {
    let row_start = text[..at].rfind('\n').map_or(0, |pos| pos + 1);
    let row_end = at + text[at..].find('\n').unwrap_or(text.len() - at);
    text[row_start..row_end]
        .split_word_bound_indices()
        .find(|&(start, word)| (row_start + start..row_start + start + word.len()).contains(&at))
        .map_or_else(
            || Selection::caret(at),
            |(start, word)| Selection {
                anchor: row_start + start,
                caret: row_start + start + word.len(),
            },
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_lines_match_a_fresh_index_at_every_edit_boundary() {
        for source in ["", "\n\n", "\t甲\nabcd\n\n😀\t\n", "a\n\tb\nc"] {
            let boundaries: Vec<_> = (0..=source.len())
                .filter(|&byte| source.is_char_boundary(byte))
                .collect();
            for &start in &boundaries {
                for &end in boundaries.iter().filter(|&&end| end >= start) {
                    for value in ["", "\n", "\t", "页间", "\n新\n", "a\n\nb"] {
                        let mut text = source.to_owned();
                        let mut lines = Lines::new(source);
                        lines.replace(&mut text, start..end, value);
                        let expected = Lines::new(&text);
                        assert_eq!(lines.starts, expected.starts);
                        assert_eq!(lines.width_counts, expected.width_counts);
                    }
                }
            }
        }
    }

    #[test]
    fn undo_and_redo_unicode_edits_and_discard_future_history() {
        let mut text = "a页\nb\n".to_owned();
        let mut editor = CodeEditor::default();
        editor.reset(&text);
        editor.selection = Selection {
            anchor: 1,
            caret: 4,
        };
        assert!(editor.replace(&mut text, "功能\t"));
        assert_eq!(text, "a功能\t\nb\n");
        assert_eq!(editor.lines.starts, [0, 9, 11]);
        assert_eq!(editor.lines.columns(), 11);
        assert!(editor.undo(&mut text, false));
        assert_eq!(text, "a页\nb\n");
        assert_eq!(editor.lines.columns(), 4);
        assert_eq!(editor.selection.range(), 1..4);
        assert!(editor.undo(&mut text, true));
        assert_eq!(text, "a功能\t\nb\n");
        assert_eq!(editor.lines.columns(), 11);
        assert!(editor.undo(&mut text, false));
        editor.replace(&mut text, "风");
        assert!(!editor.undo(&mut text, true));
        assert_eq!(text, "a风\nb\n");
    }

    #[test]
    fn composes_and_commits_text_through_the_editor_ime() {
        struct Sample {
            editor: CodeEditor,
            text: String,
            focus: bool,
        }
        impl cpui::App for Sample {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().children(|ui| {
                    self.editor.show(
                        ui,
                        &mut self.text,
                        1,
                        1.,
                        &mut EditorView::default(),
                        &mut self.focus,
                        |_, _| &[],
                    );
                });
            }
        }
        let mut app = Sample {
            editor: CodeEditor::default(),
            text: "let greeting = ".into(),
            focus: true,
        };
        app.editor.reset(&app.text);
        app.editor.selection = Selection::caret(app.text.len());
        let mut ctx = cpui::Context::new(cpui::Theme::light());
        let mut surface = cpui::Offscreen::new(500., 300., 1.).unwrap();
        for _ in 0..3 {
            ctx.frame(&mut surface, &mut app);
        }
        ctx.input.preedit = "输入".into();
        ctx.input.preedit_cursor = Some((3, 3));
        let composing = ctx.frame(&mut surface, &mut app);
        assert!(composing.ime);
        assert!(composing
            .ime_area
            .is_some_and(|rect| rect.w == 1. && rect.x > 35.));
        assert_eq!(app.text, "let greeting = ");
        ctx.input.preedit.clear();
        ctx.input.preedit_cursor = None;
        ctx.input.text.push_str("输入");
        ctx.frame(&mut surface, &mut app);
        assert_eq!(app.text, "let greeting = 输入");
        assert!(app.editor.release_large_index(1));
        assert!(!app.editor.release_large_index(1));
        ctx.input.keys.push(Key::Undo);
        ctx.frame(&mut surface, &mut app);
        assert_eq!(app.text, "let greeting = ");
        ctx.input.keys.push(Key::Redo);
        ctx.frame(&mut surface, &mut app);
        assert_eq!(app.text, "let greeting = 输入");
    }
}
