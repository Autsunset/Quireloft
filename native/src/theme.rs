use cpui::{Color, Theme};
use std::path::Path;

/// Warm-paper palette matching the classic Quireloft web UI.
pub const PAPER: Color = Color::hex(0xffffff);
pub const SURFACE: Color = Color::hex(0xf6f5f4);
pub const SIDEBAR: Color = Color::hex(0xfafaf9);
pub const HOVER: Color = Color::hex(0xeeedeb);
pub const LINE: Color = Color::hex(0xe5e3df);
pub const BORDER: Color = Color::hex(0xc8c4be);
pub const INK: Color = Color::hex(0x1a1a1a);
pub const TEXT: Color = Color::hex(0x37352f);
pub const MUTED: Color = Color::hex(0x696761);
pub const ACCENT: Color = Color::hex(0x5645d4);
pub const ACCENT_HOVER: Color = Color::hex(0x4534b3);
pub const LAVENDER: Color = Color::hex(0xe6e0f5);
pub const SELECTED_ROW: Color = Color::hex(0xeee9fa);
pub const SELECTED_INK: Color = Color::hex(0x382a94);
pub const WARNING_DOT: Color = Color::hex(0xb84c05);
pub const DANGER: Color = Color::hex(0xb42318);

pub struct FormatBadge {
    pub label: String,
    pub bg: Color,
    pub fg: Color,
    pub dot: Color,
}

pub fn light() -> Theme {
    Theme {
        background: PAPER,
        foreground: TEXT,
        surface: PAPER,
        muted: SURFACE,
        muted_foreground: MUTED,
        border: LINE,
        border_strong: BORDER,
        accent: ACCENT,
        accent_hover: ACCENT_HOVER,
        accent_active: SELECTED_INK,
        accent_foreground: PAPER,
        secondary: HOVER,
        secondary_foreground: INK,
        danger: DANGER,
        danger_hover: Color::hex(0x912018),
        danger_active: Color::hex(0x7a271a),
        danger_foreground: PAPER,
        success: Color::hex(0x286447),
        success_foreground: PAPER,
        warning: WARNING_DOT,
        warning_foreground: PAPER,
        ring: ACCENT.alpha(0.28),
        shadow: Color::hex(0x191816).alpha(0.08),
        scrim: Color::hex(0x1b1917).alpha(0.26),
        tooltip: INK,
        tooltip_foreground: SIDEBAR,
        selection: ACCENT.alpha(0.16),
        radius_sm: 5.0,
        radius: 6.0,
        radius_lg: 10.0,
        control_height_sm: 26.0,
        control_height: 30.0,
        control_height_lg: 36.0,
        row_height: 30.0,
        spacing: 8.0,
        ..Theme::light()
    }
}

pub fn dark() -> Theme {
    let bg = Color::hex(0x1c1b1a);
    let surface = Color::hex(0x232220);
    let muted = Color::hex(0x2b2926);
    let border = Color::hex(0x3a3733);
    let accent = Color::hex(0x7c6ef0);
    Theme {
        background: bg,
        foreground: Color::hex(0xe8e6e1),
        surface,
        muted,
        muted_foreground: Color::hex(0xa39f96),
        border,
        border_strong: Color::hex(0x524e48),
        accent,
        accent_hover: Color::hex(0x9084f5),
        accent_active: Color::hex(0x6355d8),
        accent_foreground: PAPER,
        secondary: Color::hex(0x32302c),
        secondary_foreground: Color::hex(0xf4f3ef),
        ring: accent.alpha(0.32),
        selection: accent.alpha(0.24),
        radius_sm: 5.0,
        radius: 6.0,
        radius_lg: 10.0,
        control_height_sm: 26.0,
        control_height: 30.0,
        control_height_lg: 36.0,
        row_height: 30.0,
        spacing: 8.0,
        ..Theme::dark()
    }
}

pub fn format_badge(path: &Path, untitled: bool) -> FormatBadge {
    let ext = if untitled {
        "md".to_string()
    } else {
        path.extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("txt")
            .to_ascii_lowercase()
    };
    let label = ext.to_ascii_uppercase();
    let (bg, fg, dot) = match ext.as_str() {
        "docx" | "docm" | "dotx" | "dotm" | "doc" | "dot" | "rtf" | "odt" | "ott" | "odm"
        | "wps" | "wpt" | "pages" => (
            Color::hex(0xdcecfa),
            Color::hex(0x255579),
            Color::hex(0x255579),
        ),
        "xlsx" | "xlsm" | "xltx" | "xltm" | "xlam" | "xls" | "xlt" | "xla" | "xlsb" | "ods"
        | "ots" | "et" | "ett" | "csv" | "tsv" | "tab" | "numbers" => (
            Color::hex(0xd9f3e1),
            Color::hex(0x286447),
            Color::hex(0x286447),
        ),
        "pdf" | "ofd" | "xps" | "oxps" | "epub" => (
            Color::hex(0xfde0ec),
            Color::hex(0x883a52),
            Color::hex(0x883a52),
        ),
        "dwg" | "dxf" => (
            Color::hex(0xdaf2f2),
            Color::hex(0x1f5f66),
            Color::hex(0x1f5f66),
        ),
        "tif" | "tiff" | "btf" | "tf2" | "tf8" => (
            Color::hex(0xfbe9d2),
            Color::hex(0x8a4b10),
            Color::hex(0x8a4b10),
        ),
        "md" | "markdown" => (LAVENDER, Color::hex(0x53487c), ACCENT),
        _ => (LAVENDER, Color::hex(0x53487c), Color::hex(0x8c8881)),
    };
    FormatBadge { label, bg, fg, dot }
}
