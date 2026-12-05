use cpui::{Color, Font, FontSystem, Painter, Rect, TextDirection};
use std::ops::Range;
use unicode_linebreak::{linebreaks, BreakOpportunity};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub id: usize,
    pub byte: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Position,
    pub head: Position,
}

impl Selection {
    pub fn caret(position: Position) -> Self {
        Self {
            anchor: position,
            head: position,
        }
    }
}

pub struct Run<'a> {
    pub text: &'a str,
    pub position: Option<Position>,
    pub font: Font,
    pub color: Color,
    pub underline: bool,
    pub strike: bool,
}

#[derive(Clone, Copy, Default)]
pub enum Alignment {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

impl Alignment {
    pub fn from_word(value: Option<&str>) -> Self {
        match value {
            Some("center") => Self::Center,
            Some("right" | "end") => Self::Right,
            Some("both") => Self::Justify,
            _ => Self::Left,
        }
    }
}

struct Piece<'a> {
    run: &'a Run<'a>,
    bytes: Range<usize>,
    x: f32,
    width: f32,
    ascent: f32,
}

struct Line<'a> {
    pieces: Vec<Piece<'a>>,
    top: f32,
    height: f32,
    baseline: f32,
}

pub struct Paragraph<'a> {
    lines: Vec<Line<'a>>,
    pub height: f32,
}

#[derive(Default)]
pub struct Page {
    pub lines: Vec<HitLine>,
}

pub struct HitLine {
    rect: Rect,
    pieces: Vec<HitPiece>,
}

struct HitPiece {
    bounds: Rect,
    position: Position,
    font: Font,
    text: String,
}

