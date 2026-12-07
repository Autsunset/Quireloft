use crate::locale::tr;
use cpui::{Color, Font, Frame, Rect, Stroke};
use serde::Deserialize;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

type Matrix = [f64; 6];
pub(super) type Point = [f64; 2];
pub(super) const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
const MAX_DEPTH: usize = 48;

#[derive(Deserialize)]
struct Metadata {
    version: String,
    blocks: Vec<[usize; 2]>,
    texts: Vec<String>,
}

pub(super) struct Drawing {
    blocks: Vec<Block>,
    points: Vec<f64>,
    texts: Vec<String>,
    pub(super) bounds: Bounds,
}

struct Block {
    items: Vec<Item>,
    bounds: Bounds,
    depth: usize,
    primitives: usize,
}

struct Item {
    bounds: Bounds,
    shape: Shape,
}

enum Shape {
    Path {
        start: usize,
        end: usize,
        fill: bool,
        color: Color,
    },
    Curve {
        center: Point,
        u: Point,
        v: Point,
        start: f64,
        sweep: f64,
        color: Color,
    },
    Label {
        text: usize,
        at: Point,
        up: Point,
        alignment: f64,
        color: Color,
    },
    Insert {
        block: usize,
        transform: Matrix,
    },
}

#[derive(Clone, Copy)]
pub(super) struct Bounds(pub(super) [f64; 4]);

impl Bounds {
    fn empty() -> Self {
        Self([
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ])
    }

    fn include(&mut self, [x, y]: Point) {
        if x.is_finite() && y.is_finite() {
            self.0[0] = self.0[0].min(x);
            self.0[1] = self.0[1].min(y);
            self.0[2] = self.0[2].max(x);
            self.0[3] = self.0[3].max(y);
        }
    }

    fn union(&mut self, other: Self) {
        if other.valid() {
            let [x, y, right, top] = other.0;
            self.include([x, y]);
            self.include([right, top]);
        }
    }

    fn valid(self) -> bool {
        let [x, y, right, top] = self.0;
        self.0.iter().all(|n| n.is_finite()) && x <= right && y <= top
    }

    fn transformed(self, transform: Matrix) -> Self {
        if !self.valid() || transform == IDENTITY {
            return self;
        }
        let [left, bottom, right, top] = self.0;
        let mut bounds = Self::empty();
        for p in [[left, bottom], [left, top], [right, bottom], [right, top]] {
            bounds.include(point(transform, p));
        }
        bounds
    }

    fn intersects(self, other: Self) -> bool {
        let [left, bottom, right, top] = self.0;
        let [x, y, b, t] = other.0;
        left <= b && right >= x && bottom <= t && top >= y
    }
}

fn invalid() -> String {
    tr("CAD 图元数据无效。").to_owned()
}

impl Drawing {
    pub(super) fn primitives(&self) -> usize {
        self.blocks[0].primitives
    }

    pub(super) fn open(path: &Path, extension: &str) -> Result<(Self, String), String> {
        let mut drawing =
            quireloft_cad::preview_drawing(fs::read(path).map_err(|e| e.to_string())?, extension)?;
        let meta: Metadata =
            serde_json::from_str(&drawing.metadata()?).map_err(|e| e.to_string())?;
        let scene = Self::from_geometry(&meta.blocks, meta.texts, drawing.take_geometry())?;
        Ok((scene, meta.version))
    }

    fn from_geometry(
        ranges: &[[usize; 2]],
        texts: Vec<String>,
        points: Vec<f64>,
    ) -> Result<Self, String> {
        // The CAD compiler permits forward references but never emits recursive inserts.
        // Resolve each block once and keep its paths in the original geometry buffer.
        let mut blocks: Vec<_> = (0..ranges.len()).map(|_| None).collect();
        Self::load_block(0, ranges, &texts, &points, &mut blocks, 0)?;
        let bounds = blocks[0].as_ref().unwrap().bounds;
        if !bounds.valid() {
            return Err(tr("这份图纸没有可显示的二维图元。").into());
        }
        Ok(Self {
            blocks: blocks
                .into_iter()
                .map(|block| {
                    block.unwrap_or(Block {
                        items: Vec::new(),
                        bounds: Bounds::empty(),
                        depth: 0,
                        primitives: 0,
                    })
                })
                .collect(),
            points,
            texts,
            bounds,
        })
    }

