use cpui::{Color, FontSpec, Options, Theme};
use std::path::Path;

/// Notion-inspired warm, paper-calm productivity tokens.
pub const PAPER: Color = Color::hex(0xffffff);
pub const SURFACE: Color = Color::hex(0xf7f6f3);
pub const SIDEBAR: Color = Color::hex(0xf7f6f3);
pub const HOVER: Color = Color::hex(0xefefed);
pub const LINE: Color = Color::hex(0xe8e7e4);
pub const BORDER: Color = Color::hex(0xd3d1cb);
pub const INK: Color = Color::hex(0x191918);
pub const TEXT: Color = Color::hex(0x31302e);
pub const MUTED: Color = Color::hex(0x787774);
pub const ACCENT: Color = Color::hex(0x0075de);
pub const ACCENT_HOVER: Color = Color::hex(0x005fb8);
pub const ACCENT_ACTIVE: Color = Color::hex(0x004c94);
pub const SELECTED_ROW: Color = Color::hex(0xebf5fe);
pub const SELECTED_INK: Color = Color::hex(0x005fb8);
pub const WARNING_DOT: Color = Color::hex(0xd9730d);
pub const DANGER: Color = Color::hex(0xd44c47);

pub struct FormatBadge {
    pub label: String,
    pub bg: Color,
    pub fg: Color,
    pub dot: Color,
}

pub fn apply_fonts(mut options: Options) -> Options {
    for name in [
        "Inter",
        "Segoe UI Variable Text",
        "Segoe UI",
        "Microsoft YaHei UI",
        "PingFang SC",
        "Noto Sans CJK SC",
        "Source Han Sans SC",
        "WenQuanYi Micro Hei",
    ] {
        options = options.font(FontSpec::Name(name.into()));
    }
    for name in [
        "IBM Plex Mono",
        "Cascadia Mono",
        "JetBrains Mono",
        "Consolas",
        "Noto Sans Mono CJK SC",
        "Microsoft YaHei UI",
    ] {
        options = options.mono_font(FontSpec::Name(name.into()));
    }
    options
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
        accent_active: ACCENT_ACTIVE,
        accent_foreground: PAPER,
        secondary: HOVER,
        secondary_foreground: INK,
        danger: DANGER,
        danger_hover: Color::hex(0xb83c37),
        danger_active: Color::hex(0x9a2f2b),
        danger_foreground: PAPER,
        success: Color::hex(0x0f7b6c),
        success_foreground: PAPER,
        warning: WARNING_DOT,
        warning_foreground: PAPER,
        ring: ACCENT.alpha(0.28),
        shadow: Color::hex(0x0f0f0f).alpha(0.06),
        scrim: Color::hex(0x0f0f0f).alpha(0.24),
        tooltip: INK,
        tooltip_foreground: SURFACE,
        selection: ACCENT.alpha(0.16),
        font_size: 14.0,
        font_size_sm: 12.5,
        font_size_heading: 22.0,
        font_size_title: 26.0,
        radius_sm: 4.0,
        radius: 6.0,
        radius_lg: 8.0,
        control_height_sm: 26.0,
        control_height: 30.0,
        control_height_lg: 36.0,
        row_height: 28.0,
        spacing: 8.0,
        ..Theme::light()
    }
}

pub fn dark() -> Theme {
    let bg = Color::hex(0x191919);
    let surface = Color::hex(0x202020);
    let muted = Color::hex(0x262626);
    let border = Color::hex(0x333333);
    let accent = Color::hex(0x2383e2);
    Theme {
        background: bg,
        foreground: Color::hex(0xe6e6e4),
        surface,
        muted,
        muted_foreground: Color::hex(0x9b9a97),
        border,
        border_strong: Color::hex(0x474747),
        accent,
        accent_hover: Color::hex(0x3a94eb),
        accent_active: Color::hex(0x1a6ec4),
        accent_foreground: PAPER,
        secondary: Color::hex(0x2f2f2f),
        secondary_foreground: Color::hex(0xf2f2f0),
        ring: accent.alpha(0.32),
        selection: accent.alpha(0.24),
        font_size: 14.0,
        font_size_sm: 12.5,
        font_size_heading: 22.0,
        font_size_title: 26.0,
        radius_sm: 4.0,
        radius: 6.0,
        radius_lg: 8.0,
        control_height_sm: 26.0,
        control_height: 30.0,
        control_height_lg: 36.0,
        row_height: 28.0,
        spacing: 8.0,
        ..Theme::dark()
    }
}

/// Notion-style pastel database tag palette by file format.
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
            Color::hex(0xe7f3f8),
            Color::hex(0x1f6b8f),
            Color::hex(0x2e7ea6),
        ),
        "xlsx" | "xlsm" | "xltx" | "xltm" | "xlam" | "xls" | "xlt" | "xla" | "xlsb" | "ods"
        | "ots" | "et" | "ett" | "csv" | "tsv" | "tab" | "numbers" => (
            Color::hex(0xedf3ec),
            Color::hex(0x2b6e49),
            Color::hex(0x448361),
        ),
        "pdf" | "ofd" | "xps" | "oxps" | "epub" => (
            Color::hex(0xfdebeb),
            Color::hex(0xb03737),
            Color::hex(0xd44c47),
        ),
        "dwg" | "dxf" => (
            Color::hex(0xe6f4f1),
            Color::hex(0x1d6b66),
            Color::hex(0x2b8a84),
        ),
        "tif" | "tiff" | "btf" | "tf2" | "tf8" => (
            Color::hex(0xfbefdb),
            Color::hex(0x9a5412),
            Color::hex(0xd9730d),
        ),
        "md" | "markdown" => (
            Color::hex(0xf4f0f7),
            Color::hex(0x6940a5),
            Color::hex(0x9065b0),
        ),
        _ => (
            Color::hex(0xf1f1ef),
            Color::hex(0x5a5854),
            Color::hex(0x787774),
        ),
    };
    FormatBadge { label, bg, fg, dot }
}