impl<'a> Paragraph<'a> {
    pub fn new(fonts: &FontSystem, runs: &'a [Run<'a>], width: f32, align: Alignment) -> Self {
        let mut text = String::new();
        let mut spans = Vec::with_capacity(runs.len());
        for run in runs {
            let start = text.len();
            text.push_str(run.text);
            spans.push(start..text.len());
        }
        let mut widths = vec![0.0; text.len() + 1];
        for (run, span) in runs.iter().zip(&spans) {
            let mut offset = span.start;
            for piece in run.text.split_inclusive(['\n', '\t']) {
                let plain = piece.trim_end_matches(['\t', '\n']);
                fonts.clusters(run.font, plain, TextDirection::Ltr, |cluster| {
                    widths[offset + cluster.range.end] += cluster.width;
                });
                offset += piece.len();
                if piece.ends_with('\t') {
                    widths[offset] = fonts.measure(run.font, "    ");
                }
            }
        }
        let mut breaks = linebreaks(&text).peekable();
        let mut ranges = Vec::new();
        let (mut start, mut measured, mut last_break, mut width_at_break) = (0, 0.0, 0, 0.0);
        for (index, cluster) in text.grapheme_indices(true) {
            let end = index + cluster.len();
            if measured + widths[end] > width && index > start {
                let at = if last_break > start {
                    last_break
                } else {
                    index
                };
                ranges.push(start..at);
                start = at;
                measured = if at == index {
                    0.0
                } else {
                    measured - width_at_break
                };
            }
            measured += widths[end];
            while let Some((at, kind)) = breaks.next_if(|&(at, _)| at <= end) {
                if kind == BreakOpportunity::Mandatory && cluster.ends_with('\n') {
                    ranges.push(start..at);
                    start = at;
                    measured = 0.0;
                }
                last_break = at;
                width_at_break = measured;
            }
        }
        ranges.push(start..text.len());

        let mut lines = Vec::new();
        let mut top = 0.0;
        let fallback = fonts.metrics(runs.first().map_or(Font::ui(14.67), |run| run.font));
        let mut first_span = 0;
        let count = ranges.len();
        for (index, range) in ranges.into_iter().enumerate() {
            let justify = matches!(align, Alignment::Justify)
                && index + 1 < count
                && !text[range.clone()].ends_with('\n');
            let mut pieces = Vec::new();
            let mut line_width = 0.0;
            let (mut ascent, mut descent) = (0_f32, 0_f32);
            while spans
                .get(first_span)
                .is_some_and(|span| span.end < range.start)
            {
                first_span += 1;
            }
            for (run, span) in runs[first_span..].iter().zip(&spans[first_span..]) {
                if span.start > range.end {
                    break;
                }
                // Empty runs are valid caret stops. At the end of a hard break the caret
                // belongs to the next line, even when that line currently has no glyphs.
                let from = range.start.max(span.start);
                let to = range.end.min(span.end);
                let empty = from == to
                    && run.position.is_some()
                    && (span.is_empty() || (range.is_empty() && from == range.start));
                if from >= to && !empty {
                    continue;
                }
                let begin = from - span.start;
                let end = to - span.start;
                let metrics = fonts.metrics(run.font);
                ascent = ascent.max(metrics.ascent);
                descent = descent.max(metrics.descent);
                let mut offset = begin;
                for chunk in run.text[begin..end]
                    .split_inclusive(['\n', '\t'])
                    .chain(empty.then_some(""))
                {
                    let plain = chunk.trim_end_matches(['\n', '\t']);
                    let visible_end = offset + plain.len();
                    let words: Vec<&str> = if justify && plain.contains(' ') {
                        plain
                            .split_inclusive(' ')
                            .flat_map(|word| {
                                if let Some(word) = word.strip_suffix(' ') {
                                    [word, " "]
                                } else {
                                    [word, ""]
                                }
                            })
                            .filter(|word| !word.is_empty())
                            .collect()
                    } else {
                        vec![plain]
                    };
                    let mut start = offset;
                    for word in words {
                        if word.is_empty() && !chunk.is_empty() {
                            continue;
                        }
                        let width = fonts.measure(run.font, word);
                        let end = start + word.len();
                        pieces.push(Piece {
                            run,
                            bytes: start..end,
                            x: line_width,
                            width,
                            ascent: metrics.ascent,
                        });
                        line_width += width;
                        start = end;
                    }
                    offset += chunk.len();
                    if visible_end < offset {
                        let width = if chunk.ends_with('\t') {
                            fonts.measure(run.font, "    ")
                        } else {
                            0.0
                        };
                        pieces.push(Piece {
                            run,
                            bytes: visible_end..offset,
                            x: line_width,
                            width,
                            ascent: metrics.ascent,
                        });
                        line_width += width;
                    }
                }
            }
            if pieces.is_empty() {
                (ascent, descent) = (fallback.ascent, fallback.descent);
            }
            let leading = ((ascent + descent) * 0.24).max(2.0);
            let height = ascent + descent + leading;
            let extra = (width - line_width).max(0.0);
            let mut shift = match align {
                Alignment::Center => extra * 0.5,
                Alignment::Right => extra,
                _ => 0.0,
            };
            let stretchable = |piece: &Piece<'_>| {
                piece.bytes.len() == 1
                    && piece.run.text.as_bytes().get(piece.bytes.start) == Some(&b' ')
            };
            let spaces = if justify {
                pieces
                    .iter()
                    .rev()
                    .skip_while(|piece| stretchable(piece))
                    .filter(|piece| stretchable(piece))
                    .count()
            } else {
                0
            };
            let mut remaining = spaces;
            for piece in &mut pieces {
                piece.x += shift;
                if remaining > 0 && stretchable(piece) {
                    let gap = extra / spaces as f32;
                    shift += gap;
                    piece.width += gap;
                    remaining -= 1;
                }
            }
            lines.push(Line {
                pieces,
                top,
                height,
                baseline: top + leading / 2.0 + ascent,
            });
            top += height;
        }
        Self {
            lines,
            height: top.max(1.0),
        }
    }

    pub fn hit_lines(&self, rect: Rect) -> Vec<HitLine> {
        self.lines
            .iter()
            .filter_map(|line| {
                let rect = Rect::new(rect.x, rect.y + line.top, rect.w, line.height);
                let pieces: Vec<_> = line
                    .pieces
                    .iter()
                    .filter_map(|piece| {
                        let mut position = piece.run.position?;
                        position.byte += piece.bytes.start;
                        let text = piece.run.text[piece.bytes.clone()].to_owned();
                        Some(HitPiece {
                            bounds: Rect::new(rect.x + piece.x, rect.y, piece.width, rect.h),
                            position,
                            font: piece.run.font,
                            text,
                        })
                    })
                    .collect();
                (!pieces.is_empty()).then_some(HitLine { rect, pieces })
            })
            .collect()
    }

    pub fn paint(
        &self,
        painter: &mut Painter<'_>,
        fonts: &FontSystem,
        mut selected: impl FnMut(Position, Range<usize>) -> Option<Range<usize>>,
        mark: Option<Range<usize>>,
    ) {
        let selection_color = painter.theme().accent.alpha(0.25);
        let mut offset = 0;
        for line in &self.lines {
            for piece in &line.pieces {
                let text = &piece.run.text[piece.bytes.clone()];
                let region = offset..offset + text.len();
                offset = region.end;
                let search = mark
                    .as_ref()
                    .and_then(|mark| intersect(mark, &region))
                    .map(|range| range.start - region.start..range.end - region.start);
                let selection = piece
                    .run
                    .position
                    .and_then(|position| selected(position, piece.bytes.clone()))
                    .map(|range| range.start - piece.bytes.start..range.end - piece.bytes.start);
                let mut highlight = |range: Range<usize>, color| {
                    if matches!(text, "\t" | "\n" | " ") {
                        painter.rect(
                            Rect::new(piece.x, line.top, piece.width.max(5.0), line.height),
                            color,
                        );
                        return;
                    }
                    let mut spans = Vec::new();
                    fonts.selection_spans(
                        piece.run.font,
                        text,
                        TextDirection::Ltr,
                        range,
                        |a, b| spans.push((a, b)),
                    );
                    for (left, right) in spans {
                        painter.rect(
                            Rect::new(piece.x + left, line.top, right - left, line.height),
                            color,
                        );
                    }
                };
                if let Some(range) = search {
                    highlight(range, Color::hex(0xfde68a));
                }
                if let Some(range) = selection {
                    highlight(range, selection_color);
                }
                if !matches!(text, "\n" | "\t" | "") {
                    painter.text(
                        piece.run.font,
                        (piece.x, line.baseline - piece.ascent),
                        text,
                        piece.run.color,
                    );
                    if piece.run.underline {
                        painter.line(
                            (piece.x, line.baseline + 2.0),
                            (piece.x + piece.width, line.baseline + 2.0),
                            1.0,
                            piece.run.color,
                        );
                    }
                    if piece.run.strike {
                        let y = line.baseline - piece.ascent * 0.32;
                        painter.line(
                            (piece.x, y),
                            (piece.x + piece.width, y),
                            1.0,
                            piece.run.color,
                        );
                    }
                }
            }
        }
    }
}