    fn load_block(
        id: usize,
        ranges: &[[usize; 2]],
        texts: &[String],
        data: &[f64],
        blocks: &mut [Option<Block>],
        depth: usize,
    ) -> Result<(), String> {
        let [from, to] = *ranges.get(id).ok_or_else(invalid)?;
        if depth > MAX_DEPTH
            || blocks[id]
                .as_ref()
                .is_some_and(|block| depth + block.depth > MAX_DEPTH)
        {
            return Err(tr("图纸复杂度超过原生预览的上限。").into());
        }
        if blocks[id].is_some() {
            return Ok(());
        }
        let mut commands = data.get(from..to).ok_or_else(invalid)?;
        let mut block = Block {
            items: Vec::new(),
            bounds: Bounds::empty(),
            depth: 0,
            primitives: 0,
        };
        while let [mode, ink, ..] = commands {
            let color = drawing_ink(*ink as u32);
            let mut bounds = Bounds::empty();
            let (shape, size) = match *mode as u8 {
                mode @ (0 | 1) => {
                    let len = *commands.get(2).ok_or_else(invalid)? as usize;
                    let size = len
                        .checked_mul(2)
                        .and_then(|len| len.checked_add(3))
                        .ok_or_else(invalid)?;
                    for p in commands.get(3..size).ok_or_else(invalid)?.chunks_exact(2) {
                        bounds.include([p[0], p[1]]);
                    }
                    let end = to - commands.len() + size;
                    (
                        Shape::Path {
                            start: end - 2 * len,
                            end,
                            fill: mode == 1,
                            color,
                        },
                        size,
                    )
                }
                2 => {
                    let [_, _, x, y, ux, uy, vx, vy, start, sweep, ..] = commands else {
                        return Err(invalid());
                    };
                    bounds = curve_bounds([*x, *y], [*ux, *uy], [*vx, *vy], *start, *sweep);
                    (
                        Shape::Curve {
                            center: [*x, *y],
                            u: [*ux, *uy],
                            v: [*vx, *vy],
                            start: *start,
                            sweep: *sweep,
                            color,
                        },
                        10,
                    )
                }
                3 => {
                    let [_, _, text, x, y, _, _, vx, vy, align, _, ..] = commands else {
                        return Err(invalid());
                    };
                    let text = *text as usize;
                    let value = texts.get(text).ok_or_else(invalid)?;
                    let height = vx.hypot(*vy);
                    let width = height
                        * value
                            .lines()
                            .map(|line| line.chars().count())
                            .max()
                            .unwrap_or(0) as f64;
                    bounds.include([
                        x - width * align / 2.0,
                        y - height * value.lines().count() as f64,
                    ]);
                    bounds.include([x + width * (1.0 - align / 2.0), y + height]);
                    (
                        Shape::Label {
                            text,
                            at: [*x, *y],
                            up: [*vx, *vy],
                            alignment: *align,
                            color,
                        },
                        11,
                    )
                }
                4 => {
                    let [_, child, a, b, c, d, x, y, ..] = commands else {
                        return Err(invalid());
                    };
                    let child = *child as usize;
                    Self::load_block(child, ranges, texts, data, blocks, depth + 1)?;
                    let target = blocks[child].as_ref().unwrap();
                    let transform = [*a, *b, *c, *d, *x, *y];
                    block.depth = block.depth.max(target.depth + 1);
                    bounds = target.bounds.transformed(transform);
                    (
                        Shape::Insert {
                            block: child,
                            transform,
                        },
                        8,
                    )
                }
                _ => return Err(invalid()),
            };
            if bounds.valid() {
                let primitives = match shape {
                    Shape::Insert { block, .. } => blocks[block].as_ref().unwrap().primitives,
                    _ => 1,
                };
                block.primitives = block.primitives.saturating_add(primitives);
                block.bounds.union(bounds);
                block.items.push(Item { bounds, shape });
            }
            commands = &commands[size..];
        }
        if !commands.is_empty() {
            return Err(invalid());
        }
        blocks[id] = Some(block);
        Ok(())
    }
}

pub(super) struct Paint<'a, 'frame, F> {
    pub(super) frame: &'a mut Frame<'frame>,
    pub(super) clip: Rect,
    pub(super) visible: Bounds,
    pub(super) project: F,
    pub(super) scale: f64,
    pub(super) stop: &'a AtomicBool,
    pub(super) scratch: &'a mut Vec<(f32, f32)>,
    pub(super) strokes: &'a mut Vec<Stroke>,
}

