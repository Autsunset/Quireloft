use crate::document_zoom::ZoomAction;
use crate::locale::tr;
use cpui::{App, Color, Context, Frame, IconName, Offscreen, Rect, Sizing, Stroke, Ui, Waker};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};

mod scene;
use scene::{Bounds, Drawing, Point, IDENTITY};

const BACKGROUND: Color = Color::hex(0x17221e);
const RASTER_MARGIN: f32 = 128.0;
const MAX_RASTER_EDGE: f32 = 8192.0;
const MAX_RASTER_PIXELS: f32 = 16_777_216.0;
pub const DEFAULT_THREADS: usize = 4;
const PARALLEL_PRIMITIVES: usize = 100_000;
const TILE_MARGIN: u32 = 3;

pub fn available_threads() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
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
        let (scene, version) = Drawing::open(path, extension)?;
        Ok(Self {
            drawing: Arc::new(scene),
            version,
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

    fn update_raster(&mut self, ui: &mut Ui<'_>, view: CadView, threads: usize) {
        let threads = if self.drawing.primitives() >= PARALLEL_PRIMITIVES {
            threads.clamp(1, available_threads())
        } else {
            1
        };
        let worker = self
            .worker
            .get_or_insert_with(|| RasterWorker::start(Arc::clone(&self.drawing), ui.waker()));
        while let Ok((completed, result)) = worker.results.try_recv() {
            if !worker
                .cancel
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &completed))
            {
                continue;
            }
            worker.cancel = None;
            self.render_failed = result.is_err();
            if let Ok(raster) = result {
                self.raster = Some(raster);
                self.revision = self.revision.wrapping_add(1);
            }
            ui.request_repaint();
        }
        if self
            .raster
            .as_ref()
            .is_some_and(|raster| raster.covers(view))
        {
            worker.cancel();
            self.requested = None;
            self.render_failed = false;
        } else if worker.threads != threads
            || (self.requested != Some(view)
                && !self
                    .requested
                    .is_some_and(|pending| worker.cancel.is_some() && pending.covers(view)))
        {
            self.render_failed = !worker.request(view, threads);
            self.requested = Some(view);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_dpi_drawing_keeps_the_display_resolution_up_to_4k() {
        for (size, dpi) in [
            ((3840.0, 2160.0), 1.0),
            ((2560.0, 1440.0), 1.5),
            ((1920.0, 1080.0), 2.0),
        ] {
            let view = CadView {
                size,
                origin: (0.0, 0.0),
                scale: 1.0,
                dpi,
            };
            let (width, height, raster_dpi) = view.raster_size();
            assert_eq!(raster_dpi, dpi);
            assert!((width * raster_dpi) * (height * raster_dpi) <= MAX_RASTER_PIXELS);
        }
    }

    #[test]
    fn a_pending_raster_covers_small_pans_but_not_a_different_zoom_or_dpi() {
        let view = CadView {
            size: (1000.0, 700.0),
            origin: (500.0, 350.0),
            scale: 1.5,
            dpi: 2.0,
        };
        assert!(view.covers(CadView {
            origin: (550.0, 345.0),
            ..view
        }));
        assert!(!view.covers(CadView {
            origin: (650.0, 350.0),
            ..view
        }));
        assert!(!view.covers(CadView { scale: 2.0, ..view }));
        assert!(!view.covers(CadView { dpi: 1.0, ..view }));
    }
}

impl CadDocument {
    pub fn zoom_level(&self) -> f32 {
        self.zoom
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, tag: u32, zoom: Option<ZoomAction>, threads: usize) {
        use crate::theme::icon_action;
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
            if self.raster.is_none()
                || self.render_failed
                || self
                    .worker
                    .as_ref()
                    .is_some_and(|worker| worker.cancel.is_some())
            {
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
        if let Some(view) = self.view(rect, ui.scale_factor()) {
            self.update_raster(ui, view, threads);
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

impl CadView {
    fn raster_size(self) -> (f32, f32, f32) {
        let width = self.size.0 + 2.0 * RASTER_MARGIN;
        let height = self.size.1 + 2.0 * RASTER_MARGIN;
        let dpi = self
            .dpi
            .min(MAX_RASTER_EDGE / width.max(height))
            .min((MAX_RASTER_PIXELS / width / height).sqrt());
        (width, height, dpi)
    }

    fn covers(self, view: Self) -> bool {
        let (width, height, dpi) = self.raster_size();
        let (x, y) = (
            view.origin.0 - self.origin.0 - RASTER_MARGIN,
            view.origin.1 - self.origin.1 - RASTER_MARGIN,
        );
        let padding = RASTER_MARGIN / 4.0;
        self.dpi == view.dpi
            && self.scale == view.scale
            && dpi >= view.raster_size().2
            && x <= -padding
            && y <= -padding
            && x + width >= view.size.0 + padding
            && y + height >= view.size.1 + padding
    }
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
        self.view.covers(view)
    }
}

type RasterResult = Result<Raster, cpui::Error>;

struct RasterRequest {
    view: CadView,
    threads: usize,
    cancel: Arc<AtomicBool>,
}

struct RasterWorker {
    requests: mpsc::Sender<RasterRequest>,
    results: mpsc::Receiver<(Arc<AtomicBool>, RasterResult)>,
    cancel: Option<Arc<AtomicBool>>,
    threads: usize,
}

impl RasterWorker {
    fn start(drawing: Arc<Drawing>, wake: Waker) -> Self {
        let (requests, views) = mpsc::channel::<RasterRequest>();
        let (send, results) = mpsc::channel();
        std::thread::spawn(move || {
            let mut painter = CadPaint::new(drawing, Arc::new(AtomicBool::new(false)));
            let mut context = CadPaint::context();
            let mut target = None;
            while let Ok(RasterRequest {
                view,
                threads,
                cancel,
            }) = views.recv()
            {
                if cancel.load(Ordering::Relaxed) {
                    continue;
                }
                painter.stop = Arc::clone(&cancel);
                let result = if threads == 1 {
                    painter.render(view, &mut context, &mut target)
                } else {
                    // Spare cores render different regions without sharing a
                    // renderer or changing the order of overlapping geometry.
                    target = None;
                    painter.render_parallel(view, threads)
                };
                if painter.stop.load(Ordering::Relaxed) {
                    continue;
                }
                if send.send((cancel, result)).is_err() {
                    break;
                }
                wake.wake();
            }
        });
        Self {
            requests,
            results,
            cancel: None,
            threads: 1,
        }
    }

    fn request(&mut self, view: CadView, threads: usize) -> bool {
        self.cancel();
        self.threads = threads;
        let cancel = Arc::new(AtomicBool::new(false));
        let request = RasterRequest {
            view,
            threads,
            cancel: Arc::clone(&cancel),
        };
        if self.requests.send(request).is_err() {
            return false;
        }
        self.cancel = Some(cancel);
        true
    }

    fn cancel(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for RasterWorker {
    fn drop(&mut self) {
        self.cancel();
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
    fn new(drawing: Arc<Drawing>, stop: Arc<AtomicBool>) -> Self {
        Self {
            drawing,
            stop,
            origin: (0.0, 0.0),
            scale: 1.0,
            scratch: Vec::new(),
            strokes: Vec::new(),
        }
    }

    fn render_parallel(&self, view: CadView, threads: usize) -> RasterResult {
        let (w, h, dpi) = view.raster_size();
        let (width, height) = ((w * dpi) as u32, (h * dpi) as u32);
        let rows = (threads as u32).min(height.max(1));
        let stride = width as usize * 4;
        let mut pixels = vec![0; stride * height as usize];
        std::thread::scope(|scope| {
            let mut tasks = Vec::new();
            let mut bands = pixels.as_mut_slice();
            for row in 0..rows {
                let top = height * row / rows;
                let bottom = height * (row + 1) / rows;
                let (band, rest) = bands.split_at_mut((bottom - top) as usize * stride);
                bands = rest;
                tasks.push(
                    scope.spawn(move || self.render_band(view, dpi, width, height, top, band)),
                );
            }
            for task in tasks {
                task.join().unwrap()?;
            }
            Ok::<(), cpui::Error>(())
        })?;
        Ok(Raster {
            view,
            dpi,
            width,
            height,
            pixels,
        })
    }

    fn render_band(
        &self,
        view: CadView,
        dpi: f32,
        width: u32,
        height: u32,
        top: u32,
        pixels: &mut [u8],
    ) -> Result<(), cpui::Error> {
        if self.stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let stride = width as usize * 4;
        let rows = pixels.len() / stride;
        let first = top.saturating_sub(TILE_MARGIN);
        let end = (top + rows as u32 + TILE_MARGIN).min(height);
        // Offscreen truncates physical sizes. The extra fraction ensures the
        // requested number of pixels also survives fractional display scales.
        let mut target = Self::target(
            (width as f32 + 0.25) / dpi,
            ((end - first) as f32 + 0.25) / dpi,
            dpi,
        )?;
        let mut painter = Self::new(Arc::clone(&self.drawing), Arc::clone(&self.stop));
        painter.origin = (
            view.origin.0 + RASTER_MARGIN,
            view.origin.1 + RASTER_MARGIN - first as f32 / dpi,
        );
        painter.scale = view.scale;
        let mut context = Self::context();
        context.frame(&mut target, &mut painter);
        if self.stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let image = target.snapshot();
        let start = (top - first) as usize * width as usize;
        let source = &image.pixels[start..start + rows * width as usize];
        for (dest, pixel) in pixels.chunks_exact_mut(4).zip(source) {
            dest.copy_from_slice(&Self::rgba(pixel));
        }
        Ok(())
    }

    fn context() -> Context {
        let mut context = Context::new(cpui::Theme::dark());
        context.set_text_antialias(cpui::TextAntialias::Grayscale);
        context
    }

    fn target(w: f32, h: f32, dpi: f32) -> Result<Offscreen, cpui::Error> {
        static FONTS: OnceLock<cpui::FontSet> = OnceLock::new();
        // The view is already split across workers; do not spawn helpers
        // inside every tile.
        Ok(
            Offscreen::with_fonts(w, h, dpi, FONTS.get_or_init(crate::theme::fonts))?
                .with_threads(1),
        )
    }

    fn rgba(pixel: &u32) -> [u8; 4] {
        [(*pixel >> 16) as u8, (*pixel >> 8) as u8, *pixel as u8, 255]
    }

    fn render(
        &mut self,
        view: CadView,
        context: &mut Context,
        target: &mut Option<((f32, f32, f32), Offscreen)>,
    ) -> RasterResult {
        let (w, h, dpi) = view.raster_size();
        let key = (w, h, dpi);
        if target.as_ref().is_none_or(|(size, _)| *size != key) {
            *target = Some((key, Self::target(w, h, dpi)?));
        }
        let (_, target) = target.as_mut().unwrap();
        self.origin = (view.origin.0 + RASTER_MARGIN, view.origin.1 + RASTER_MARGIN);
        self.scale = view.scale;
        target.invalidate();
        context.frame(target, self);
        let image = target.snapshot();
        let pixels = if self.stop.load(Ordering::Relaxed) {
            Vec::new()
        } else {
            image.pixels.iter().flat_map(Self::rgba).collect()
        };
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
        let mut view = scene::Paint {
            frame,
            clip: rect,
            visible,
            project,
            scale,
            stop: &self.stop,
            scratch: &mut self.scratch,
            strokes: &mut self.strokes,
        };
        self.drawing.paint_block(0, IDENTITY, &mut view);
    }
}