pub fn intersect(a: &Range<usize>, b: &Range<usize>) -> Option<Range<usize>> {
    let from = a.start.max(b.start);
    let to = a.end.min(b.end);
    (from < to).then_some(from..to)
}

impl HitLine {
    fn nearest(&self, fonts: &FontSystem, x: f32) -> Option<Position> {
        let piece = self.pieces.iter().min_by(|a, b| {
            let distance =
                |piece: &HitPiece| (piece.bounds.x - x).max(x - piece.bounds.right()).max(0.0);
            distance(a).total_cmp(&distance(b))
        })?;
        let x = x - piece.bounds.x;
        let byte = match piece.text.as_str() {
            "\n" => 0,
            "\t" | " " => usize::from(x > piece.bounds.w * 0.5),
            text => fonts.index_at(piece.font, text, TextDirection::Ltr, x),
        };
        Some(Position {
            id: piece.position.id,
            byte: piece.position.byte + byte,
        })
    }
}

impl Page {
    pub fn hit(&self, fonts: &FontSystem, x: f32, y: f32) -> Option<Position> {
        self.lines
            .iter()
            .min_by(|a, b| {
                let distance = |line: &HitLine| {
                    let r = line.rect;
                    let dy = (r.y - y).max(y - r.bottom()).max(0.0);
                    let dx = (r.x - x).max(x - r.right()).max(0.0);
                    dx.hypot(dy)
                };
                distance(a).total_cmp(&distance(b))
            })?
            .nearest(fonts, x)
    }

