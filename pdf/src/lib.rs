use hayro::hayro_interpret::{
    font::{FontData, FontQuery},
    hayro_cmap::CidFamily,
    InterpreterSettings,
};
use hayro::hayro_syntax::{page::Page, DecryptionError, LoadPdfError, Pdf, PdfData};
use hayro::vello_cpu::{color::palette::css::WHITE, peniko::ImageAlphaType};
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use std::sync::Arc;
use wasm_bindgen::prelude::*;
mod text;

#[wasm_bindgen]
pub struct PdfDocument {
    data: PdfData,
    pdf: Option<Pdf>,
    settings: InterpreterSettings,
}

#[wasm_bindgen]
impl PdfDocument {
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: Vec<u8>) -> Self {
        let mut settings = InterpreterSettings::default();
        let standard_font = settings.font_resolver;
        let cjk: FontData =
            Arc::new(include_bytes!("../assets/DroidSansFallbackFull.ttf").as_slice());
        settings.font_resolver = Arc::new(move |query| {
            if let FontQuery::Fallback(font) = &query {
                let family = font.character_collection.as_ref().map(|c| &c.family);
                if matches!(
                    family,
                    Some(
                        CidFamily::AdobeGB1
                            | CidFamily::AdobeCNS1
                            | CidFamily::AdobeJapan1
                            | CidFamily::AdobeKorea1
                    )
                ) {
                    return Some((cjk.clone(), 0));
                }
            }
            standard_font(query)
        });
        Self {
            data: bytes.into(),
            pdf: None,
            settings,
        }
    }

    /// Zero requests a password. A positive count means the document is ready.
    pub fn open(&mut self, password: &str) -> Result<usize, String> {
        let pdf = match Pdf::new_with_password(self.data.clone(), password) {
            Ok(pdf) => pdf,
            Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected)) => return Ok(0),
            Err(LoadPdfError::Decryption(_)) => return Err("无法读取这份 PDF 的加密格式。".into()),
            Err(LoadPdfError::Invalid) => return Err("无法读取 PDF，请检查文件是否完整。".into()),
        };
        let count = pdf.pages().len();
        if count == 0 {
            return Err("这份 PDF 没有可显示的页面。".into());
        }
        self.pdf = Some(pdf);
        Ok(count)
    }

    pub fn page_size(&self, index: usize) -> Result<Vec<f32>, String> {
        let (width, height) = self.page(index)?.render_dimensions();
        Ok(vec![width, height])
    }
    pub fn text_positions(&self, index: usize) -> Result<String, String> {
        text::positions(self.page(index)?, &self.settings)
    }

    pub fn render_page(&self, index: usize, pixels_per_point: f32) -> Result<PageBitmap, String> {
        let page = self.page(index)?;
        let (width, height) = page.render_dimensions();
        if !(width.is_finite()
            && height.is_finite()
            && pixels_per_point.is_finite()
            && pixels_per_point > 0.0)
        {
            return Err("无法显示此 PDF 页面的尺寸。".into());
        }
        // Bound the current bitmap independently of the document size, zoom and display DPI.
        let scale = pixels_per_point
            .min(8192.0 / width.max(height))
            .min((4_000_000.0 / width / height).sqrt());
        let bitmap = render(
            page,
            &RenderCache::new(),
            &self.settings,
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale.max(1.0 / width),
                y_scale: scale.max(1.0 / height),
                bg_color: WHITE,
            },
        );
        Ok(PageBitmap {
            width: bitmap.width(),
            height: bitmap.height(),
            rgba: bitmap.take_rgba8(ImageAlphaType::AlphaPremultiplied),
        })
    }
}

impl PdfDocument {
    fn page(&self, index: usize) -> Result<&Page<'_>, String> {
        self.pdf
            .as_ref()
            .and_then(|pdf| pdf.pages().get(index))
            .ok_or_else(|| "PDF 页码超出范围。".into())
    }
}

#[wasm_bindgen]
pub struct PageBitmap {
    pub width: u16,
    pub height: u16,
    rgba: Vec<u8>,
}

#[wasm_bindgen]
impl PageBitmap {
    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }
}