impl Drawing {
    pub(super) fn paint_block(
        &self,
        id: usize,
        transform: Matrix,
        view: &mut Paint<'_, '_, impl Fn(Point) -> (f32, f32)>,
    ) {
        for (index, item) in self.blocks[id].items.iter().enumerate() {
            if index % 256 == 0 && view.stop.load(Ordering::Relaxed) {
                return;
            }
            if !item.bounds.transformed(transform).intersects(view.visible) {
                continue;
            }
            let project = |p| (view.project)(point(transform, p));
            match item.shape {
                Shape::Path {
                    start,
                    end,
                    fill,
                    color,
                } => {
                    view.scratch.clear();
                    view.scratch.extend(
                        self.points[start..end]
                            .chunks_exact(2)
                            .map(|p| project([p[0], p[1]])),
                    );
                    view.draw_path(fill, color);
                }
                Shape::Curve {
                    center,
                    u,
                    v,
                    start,
                    sweep,
                    color,
                } => {
                    let u = vector(transform, u);
                    let v = vector(transform, v);
                    let radius = (u[0].hypot(u[1]) + v[0].hypot(v[1]))
                        * view.scale
                        * f64::from(view.frame.scale());
                    // The chord error is at most radius * angle² / 8. Sample to a
                    // fraction of a pixel so small curves are cheap in the overview.
                    let count = (sweep.abs() * (radius / 2.0).sqrt())
                        .ceil()
                        .clamp(4.0, 128.0) as usize;
                    let center = point(transform, center);
                    view.scratch.clear();
                    view.scratch.extend((0..=count).map(|idx| {
                        (view.project)(curve_point(
                            center,
                            u,
                            v,
                            start + sweep * idx as f64 / count as f64,
                        ))
                    }));
                    view.draw_path(false, color);
                }
                Shape::Label {
                    text,
                    at,
                    up,
                    alignment,
                    color,
                } => {
                    let up = vector(transform, up);
                    let size = (up[0].hypot(up[1]) * view.scale) as f32;
                    if size < 5.0 || !size.is_finite() {
                        continue;
                    }
                    let (x, y) = project(at);
                    let font = Font::ui(size.min(128.0));
                    for (index, line) in self.texts[text].lines().enumerate() {
                        let w = view.frame.measure(font, line);
                        view.frame.text(
                            font,
                            (x - w * alignment as f32 / 2.0, y + index as f32 * size),
                            line,
                            color,
                            view.clip,
                        );
                    }
                }
                Shape::Insert {
                    block,
                    transform: insert,
                } => self.paint_block(block, combine(transform, insert), view),
            }
        }
    }
}

impl<F> Paint<'_, '_, F> {
    fn draw_path(&mut self, fill: bool, color: Color) {
        if self
            .scratch
            .iter()
            .any(|p| !p.0.is_finite() || !p.1.is_finite())
        {
            return;
        }
        if fill {
            self.frame.polygon(self.scratch, color, self.clip);
        } else {
            self.strokes.clear();
            self.strokes.extend(
                self.scratch
                    .windows(2)
                    .map(|p| Stroke::Line(p[0].0, p[0].1, p[1].0, p[1].1)),
            );
            // CAD centerlines should stay thin on high-DPI screens so nearby
            // parallel lines remain distinguishable in the overview.
            self.frame
                .stroke(self.strokes, 1.0 / self.frame.scale(), color, self.clip);
        }
    }
}

fn curve_point([x, y]: Point, [ux, uy]: Point, [vx, vy]: Point, angle: f64) -> Point {
    let (s, c) = angle.sin_cos();
    [x + ux * c + vx * s, y + uy * c + vy * s]
}

fn curve_bounds(center: Point, u: Point, v: Point, start: f64, sweep: f64) -> Bounds {
    use std::f64::consts::{PI, TAU};
    let mut bounds = Bounds::empty();
    bounds.include(curve_point(center, u, v, start));
    bounds.include(curve_point(center, u, v, start + sweep));
    for axis in 0..2 {
        let max = v[axis].atan2(u[axis]);
        for angle in [max, max + PI] {
            if ((angle - start) * sweep.signum()).rem_euclid(TAU) <= sweep.abs() {
                bounds.include(curve_point(center, u, v, angle));
            }
        }
    }
    bounds
}

