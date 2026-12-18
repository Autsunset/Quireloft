use crate::svg_view::{RasterTarget, SvgImage};
use cpui::{Color, Ui};
use latex_rust::{Dim, MathFont, SvgOptions};
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub type Formula = (String, bool);
type Formulas = HashMap<Formula, Option<SvgImage>>;
type Page = (u64, usize, usize, [u8; 3], RasterTarget);

#[derive(Default)]
pub struct MathView {
    page: Option<Page>,
    formulas: Formulas,
    task: Option<Receiver<(Page, Formulas)>>,
}

impl MathView {
    pub fn release(&mut self) -> bool {
        let released = !self.formulas.is_empty();
        self.formulas.clear();
        self.page = None;
        if let Some(task) = &self.task {
            if !matches!(task.try_recv(), Err(TryRecvError::Empty)) {
                self.task = None;
            }
        }
        released
    }

    pub fn prepare<'a>(
        &mut self,
        ui: &Ui<'_>,
        revision: u64,
        start: usize,
        end: usize,
        zoom: f32,
        formulas: impl Iterator<Item = &'a Formula>,
    ) {
        let Color { r, g, b, .. } = ui.theme().foreground;
        let color = [r, g, b].map(|part| (part * 255.0).round() as u8);
        let target = RasterTarget::fit(4096.0, 4096.0, (ui.scale_factor() * 0.5 * zoom).max(1.0));
        let key = (revision, start, end, color, target);
        if let Some(task) = &self.task {
            match task.try_recv() {
                Ok((key, formulas)) => {
                    self.page = Some(key);
                    self.formulas = formulas;
                }
                Err(TryRecvError::Disconnected) => self.page = Some(key),
                Err(TryRecvError::Empty) => return,
            }
            self.task = None;
        }
        if self.page == Some(key) {
            return;
        }
        self.formulas.clear();
        let formulas: Vec<_> = formulas
            .filter(|(formula, _)| formula.len() <= 2048)
            .take(160)
            .cloned()
            .collect();
        if formulas.is_empty() {
            self.page = Some(key);
            return;
        }
        let (send, receive) = mpsc::channel();
        let wake = ui.waker();
        std::thread::spawn(move || {
            let mut output = Formulas::new();
            let mut pixels = 0_u64;
            if let Ok(font) = MathFont::stix_two_math() {
                for formula in formulas {
                    output
                        .entry(formula)
                        .or_insert_with_key(|(source, display)| {
                            if pixels >= 2_000_000 {
                                return None;
                            }
                            let image = render(source, *display, color, &font, target)?;
                            let (width, height) = image.bitmap.size();
                            pixels += u64::from(width) * u64::from(height);
                            (pixels <= 2_000_000).then_some(image)
                        });
                }
            }
            if send.send((key, output)).is_ok() {
                wake.wake();
            }
        });
        self.task = Some(receive);
    }

    pub fn show(&self, ui: &mut Ui<'_>, formula: &Formula, width: f32, zoom: f32) {
        if let Some(image) = self.formulas.get(formula).and_then(Option::as_ref) {
            let (w, h) = image.size;
            let fit = (0.5 * zoom).min(width / w);
            ui.image(&image.bitmap)
                .size(w * fit, h * fit)
                .alt(&formula.0);
        } else {
            ui.text(&formula.0)
                .mono()
                .w(width.min(440.0))
                .text_size(14.0 * zoom);
        }
    }
}

fn render(
    source: &str,
    display: bool,
    color: [u8; 3],
    font: &MathFont,
    target: RasterTarget,
) -> Option<SvgImage> {
    let options = SvgOptions {
        font_size_pt: Dim::from_i64(if display { 30 } else { 23 }),
        color: latex_rust::Color::rgb(color[0], color[1], color[2]),
        display,
    };
    let svg = latex_rust::latex_to_svg(source, font, &options).ok()?;
    crate::svg_view::render(&svg, target).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typesets_common_formulas() {
        let font = MathFont::stix_two_math().unwrap();
        let target = RasterTarget::fit(4096.0, 4096.0, 1.0);
        for source in [
            r"\frac{1}{2}",
            r"\int_0^\infty e^{-x}\,dx",
            r"\begin{bmatrix}a & b\\c & d\end{bmatrix}",
        ] {
            let bitmap = render(source, true, [23, 35, 48], &font, target)
                .unwrap_or_else(|| panic!("{source}"));
            let (w, h) = bitmap.bitmap.size();
            assert!(w >= 10 && h >= 12, "{source}: {w} × {h}");
        }
    }
}
