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
