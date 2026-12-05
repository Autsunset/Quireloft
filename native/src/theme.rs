use cpui::{Color, FontKind, FontSet, FontSpec, FontStack, IconName, Options, Theme};
use std::path::Path;

pub const NOTO_SANS_SC: &[u8] = include_bytes!("../assets/fonts/NotoSansSC-Variable.ttf");

pub struct FormatBadge {
    pub label: String,
    pub bg: Color,
    pub fg: Color,
}

pub fn apply_fonts(options: Options) -> Options {
    options.fonts(fonts())
}

pub fn fonts() -> FontSet {
    let mut fonts = FontSet::default();
    fonts.cjk_language = Some("zh-cn".into());
    fonts.ui = vec![
        FontSpec::Bytes(include_bytes!("../assets/fonts/Geist.ttf")),
        FontSpec::Bytes(NOTO_SANS_SC),
    ];
    fonts.mono = vec![
        FontSpec::Bytes(include_bytes!("../assets/fonts/JetBrainsMono-Variable.ttf")),
        FontSpec::Bytes(NOTO_SANS_SC),
    ];
    for names in WORD_FONTS {
        let stack = if *names == ["Noto Sans SC"] {
            vec![FontSpec::Bytes(NOTO_SANS_SC)]
        } else {
            names
                .iter()
                .map(|name| FontSpec::Name((*name).into()))
                .collect()
        };
        fonts.add(FontStack::proportional(stack));
    }
    fonts
}

const WORD_FONTS: &[&[&str]] = &[
    &["Calibri", "Carlito"],
    &["Arial", "Liberation Sans"],
    &["宋体", "SimSun", "Songti SC", "Noto Serif CJK SC"],
    &["微软雅黑", "Microsoft YaHei"],
    &["等线", "DengXian"],
    &["Noto Sans SC"],
];

pub fn word_font(name: Option<&str>) -> FontKind {
    let Some(name) = name else {
        return FontKind::Ui;
    };
    WORD_FONTS
        .iter()
        .position(|names| names.iter().any(|family| name.eq_ignore_ascii_case(family)))
        .map_or(FontKind::Ui, |index| FontKind::Custom(index as u8))
}

pub fn file_icon(extension: &str) -> IconName {
    match extension {
        "MD" | "MARKDOWN" => IconName::FileMarkdown,
        "CSV" | "TSV" | "TAB" | "XLS" | "XLSX" | "ODS" => IconName::Table,
        "SVG" | "PNG" | "JPG" | "JPEG" | "TIFF" | "TIF" | "GIF" | "WEBP" => IconName::FileImage,
        "JSON" | "TOML" | "YAML" | "JS" | "TS" | "RS" | "PY" | "HTML" | "CSS" => IconName::FileCode,
        _ => IconName::FileText,
    }
}

pub fn light() -> Theme {
    let paper = Color::hex(0xfffefd);
    let accent = Color::hex(0x5747c7);
    Theme {
        background: paper,
        surface: paper,
        foreground: Color::hex(0x302e2b),
        muted: Color::hex(0xf4f3f1),
        muted_foreground: Color::hex(0x6b6761),
        border: Color::hex(0xe4e1dc),
        border_strong: Color::hex(0xccc7bf),
        secondary: Color::hex(0xedeae6),
        secondary_foreground: Color::hex(0x302e2b),
        accent,
        accent_hover: Color::hex(0x4a39b5),
        accent_active: Color::hex(0x3b2b99),
        accent_foreground: Color::hex(0xffffff),
        warning: Color::hex(0xb85c17),
        ring: accent.alpha(0.35),
        selection: accent.alpha(0.17),
        font_size: 14.0,
        font_size_sm: 12.5,
        font_size_heading: 22.0,
        font_size_title: 26.0,
        control_height_sm: 26.0,
        control_height: 32.0,
        row_height: 28.0,
        radius_sm: 4.0,
        radius: 6.0,
        ..Theme::light()
    }
}

pub fn dark() -> Theme {
    let accent = Color::hex(0xb5a9ff);
    Theme {
        background: Color::hex(0x1c1e24),
        surface: Color::hex(0x22242b),
        foreground: Color::hex(0xe5e4ec),
        muted: Color::hex(0x272932),
        muted_foreground: Color::hex(0xa9a8b5),
        border: Color::hex(0x353743),
        border_strong: Color::hex(0x4a4c5a),
        secondary: Color::hex(0x30323d),
        secondary_foreground: Color::hex(0xe5e4ec),
        accent,
        accent_hover: Color::hex(0xc5bbff),
        accent_active: Color::hex(0xa497ee),
        accent_foreground: Color::hex(0x25213c),
        warning: Color::hex(0xf1ad68),
        ring: accent.alpha(0.38),
        selection: accent.alpha(0.23),
        font_size: 14.0,
        font_size_sm: 12.5,
        font_size_heading: 22.0,
        font_size_title: 26.0,
        control_height_sm: 26.0,
        control_height: 32.0,
        row_height: 28.0,
        radius_sm: 4.0,
        radius: 6.0,
        ..Theme::dark()
    }
}

pub fn format_badge(path: &Path, untitled: bool, theme: &Theme) -> FormatBadge {
    let ext = if untitled {
        "md".to_string()
    } else {
        path.extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("txt")
            .to_ascii_lowercase()
    };
    let color = match ext.as_str() {
        "docx" | "docm" | "dotx" | "dotm" | "doc" | "dot" | "rtf" | "odt" | "ott" | "odm"
        | "wps" | "wpt" | "pages" => Color::hex(0x397eae),
        "xlsx" | "xlsm" | "xltx" | "xltm" | "xlam" | "xls" | "xlt" | "xla" | "xlsb" | "ods"
        | "ots" | "et" | "ett" | "csv" | "tsv" | "tab" | "numbers" => Color::hex(0x3b8a5c),
        "pdf" | "ofd" | "xps" | "oxps" | "epub" => Color::hex(0xb94b6a),
        "dwg" | "dxf" => Color::hex(0x288889),
        "tif" | "tiff" | "btf" | "tf2" | "tf8" => Color::hex(0xb57628),
        "md" | "markdown" => theme.accent,
        _ => theme.muted_foreground,
    };
    FormatBadge {
        label: ext.to_ascii_uppercase(),
        fg: theme.foreground.mix(color, 0.55),
        bg: theme.surface.mix(color, 0.15),
    }
}