fn point(transform: Matrix, p: Point) -> Point {
    let [x, y] = vector(transform, p);
    [x + transform[4], y + transform[5]]
}

fn vector([a, b, c, d, ..]: Matrix, [x, y]: Point) -> Point {
    [a * x + c * y, b * x + d * y]
}

fn combine([a, b, c, d, x, y]: Matrix, [e, f, g, h, px, py]: Matrix) -> Matrix {
    [
        a * e + c * f,
        b * e + d * f,
        a * g + c * h,
        b * g + d * h,
        a * px + c * py + x,
        b * px + d * py + y,
    ]
}

fn drawing_ink(rgb: u32) -> Color {
    let light = |channel: u32| (channel + 255) / 2;
    Color::hex((light((rgb >> 16) & 255) << 16) | (light((rgb >> 8) & 255) << 8) | light(rgb & 255))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cad_document::{CadPaint, CadView, BACKGROUND, RASTER_MARGIN};
    use std::sync::Arc;

    #[test]
    fn parallel_bands_preserve_strokes_across_boundaries_at_fractional_dpi() {
        let points = vec![0.0, 0x00ff00 as f64, 2.0, 0.0, -200.0, 0.0, 200.0];
        let drawing = Drawing::from_geometry(&[[0, points.len()]], Vec::new(), points).unwrap();
        let mut painter = CadPaint::new(Arc::new(drawing), Arc::new(AtomicBool::new(false)));
        let view = CadView {
            size: (280.0, 220.0),
            origin: (140.0, 110.0),
            scale: 1.0,
            dpi: 1.25,
        };
        let serial = painter
            .render(view, &mut CadPaint::context(), &mut None)
            .unwrap();
        let parallel = painter.render_parallel(view, 4).unwrap();
        assert_eq!(
            (parallel.width, parallel.height),
            (serial.width, serial.height)
        );
        let differing = parallel
            .pixels
            .chunks_exact(4)
            .zip(serial.pixels.chunks_exact(4))
            .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 1))
            .count();
        assert!(
            differing <= 4,
            "{differing} pixels changed across render bands"
        );
    }

    #[test]
    fn repeated_blocks_exceed_the_old_vertex_limit_and_render_at_their_insertion_points() {
        let insert = |id, x, y| [4.0, id, 1.0, 0.0, 0.0, 1.0, x, y];
        let mut data = Vec::new();
        for column in 0..100 {
            data.extend(insert(1.0, f64::from(column) * 512.0, 0.0));
        }
        let root_end = data.len();
        for row in 0..100 {
            data.extend(insert(2.0, 0.0, f64::from(row) * 512.0));
        }
        let middle_end = data.len();
        data.extend([0.0, 0x00ff00 as f64, 120.0]);
        for vertex in 0..120 {
            data.extend([f64::from(vertex), 0.0]);
        }
        let drawing = Drawing::from_geometry(
            &[
                [0, root_end],
                [root_end, middle_end],
                [middle_end, data.len()],
            ],
            Vec::new(),
            data,
        )
        .unwrap();
        assert_eq!(drawing.bounds.0, [0.0, 0.0, 50_807.0, 50_688.0]);
        let view = CadView {
            size: (180.0, 120.0),
            origin: (-25_264.5, 25_394.0),
            scale: 1.0,
            dpi: 1.0,
        };
        let mut painter = CadPaint {
            drawing: Arc::new(drawing),
            stop: Arc::new(AtomicBool::new(false)),
            origin: (0.0, 0.0),
            scale: 1.0,
            scratch: Vec::new(),
            strokes: Vec::new(),
        };
        let mut context = cpui::Context::new(cpui::Theme::dark());
        let raster = painter.render(view, &mut context, &mut None).unwrap();
        let pixel = |x, y| {
            let at = 4 * (y * raster.width as usize + x);
            &raster.pixels[at..at + 3]
        };
        let margin = RASTER_MARGIN as usize;
        let background = [
            (BACKGROUND.r * 255.0).round() as u8,
            (BACKGROUND.g * 255.0).round() as u8,
            (BACKGROUND.b * 255.0).round() as u8,
        ];
        // The view shows the last insertion and only that insertion.
        assert!((48..=51).any(|y| pixel(margin + 80, margin + y) != background));
        assert_eq!(pixel(margin + 5, margin + 50), background);
    }
}
