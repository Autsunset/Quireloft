use crate::locale::{localized, tr};
use crate::markdown::Mode;
use crate::text_document::MAX_EDIT_BYTES;
use cpui::{Bitmap, Ui};
use resvg::{tiny_skia, usvg};
use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};

const MAX_EDGE: f32 = 4096.0;
const MAX_PIXELS: f32 = 4_194_304.0;
const MAX_EMBEDDED_PIXELS: u64 = 4_000_000;

type Rendered = Result<SvgImage, String>;

#[derive(Clone, Copy, PartialEq)]
pub struct RasterTarget {
    width: f32,
    height: f32,
    dpi: f32,
}

impl RasterTarget {
    pub fn fit(width: f32, height: f32, dpi: f32) -> Self {
        // Bucket viewport dimensions so resizing does not rasterize every intermediate pixel.
        let bucket = |value: f32| (value.max(1.0) / 16.0).ceil() * 16.0;
        Self {
            width: bucket(width),
            height: bucket(height),
            dpi: dpi.clamp(1.0, 4.0),
        }
    }
}

pub struct SvgImage {
    pub bitmap: Bitmap,
    pub size: (f32, f32),
}

impl SvgImage {
    pub fn fit(&self, width: f32, height: f32) -> (f32, f32) {
        let (w, h) = self.size;
        let scale = (width.max(1.0) / w).min(height.max(1.0) / h).min(1.0);
        (w * scale, h * scale)
    }
}

#[derive(Default)]
pub struct SvgView {
    pub mode: Mode,
    pub split_width: f32,
    revision: u64,
    frame: Option<((u64, RasterTarget), Rendered)>,
    pending: Option<((u64, RasterTarget), Receiver<Rendered>)>,
    mermaid: bool,
}

pub fn supported(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
}

impl SvgView {
    pub fn mermaid() -> Self {
        Self {
            mermaid: true,
            ..Self::default()
        }
    }

    pub fn label(&self) -> &'static str {
        if self.mermaid {
            tr("Mermaid 预览")
        } else {
            tr("SVG 预览")
        }
    }

    pub fn invalidate(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn release_preview(&mut self) -> bool {
        let released = self.frame.take().is_some();
        if self
            .pending
            .as_ref()
            .is_some_and(|((revision, _), _)| *revision == self.revision)
        {
            self.invalidate();
        }
        if let Some((_, result)) = &self.pending {
            if !matches!(result.try_recv(), Err(TryRecvError::Empty)) {
                self.pending = None;
            }
        }
        released
    }

    fn update(&mut self, ui: &Ui<'_>, source: &str, target: RasterTarget) {
        let key = (self.revision, target);
        if let Some((rendered, receiver)) = &self.pending {
            let result = match receiver.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => Err(localized!(
                    "{}任务已中断。",
                    "{} task interrupted.",
                    "{}任務已中斷。",
                    self.label()
                )),
                Err(TryRecvError::Empty) => return,
            };
            if rendered.0 == self.revision {
                self.frame = Some((*rendered, result));
            }
            self.pending = None;
        }
        if self
            .frame
            .as_ref()
            .is_some_and(|(rendered, _)| *rendered == key)
        {
            return;
        }
        let (send, receive) = mpsc::channel();
        let source = source.to_owned();
        let mermaid = self.mermaid;
        let wake = ui.waker();
        std::thread::spawn(move || {
            let render = if mermaid {
                crate::mermaid::render
            } else {
                render
            };
            if send.send(render(&source, target)).is_ok() {
                wake.wake();
            }
        });
        self.pending = Some((key, receive));
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, source: &str, zoom: f32) {
        if source.len() as u64 > MAX_EDIT_BYTES {
            self.release_preview();
            ui.column().fill().center().p(12).children(|ui| {
                ui.text(localized!(
                    "{}支持最多 2 MiB 的源码。",
                    "{} supports up to 2 MiB of source text.",
                    "{}支持最多 2 MiB 的源碼。",
                    self.label()
                ))
                .muted();
            });
            return;
        }
        let width = (ui.available_width() - 26.0).max(1.0);
        let initial_height = ui.window_size().1 - 160.0;
        let height = (ui.local("svg-height", || initial_height) - 26.0).max(1.0);
        self.update(
            ui,
            source,
            RasterTarget::fit(width, height, ui.scale_factor() * zoom),
        );
        let (_, viewport) = ui
            .column()
            .fill()
            .center()
            .p(12)
            .children_with_response(|ui| match &self.frame {
                Some((_, Ok(image))) => {
                    let (w, h) = image.fit(width, height);
                    let (w, h) = (w * zoom, h * zoom);
                    ui.scroll().both_axes().fill().children(|ui| {
                        ui.column()
                            .w((w + 2.0).max(width))
                            .min_h((h + 2.0).max(height))
                            .center()
                            .children(|ui| {
                                ui.column()
                                    .p(1)
                                    .bg(cpui::Color::hex(0xffffff))
                                    .bordered()
                                    .children(|ui| {
                                        ui.image(&image.bitmap).size(w, h).alt(self.label());
                                    });
                            });
                    });
                }
                frame => {
                    let message = if self.pending.is_some() {
                        tr("正在绘制图像…")
                    } else {
                        frame
                            .as_ref()
                            .and_then(|(_, result)| result.as_ref().err())
                            .map_or(tr("正在绘制图像…"), String::as_str)
                    };
                    ui.text(message).muted();
                }
            });
        let measured = viewport.rect().h;
        if measured > 0.0 && (measured - height - 26.0).abs() > 0.5 {
            ui.local_mut("svg-height", || measured, |height| *height = measured);
            ui.request_repaint();
        }
    }
}

fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            let fallback: &'static [u8] = &crate::theme::NOTO_SANS_SC;
            db.load_font_source(usvg::fontdb::Source::Binary(Arc::new(fallback)));
            db.load_system_fonts();
            db.set_sans_serif_family("Noto Sans SC");
            for (names, serif) in [
                (
                    &[
                        "Noto Serif CJK SC",
                        "Songti SC",
                        "SimSun",
                        "Times New Roman",
                        "DejaVu Serif",
                    ][..],
                    true,
                ),
                (
                    &["JetBrains Mono", "Consolas", "DejaVu Sans Mono"][..],
                    false,
                ),
            ] {
                let family = names
                    .iter()
                    .copied()
                    .find(|name| {
                        db.faces()
                            .any(|face| face.families.iter().any(|(family, _)| family == name))
                    })
                    .unwrap_or("Noto Sans SC");
                if serif {
                    db.set_serif_family(family);
                } else {
                    db.set_monospace_family(family);
                }
            }
            Arc::new(db)
        })
        .clone()
}

pub(crate) fn render(source: &str, target: RasterTarget) -> Rendered {
    let (pixels, size) = rasterize(source, target)?;
    let bitmap = Bitmap::from_rgba(pixels.width(), pixels.height(), pixels.take_demultiplied())
        .ok_or(tr("无法建立 SVG 预览位图。"))?;
    Ok(SvgImage { bitmap, size })
}