    fn caret(&self, fonts: &FontSystem, position: Position) -> Option<(usize, Rect)> {
        self.lines.iter().enumerate().rev().find_map(|(row, line)| {
            line.pieces.iter().rev().find_map(|piece| {
                if position.id != piece.position.id {
                    return None;
                }
                let byte = position.byte.checked_sub(piece.position.byte)?;
                if byte > piece.text.len()
                    || !piece.text.is_char_boundary(byte)
                    || (piece.text == "\n" && byte > 0)
                {
                    return None;
                }
                let x = match piece.text.as_str() {
                    "\t" | " " if byte > 0 => piece.bounds.w,
                    "\n" | "\t" | " " => 0.0,
                    text => fonts.caret_x(piece.font, text, TextDirection::Ltr, byte),
                };
                Some((
                    row,
                    Rect::new(piece.bounds.x + x, piece.bounds.y, 1.0, piece.bounds.h),
                ))
            })
        })
    }

    pub fn vertical(
        &self,
        fonts: &FontSystem,
        position: Position,
        rows: isize,
        preferred_x: &mut Option<f32>,
    ) -> Option<Position> {
        let (row, caret) = self.caret(fonts, position)?;
        let x = *preferred_x.get_or_insert(caret.x);
        self.lines
            .get(row.checked_add_signed(rows)?)?
            .nearest(fonts, x)
    }

    pub fn edge(&self, fonts: &FontSystem, position: Position, end: bool) -> Option<Position> {
        let (row, _) = self.caret(fonts, position)?;
        let line = &self.lines[row];
        line.nearest(
            fonts,
            if end {
                line.rect.right() + 1.0
            } else {
                line.rect.x - 1.0
            },
        )
    }

    pub fn caret_rect(&self, fonts: &FontSystem, position: Position) -> Option<Rect> {
        self.caret(fonts, position).map(|(_, rect)| rect)
    }

    pub fn paint_caret(
        &self,
        painter: &mut Painter<'_>,
        fonts: &FontSystem,
        position: Position,
        collapsed: bool,
    ) {
        let response = painter.response();
        if !response.focused() {
            return;
        }
        let Some((_, caret)) = self.caret(fonts, position) else {
            return;
        };
        let bounds = response.rect();
        let (x, y) = (caret.x - bounds.x, caret.y - bounds.y);
        let font = Font::ui((caret.h / 1.45).clamp(8.0, 96.0));
        let theme = *painter.theme();
        let (preedit, cursor) = painter.ime().map_or((String::new(), None), |ime| {
            (ime.preedit().to_owned(), ime.preedit_cursor())
        });
        let mut cursor_x = x;
        if !preedit.is_empty() {
            let width = painter.measure(font, &preedit);
            let before = cursor.map_or(preedit.as_str(), |range| &preedit[..range.start]);
            cursor_x += painter.measure(font, before);
            painter.rect(Rect::new(x, y, width, caret.h), theme.surface);
            painter.text(font, (x, y + 1.0), preedit, theme.foreground);
            painter.line(
                (x, y + caret.h - 2.0),
                (x + width, y + caret.h - 2.0),
                1.0,
                theme.accent,
            );
        }
        painter.ime_caret(Rect::new(cursor_x, y, 1.0, caret.h));
        if collapsed || cursor_x != x {
            painter.rect(
                Rect::new(cursor_x, y + 2.0, 1.0, (caret.h - 4.0).max(1.0)),
                theme.accent,
            );
        }
    }
}
