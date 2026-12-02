use hayro::hayro_interpret::{
    font::{Glyph, GlyphRun},
    hayro_cmap::BfString,
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask, TransformExt,
};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{BezPath, Rect};

struct TextDevice {
    glyphs: Vec<(String, f64, f64, f64, f64)>,
    width: f64,
    height: f64,
}
impl<'a> Device<'a> for TextDevice {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let text = match glyph.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(s)) => s,
                None => "\u{fffd}".into(),
            };
            let advance = match &**glyph {
                Glyph::Outline(g) => g.advance_width(),
                Glyph::Type3(g) => g.advance_width(),
            }
            .unwrap_or(550.0);
            let transform = props.transform * glyph.transform();
            let r =
                transform.transform_rect_bbox(Rect::new(0., -170., advance.max(120.) as f64, 850.));
            let entry = (
                text,
                r.x0 / self.width,
                r.y0 / self.height,
                r.width() / self.width,
                r.height() / self.height,
            );
            if self.glyphs.last() != Some(&entry) {
                self.glyphs.push(entry)
            }
        }
    }
}
pub fn positions(page: &Page<'_>, settings: &InterpreterSettings) -> Result<String, String> {
    let (w, h) = page.render_dimensions();
    let cache = InterpreterCache::new();
    let mut ctx = Context::new(
        page.initial_transform(true).to_kurbo(),
        Rect::new(0., 0., w as f64, h as f64),
        &cache,
        page.xref(),
        settings.clone(),
    );
    let mut out = TextDevice {
        glyphs: vec![],
        width: w as f64,
        height: h as f64,
    };
    interpret_page(page, &mut ctx, &mut out);
    serde_json::to_string(&out.glyphs).map_err(|e| e.to_string())
}