fn rasterize(
    source: &str,
    target: RasterTarget,
) -> Result<(tiny_skia::Pixmap, (f32, f32)), String> {
    use usvg::roxmltree;
    let xml = roxmltree::Document::parse_with_options(
        source,
        roxmltree::ParsingOptions {
            nodes_limit: 100_000,
            ..Default::default()
        },
    )
    .map_err(|error| {
        localized!(
            "无法解析 SVG · {error}",
            "Could not parse SVG · {error}",
            "無法解析 SVG · {error}"
        )
    })?;
    let image_budget = AtomicU64::new(MAX_EMBEDDED_PIXELS);
    let system_fallback = usvg::FontResolver::default_fallback_selector();
    let options = usvg::Options {
        font_resolver: usvg::FontResolver {
            select_font: usvg::FontResolver::default_font_selector(),
            select_fallback: Box::new(move |character, used, db| {
                let query = usvg::fontdb::Query {
                    families: &[usvg::fontdb::Family::SansSerif],
                    ..Default::default()
                };
                db.query(&query)
                    .filter(|id| !used.contains(id))
                    .filter(|&id| {
                        db.with_face_data(id, |bytes, index| {
                            ttf_parser::Face::parse(bytes, index)
                                .ok()
                                .and_then(|font| font.glyph_index(character))
                                .is_some()
                        })
                        .unwrap_or(false)
                    })
                    .or_else(|| system_fallback(character, used, db))
            }),
        },
        font_family: "sans-serif".into(),
        fontdb: if xml.descendants().any(|node| node.has_tag_name("text")) {
            fonts()
        } else {
            Arc::default()
        },
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, bytes, _| {
                let reader = image::ImageReader::new(Cursor::new(bytes.as_slice()))
                    .with_guessed_format()
                    .ok()?;
                let kind = reader.format()?;
                let (w, h) = reader.into_dimensions().ok()?;
                let image = match kind {
                    image::ImageFormat::Png => usvg::ImageKind::PNG(bytes),
                    image::ImageFormat::Jpeg => usvg::ImageKind::JPEG(bytes),
                    image::ImageFormat::Gif => usvg::ImageKind::GIF(bytes),
                    image::ImageFormat::WebP => usvg::ImageKind::WEBP(bytes),
                    _ => return None,
                };
                image_budget
                    .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |remaining| {
                        remaining.checked_sub(u64::from(w) * u64::from(h))
                    })
                    .ok()?;
                Some(image)
            }),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_xmltree(&xml, &options).map_err(|error| {
        localized!(
            "无法解析 SVG · {error}",
            "Could not parse SVG · {error}",
            "無法解析 SVG · {error}"
        )
    })?;
    let size = (tree.size().width(), tree.size().height());
    let (w, h) = (f64::from(size.0), f64::from(size.1));
    let logical = (f64::from(target.width) / w)
        .min(f64::from(target.height) / h)
        .min(1.0);
    let scale = (logical * f64::from(target.dpi))
        .min(f64::from(MAX_EDGE) / w.max(h))
        .min((f64::from(MAX_PIXELS) / w / h).sqrt());
    let width = (w * scale).ceil().clamp(1.0, f64::from(MAX_EDGE)) as u32;
    let height = (h * scale).ceil().clamp(1.0, f64::from(MAX_EDGE)) as u32;
    let height = height.min(MAX_PIXELS as u32 / width);
    let mut pixels = tiny_skia::Pixmap::new(width, height).ok_or(tr("无法分配 SVG 预览位图。"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale as f32, scale as f32),
        &mut pixels.as_mut(),
    );
    Ok((pixels, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_large_svg_and_preserves_transparency_and_shape_pixels() {
        let (pixels, _) = rasterize(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="8192" height="4096">
          <path fill="#ef7722" opacity=".5" d="M0 0H4096V4096H0Z"/>
        </svg>"##,
            RasterTarget::fit(2048.0, 1024.0, 1.0),
        )
        .unwrap();
        assert_eq!((pixels.width(), pixels.height()), (2048, 1024));
        let bytes = pixels.take_demultiplied();
        assert!((126..=128).contains(&bytes[3]));
        assert!(bytes[0] > 231);
        assert_eq!(bytes[2047 * 4 + 3], 0);
    }

    #[test]
    fn renders_chinese_glyphs_at_the_display_scale() {
        let source = r#"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="80">
          <text x="10" y="45" font-family="sans-serif" font-size="20">字体清晰</text>
        </svg>"#;
        let (one, size) = rasterize(source, RasterTarget::fit(160.0, 80.0, 1.0)).unwrap();
        let (two, high_dpi_size) = rasterize(source, RasterTarget::fit(160.0, 80.0, 2.0)).unwrap();
        assert_eq!(size, (160.0, 80.0));
        assert_eq!(size, high_dpi_size);
        assert_eq!(
            (two.width(), two.height()),
            (one.width() * 2, one.height() * 2)
        );
        let ink = |pixels: &tiny_skia::Pixmap| {
            pixels
                .data()
                .chunks_exact(4)
                .filter(|pixel| pixel[3] > 128)
                .count()
        };
        assert!(ink(&one) > 100);
        assert!(ink(&two) > ink(&one) * 3);
    }

    #[test]
    fn skips_external_images_and_rejects_invalid_xml() {
        let file = tempfile::NamedTempFile::with_suffix(".png").unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 255, 0, 255]))
            .save(file.path())
            .unwrap();
        let source = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><image href="{}" width="2" height="2"/></svg>"#,
            file.path().display(),
        );
        let target = RasterTarget::fit(160.0, 160.0, 1.0);
        assert!(rasterize(&source, target)
            .unwrap()
            .0
            .data()
            .iter()
            .all(|&byte| byte == 0));
        assert!(render("<svg", target).is_err());
        assert!(render(
            r#"<!DOCTYPE svg [<!ENTITY a "x">]><svg xmlns="http://www.w3.org/2000/svg">&a;</svg>"#,
            target,
        )
        .is_err());
    }
}
