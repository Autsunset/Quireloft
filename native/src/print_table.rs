use crate::grid::{self, Content};
use crate::print;
use crate::workbook::{Cell, Position, Range};
use cpui::{App, Color, Frame, Rect, Ui};
use quireloft_pdf::imposition::ImagePage;
use std::collections::BTreeSet;
use std::ops::RangeInclusive;

const MARGIN: f32 = 36.;

pub struct Plan {
    paper: (f32, f32),
    rows: Vec<Band>,
    columns: Vec<Band>,
    pages: Vec<(usize, usize)>,
}

impl Plan {
    pub fn new(
        range: Range,
        row_height: impl Fn(u32) -> f32,
        column_width: impl Fn(u32) -> f32,
        occupied: Option<&[Position]>,
    ) -> Self {
        let cols = range.first.1..=range.last.1;
        let width: f32 = cols.clone().map(&column_width).sum();
        let paper = if width > 595.28 - 2. * MARGIN && cols.start() != cols.end() {
            (841.89, 595.28)
        } else {
            (595.28, 841.89)
        };
        let rows = bands(
            range.first.0..=range.last.0,
            paper.1 - 2. * MARGIN,
            row_height,
        );
        let columns = bands(cols, paper.0 - 2. * MARGIN, column_width);
        let index = |bands: &[Band], cell| bands.partition_point(|band| band.first <= cell) - 1;
        let pages = match occupied {
            Some(cells) if !cells.is_empty() => cells
                .iter()
                .map(|&(row, col)| (index(&rows, row), index(&columns, col)))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            _ => (0..rows.len())
                .flat_map(|row| (0..columns.len()).map(move |col| (row, col)))
                .collect(),
        };
        Self {
            paper,
            rows,
            columns,
            pages,
        }
    }

    pub fn len(&self) -> usize {
        self.pages.len()
    }

    pub fn range(&self, page: usize) -> Range {
        let (row, col) = self.pages[page];
        Range::between(
            (self.rows[row].first, self.columns[col].first),
            (self.rows[row].last(), self.columns[col].last()),
        )
    }

    pub fn render<'a>(
        &self,
        page: usize,
        cell: impl Fn(Position) -> (Range, Option<Content<'a>>),
    ) -> Result<ImagePage, String> {
        let (r, c) = self.pages[page];
        let (rows, cols) = (&self.rows[r], &self.columns[c]);
        let mut cells = Vec::new();
        for row in rows.first..=rows.last() {
            for col in cols.first..=cols.last() {
                let (bounds, content) = cell((row, col));
                let (first_row, first_col) = bounds.first;
                if (row, col) != (first_row.max(rows.first), first_col.max(cols.first)) {
                    continue;
                }
                let (x, y) = (cols.offset(col), rows.offset(row));
                let w = cols.offset(bounds.last.1.min(cols.last()) + 1) - x;
                let h = rows.offset(bounds.last.0.min(rows.last()) + 1) - y;
                let rect = Rect::new(MARGIN + x, MARGIN + y, w, h);
                let content = match content {
                    Some(Content::Plain(value)) => Some(PaperCell::Plain(value.into_owned())),
                    Some(Content::Formatted(value)) => Some(PaperCell::Formatted(value.clone())),
                    None => None,
                };
                cells.push((rect, content));
            }
        }
        let mut app = TablePaper {
            paper: self.paper,
            cells,
        };
        print::render_page(&mut app, self.paper, 1.)
    }
}

struct Band {
    first: u32,
    offsets: Vec<f32>,
}

impl Band {
    fn last(&self) -> u32 {
        self.first + self.offsets.len() as u32 - 2
    }

    fn offset(&self, cell: u32) -> f32 {
        self.offsets[(cell - self.first) as usize]
    }
}

fn bands(indices: RangeInclusive<u32>, capacity: f32, size: impl Fn(u32) -> f32) -> Vec<Band> {
    let mut band = Band {
        first: *indices.start(),
        offsets: vec![0.],
    };
    let mut bands = Vec::new();
    for index in indices {
        let len = size(index).max(12.).min(capacity);
        let used = *band.offsets.last().unwrap();
        if used + len > capacity {
            bands.push(std::mem::replace(
                &mut band,
                Band {
                    first: index,
                    offsets: vec![0., len],
                },
            ));
        } else {
            band.offsets.push(used + len);
        }
    }
    bands.push(band);
    bands
}

enum PaperCell {
    Plain(String),
    Formatted(Cell),
}

struct TablePaper {
    paper: (f32, f32),
    cells: Vec<(Rect, Option<PaperCell>)>,
}

impl App for TablePaper {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.custom_area(0, self.paper.0, self.paper.1).opaque();
    }

    fn paint(&mut self, _: u32, frame: &mut Frame<'_>, rect: Rect) {
        frame.rect(rect, Color::hex(0xffffff));
        for (bounds, content) in &self.cells {
            let (w, h) = (bounds.w, bounds.h);
            let cell = Rect::new(rect.x + bounds.x, rect.y + bounds.y, w, h);
            let content = match content {
                Some(PaperCell::Plain(value)) => Some(Content::Plain(value.as_str().into())),
                Some(PaperCell::Formatted(value)) => {
                    if let Some(fill) = grid::color(&value.fill) {
                        frame.rect(cell, fill);
                    }
                    Some(Content::Formatted(value))
                }
                None => None,
            };
            let line = Color::hex(0xc4c8cb);
            for border in [
                Rect::new(cell.x, cell.y, w, 0.45),
                Rect::new(cell.x, cell.y, 0.45, h),
                Rect::new(cell.x, cell.bottom() - 0.45, w, 0.45),
                Rect::new(cell.right() - 0.45, cell.y, 0.45, h),
            ] {
                frame.rect(border, line);
            }
            grid::paint_content(frame, cell, content, 0.75);
        }
    }
}
