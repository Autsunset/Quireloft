use crate::document_zoom::ZoomAction;
use crate::locale::tr;
use cpui::{
    App, Color, Context, Font, Frame, IconName, Offscreen, Rect, Sizing, Stroke, Ui, Waker,
};
use serde::Deserialize;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};

type Point = [f64; 2];
type Matrix = [f64; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
const MAX_VERTICES: usize = 1_000_000;
const BACKGROUND: Color = Color::hex(0x17221e);
const RASTER_MARGIN: f32 = 128.0;

#[derive(Deserialize)]
struct Metadata {
    version: String,
    blocks: Vec<[usize; 2]>,
    texts: Vec<String>,
}

enum Item {
    Path {
        points: Vec<Point>,
        fill: bool,
        color: Color,
    },
    Label {
        point: Point,
        height: f64,
        text: String,
        alignment: f64,
        color: Color,
    },
}

pub struct CadDocument {
    drawing: Arc<Drawing>,
    version: String,
    zoom: f32,
    pan: (f32, f32),
    drag: Option<(f32, f32)>,
    revision: u64,
    viewport: Rect,
    worker: Option<RasterWorker>,
    requested: Option<CadView>,
    raster: Option<Raster>,
    render_failed: bool,
}

impl CadDocument {
    pub fn open(path: &Path, extension: &str) -> Result<Self, String> {
        let mut drawing =
            quireloft_cad::preview_drawing(fs::read(path).map_err(|e| e.to_string())?, extension)?;
        let meta: Metadata =
            serde_json::from_str(&drawing.metadata()?).map_err(|e| e.to_string())?;
        let geometry = drawing.take_geometry();
        let mut scene = Drawing {
            items: Vec::new(),
            bounds: Bounds::empty(),
        };
        let mut remaining = MAX_VERTICES;
        scene.add_block(0, IDENTITY, &meta, &geometry, 0, &mut remaining)?;
        if scene.items.is_empty() || !scene.bounds.valid() {
            return Err(tr("这份图纸没有可显示的二维图元。").into());
        }
        Ok(Self {
            drawing: Arc::new(scene),
            version: meta.version,
            zoom: 1.0,
            pan: (0.0, 0.0),
            drag: None,
            revision: 0,
            viewport: Rect::default(),
            worker: None,
            requested: None,
            raster: None,
            render_failed: false,
        })
    }

    fn view(&self, rect: Rect, dpi: f32) -> Option<CadView> {
        let Bounds([left, bottom, right, top]) = self.drawing.bounds;
        let scale = (f64::from((rect.w - 48.0).max(1.0)) / (right - left).max(f64::EPSILON))
            .min(f64::from((rect.h - 48.0).max(1.0)) / (top - bottom).max(f64::EPSILON))
            * f64::from(self.zoom);
        if rect.w <= 0.0 || rect.h <= 0.0 || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        Some(CadView {
            size: (rect.w, rect.h),
            origin: (rect.w / 2.0 + self.pan.0, rect.h / 2.0 + self.pan.1),
            scale,
            dpi,
        })
    }

    fn update_raster(&mut self, ui: &mut Ui<'_>, view: CadView) {
        let worker = self
            .worker
            .get_or_insert_with(|| RasterWorker::start(Arc::clone(&self.drawing), ui.waker()));
        match worker.results.try_recv() {
            Ok(raster) => {
                worker.busy = false;
                self.render_failed = raster.is_err();
                if let Ok(raster) = raster {
                    self.raster = Some(raster);
                    self.revision = self.revision.wrapping_add(1);
                }
                ui.request_repaint();
            }
            Err(mpsc::TryRecvError::Disconnected) => return,
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if !worker.busy
            && self.requested != Some(view)
            && self
                .raster
                .as_ref()
                .is_none_or(|raster| !raster.covers(view))
            && worker.requests.send(view).is_ok()
        {
            self.requested = Some(view);
            worker.busy = true;
        }
    }

    pub fn release_hidden(&mut self) {
        self.raster = None;
        self.requested = None;
        self.worker = None;
        self.drag = None;
        self.render_failed = false;
    }
}

struct Drawing {
    items: Vec<(Bounds, Item)>,
    bounds: Bounds,
}

#[derive(Clone, Copy)]
struct Bounds([f64; 4]);

impl Bounds {
    fn empty() -> Self {
        Self([
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ])
    }

    fn include(&mut self, p: Point) {
        if p.iter().all(|n| n.is_finite()) {
            let [x, y, right, top] = &mut self.0;
            *x = x.min(p[0]);
            *y = y.min(p[1]);
            *right = right.max(p[0]);
            *top = top.max(p[1]);
        }
    }

    fn valid(self) -> bool {
        self.0.iter().all(|n| n.is_finite())
    }

    fn intersects(self, other: Self) -> bool {
        let [left, bottom, right, top] = self.0;
        let [x, y, b, t] = other.0;
        left <= b && right >= x && bottom <= t && top >= y
    }
}

impl Drawing {
    fn add_block(
        &mut self,
        block: usize,
        transform: Matrix,
        meta: &Metadata,
        data: &[f64],
        depth: usize,
        remaining: &mut usize,
    ) -> Result<(), String> {
        let invalid = || tr("CAD 图元数据无效。").to_owned();
        let [from, to] = *meta.blocks.get(block).ok_or_else(invalid)?;
        let mut commands = data.get(from..to).ok_or_else(invalid)?;
        while !commands.is_empty() {
            if depth > 48 || *remaining == 0 {
                return Err(tr("图纸复杂度超过原生预览的上限。").into());
            }
            *remaining -= 1;
            let ink = drawing_ink(*commands.get(1).ok_or_else(invalid)? as u32);
            let (item, size) = match commands[0] as u32 {
                mode @ (0 | 1) => {
                    let len = *commands.get(2).ok_or_else(invalid)? as usize;
                    let size = len
                        .checked_mul(2)
                        .and_then(|len| len.checked_add(3))
                        .ok_or_else(invalid)?;
                    let points = commands.get(3..size).ok_or_else(invalid)?;
                    *remaining = remaining
                        .checked_sub(len)
                        .ok_or(tr("图纸复杂度超过原生预览的上限。"))?;
                    let points = points
                        .chunks_exact(2)
                        .map(|p| point(transform, [p[0], p[1]]))
                        .collect();
                    (
                        Item::Path {
                            points,
                            fill: mode == 1,
                            color: ink,
                        },
                        size,
                    )
                }
                2 => {
                    let [_, _, x, y, ux, uy, vx, vy, start, sweep, ..] = commands else {
                        return Err(invalid());
                    };
                    let segments = (sweep.abs() * 20.0).ceil().clamp(8.0, 128.0) as usize;
                    *remaining = remaining
                        .checked_sub(segments + 1)
                        .ok_or(tr("图纸复杂度超过原生预览的上限。"))?;
                    let points = (0..=segments)
                        .map(|i| {
                            let t = start + sweep * i as f64 / segments as f64;
                            let (s, c) = t.sin_cos();
                            point(transform, [x + ux * c + vx * s, y + uy * c + vy * s])
                        })
                        .collect();
                    (
                        Item::Path {
                            points,
                            fill: false,
                            color: ink,
                        },
                        10,
                    )
                }
                3 => {
                    let [_, _, tid, x, y, _, _, vx, vy, align, _, ..] = commands else {
                        return Err(invalid());
                    };
                    let text = meta.texts.get(*tid as usize).ok_or_else(invalid)?.clone();
                    let at = point(transform, [*x, *y]);
                    let end = point(transform, [x + vx, y + vy]);
                    let height = (end[0] - at[0]).hypot(end[1] - at[1]);
                    (
                        Item::Label {
                            point: at,
                            height,
                            text,
                            alignment: *align,
                            color: ink,
                        },
                        11,
                    )
                }
                4 => {
                    let [_, id, a, b, c, d, x, y, ..] = commands else {
                        return Err(invalid());
                    };
                    self.add_block(
                        *id as usize,
                        combine(transform, [*a, *b, *c, *d, *x, *y]),
                        meta,
                        data,
                        depth + 1,
                        remaining,
                    )?;
                    commands = &commands[8..];
                    continue;
                }
                _ => return Err(invalid()),
            };
            let mut bounds = Bounds::empty();
            match &item {
                Item::Path { points, .. } => {
                    for &point in points {
                        bounds.include(point);
                    }
                }
                Item::Label {
                    point,
                    height,
                    text,
                    alignment,
                    ..
                } => {
                    let width = height
                        * text
                            .lines()
                            .map(|line| line.chars().count())
                            .max()
                            .unwrap_or(0) as f64;
                    bounds.include([
                        point[0] - width * alignment / 2.0,
                        point[1] - height * text.lines().count() as f64,
                    ]);
                    bounds.include([
                        point[0] + width * (1.0 - alignment / 2.0),
                        point[1] + height,
                    ]);
                }
            }
            if bounds.valid() {
                let [left, bottom, right, top] = bounds.0;
                self.bounds.include([left, bottom]);
                self.bounds.include([right, top]);
                self.items.push((bounds, item));
            }
            commands = &commands[size..];
        }
        Ok(())
    }
}

impl CadDocument {
    pub fn zoom_level(&self) -> f32 {
        self.zoom
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, tag: u32, zoom: Option<ZoomAction>) {
        use crate::theme::icon_action;
        if let Some(raster) = self.view(self.viewport, ui.scale_factor()) {
            self.update_raster(ui, raster);
        }
        let before = (self.zoom, self.pan);
        ui.row().w_fill().px(9).py(4).gap(4).children(|ui| {
            if icon_action(ui, IconName::Minus, tr("缩小"), self.zoom > 0.1).clicked() {
                self.zoom = (self.zoom / 1.25).max(0.1);
            }
            if icon_action(ui, IconName::Plus, tr("放大"), self.zoom < 64.0).clicked() {
                self.zoom = (self.zoom * 1.25).min(64.0);
            }
            if icon_action(ui, IconName::Expand, tr("适合图纸"), true).clicked() {
                self.zoom = 1.0;
                self.pan = (0.0, 0.0);
            }
            ui.text(&self.version).text_sm().muted();
            if self.raster.is_none() {
                ui.text(if self.render_failed {
                    tr("无法绘制图纸。")
                } else {
                    tr("正在绘制图纸…")
                })
                .text_sm()
                .muted();
            }
        });
        let view = ui
            .custom_area(tag, Sizing::FILL, Sizing::FILL)
            .opaque()
            .revision(self.revision)
            .response();
        let rect = view.rect();
        if rect.w != self.viewport.w || rect.h != self.viewport.h {
            self.viewport = rect;
            ui.request_repaint();
        }
        if let Some(action) = zoom {
            let area = view.rect();
            let next = action.scale(self.zoom, 0.1, 64.0);
            self.pan = action.pan(
                self.pan,
                (area.x + area.w / 2.0, area.y + area.h / 2.0),
                next / self.zoom,
            );
            self.zoom = next;
        }
        ui.grab(&view);
        if view.pressed() {
            if let Some(at) = ui.pointer() {
                if let Some(last) = self.drag {
                    self.pan.0 += at.0 - last.0;
                    self.pan.1 += at.1 - last.1;
                }
                self.drag = Some(at);
            }
        } else {
            self.drag = None;
        }
        if before != (self.zoom, self.pan) {
            self.revision = self.revision.wrapping_add(1);
            ui.request_repaint();
        }
    }

    pub fn paint(&self, frame: &mut Frame<'_>, rect: Rect) {
        frame.rect(rect, BACKGROUND);
        if let (Some(view), Some(raster)) = (self.view(rect, frame.scale()), &self.raster) {
            let mut region = raster.destination(view);
            region.x += rect.x;
            region.y += rect.y;
            if raster.view.scale == view.scale && raster.dpi == view.dpi {
                frame.pixels(
                    (region.x, region.y),
                    raster.width,
                    raster.height,
                    &raster.pixels,
                    rect,
                );
            } else {
                frame.pixels_scaled(region, raster.width, raster.height, &raster.pixels, rect);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct CadView {
    size: (f32, f32),
    origin: (f32, f32),
    scale: f64,
    dpi: f32,
}

struct Raster {
    view: CadView,
    dpi: f32,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Raster {
    fn destination(&self, view: CadView) -> Rect {
        let ratio = (view.scale / self.view.scale) as f32;
        Rect::new(
            view.origin.0 - (self.view.origin.0 + RASTER_MARGIN) * ratio,
            view.origin.1 - (self.view.origin.1 + RASTER_MARGIN) * ratio,
            self.width as f32 / self.dpi * ratio,
            self.height as f32 / self.dpi * ratio,
        )
    }

    fn covers(&self, view: CadView) -> bool {
        let region = self.destination(view);
        let padding = RASTER_MARGIN / 4.0;
        self.view.dpi == view.dpi
            && self.view.scale == view.scale
            && region.x <= -padding
            && region.y <= -padding
            && region.right() >= view.size.0 + padding
            && region.bottom() >= view.size.1 + padding
    }
}

struct RasterWorker {
    requests: mpsc::Sender<CadView>,
    results: mpsc::Receiver<Result<Raster, cpui::Error>>,
    stop: Arc<AtomicBool>,
    busy: bool,
}

impl RasterWorker {
    fn start(drawing: Arc<Drawing>, wake: Waker) -> Self {
        let (requests, views) = mpsc::channel::<CadView>();
        let (send, results) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut painter = CadPaint {
                drawing,
                stop: Arc::clone(&cancel),
                origin: (0.0, 0.0),
                scale: 1.0,
                scratch: Vec::new(),
                strokes: Vec::new(),
            };
            let mut context = Context::new(cpui::Theme::dark());
            context.set_text_antialias(cpui::TextAntialias::Grayscale);
            let mut target = None;
            while let Ok(view) = views.recv() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let result = painter.render(view, &mut context, &mut target);
                if cancel.load(Ordering::Relaxed) || send.send(result).is_err() {
                    break;
                }
                wake.wake();
            }
        });
        Self {
            requests,
            results,
            stop,
            busy: false,
        }
    }
}

impl Drop for RasterWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct CadPaint {
    drawing: Arc<Drawing>,
    stop: Arc<AtomicBool>,
    origin: (f32, f32),
    scale: f64,
    scratch: Vec<(f32, f32)>,
    strokes: Vec<Stroke>,
}

impl CadPaint {
    fn render(
        &mut self,
        view: CadView,
        context: &mut Context,
        target: &mut Option<((f32, f32, f32), Offscreen)>,
    ) -> Result<Raster, cpui::Error> {
        static FONTS: OnceLock<cpui::FontSet> = OnceLock::new();
        let w = view.size.0 + 2.0 * RASTER_MARGIN;
        let h = view.size.1 + 2.0 * RASTER_MARGIN;
        let dpi = view
            .dpi
            .min(6144.0 / w.max(h))
            .min((5_000_000.0 / w / h).sqrt());
        let key = (w, h, dpi);
        if target.as_ref().is_none_or(|(size, _)| *size != key) {
            *target = Some((
                key,
                Offscreen::with_fonts(w, h, dpi, FONTS.get_or_init(crate::theme::fonts))?
                    .with_threads(1),
            ));
        }
        let (_, target) = target.as_mut().unwrap();
        self.origin = (view.origin.0 + RASTER_MARGIN, view.origin.1 + RASTER_MARGIN);
        self.scale = view.scale;
        target.invalidate();
        context.frame(target, self);
        let image = target.snapshot();
        let pixels = image
            .pixels
            .iter()
            .flat_map(|pixel| [(*pixel >> 16) as u8, (*pixel >> 8) as u8, *pixel as u8, 255])
            .collect();
        Ok(Raster {
            view,
            dpi,
            width: image.width,
            height: image.height,
            pixels,
        })
    }
}

impl App for CadPaint {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.custom_area(0, Sizing::FILL, Sizing::FILL).opaque();
    }

    fn paint(&mut self, _: u32, frame: &mut Frame<'_>, rect: Rect) {
        frame.rect(rect, BACKGROUND);
        let Bounds([left, bottom, right, top]) = self.drawing.bounds;
        let (x, y) = self.origin;
        let scale = self.scale;
        let center = (left * 0.5 + right * 0.5, bottom * 0.5 + top * 0.5);
        let project = |[px, py]: Point| {
            (
                x + ((px - center.0) * scale) as f32,
                y - ((py - center.1) * scale) as f32,
            )
        };
        let visible = Bounds([
            center.0 - f64::from(x + 2.0) / scale,
            center.1 + f64::from(y - rect.h - 2.0) / scale,
            center.0 + f64::from(rect.w + 2.0 - x) / scale,
            center.1 + f64::from(y + 2.0) / scale,
        ]);
        for (index, (bounds, item)) in self.drawing.items.iter().enumerate() {
            if index % 256 == 0 && self.stop.load(Ordering::Relaxed) {
                return;
            }
            if !bounds.intersects(visible) {
                continue;
            }
            match item {
                Item::Path {
                    points,
                    fill,
                    color,
                } => {
                    self.scratch.clear();
                    self.scratch.extend(points.iter().copied().map(project));
                    if self
                        .scratch
                        .iter()
                        .any(|p| !p.0.is_finite() || !p.1.is_finite())
                    {
                        continue;
                    }
                    if *fill {
                        frame.polygon(&self.scratch, *color, rect);
                    } else {
                        self.strokes.clear();
                        self.strokes.extend(
                            self.scratch
                                .windows(2)
                                .map(|p| Stroke::Line(p[0].0, p[0].1, p[1].0, p[1].1)),
                        );
                        frame.stroke(&self.strokes, 1.0, *color, rect);
                    }
                }
                Item::Label {
                    point,
                    height,
                    text,
                    alignment,
                    color,
                } => {
                    let size = (*height * scale) as f32;
                    let (x, y) = project(*point);
                    if size < 5.0 || !size.is_finite() {
                        continue;
                    }
                    let font = Font::ui(size.min(128.0));
                    for (index, line) in text.lines().enumerate() {
                        let w = frame.measure(font, line);
                        frame.text(
                            font,
                            (x - w * *alignment as f32 / 2.0, y + index as f32 * size),
                            line,
                            *color,
                            rect,
                        );
                    }
                }
            }
        }
    }
}

fn point([a, b, c, d, x, y]: Matrix, [px, py]: Point) -> Point {
    [a * px + c * py + x, b * px + d * py + y]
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
    Color::hex(
        (light((rgb >> 16) & 255_u32) << 16)
            | (light((rgb >> 8) & 255_u32) << 8)
            | light(rgb & 255_u32),
    )
}
