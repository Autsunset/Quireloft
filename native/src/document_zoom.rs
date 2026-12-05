use cpui::{Pinch, Theme};

#[derive(Clone, Copy)]
pub enum ZoomAction {
    Pinch(Pinch),
    Reset,
}

impl ZoomAction {
    pub fn scale(self, current: f32, min: f32, max: f32) -> f32 {
        match self {
            Self::Pinch(pinch) => {
                let next = (current * pinch.factor).clamp(min, max);
                if (next - 1.0).abs() < 0.0001 {
                    1.0
                } else {
                    next
                }
            }
            Self::Reset => 1.0,
        }
    }

    pub fn pan(self, pan: (f32, f32), center: (f32, f32), ratio: f32) -> (f32, f32) {
        match self {
            Self::Pinch(pinch) => {
                let (x, y) = (pinch.center.0 - center.0, pinch.center.1 - center.1);
                (x - (x - pan.0) * ratio, y - (y - pan.1) * ratio)
            }
            Self::Reset => (0.0, 0.0),
        }
    }
}

// `Ui::with_theme` applies the user's system text scaling to the new base sizes.
pub fn text_theme(theme: Theme, zoom: f32) -> Theme {
    let base = theme.with_text_scale(1.0);
    if zoom == 1.0 {
        base
    } else {
        base.with_font_size(base.font_size * zoom)
    }
}
