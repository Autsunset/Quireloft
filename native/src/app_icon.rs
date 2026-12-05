use cpui::{Bitmap, FileDialog, Ui};
use image::{codecs::png::PngEncoder, ImageEncoder, ImageFormat, ImageReader, RgbaImage};
use std::fs::{self, File};
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const PANEL: &str = "app-icon";
const PICKER: &str = "app-icon-file";
const PREFERENCE: &str = "app-icon.png";
const EDGE: u32 = 256;
const MAX_IMPORT_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ICON_BYTES: u64 = 512 * 1024;
const DEFAULT: &[u8] = include_bytes!("../assets/icon.png");
const PRESETS: [(&str, &[u8]); 5] = [
    ("默认", DEFAULT),
    ("玻璃", include_bytes!("../assets/icons/glass.png")),
    ("手作", include_bytes!("../assets/icons/craft.png")),
    ("几何", include_bytes!("../assets/icons/geometric.png")),
    ("典藏", include_bytes!("../assets/icons/editorial.png")),
];

#[derive(Default)]
pub struct AppIcon {
    directory: Option<PathBuf>,
    selected: Option<Vec<u8>>,
    previews: Vec<Bitmap>,
    importing: Option<Receiver<Result<Vec<u8>, String>>>,
    changed: bool,
    status: String,
    #[cfg(windows)]
    taskbar_icon_set: bool,
}

impl AppIcon {
    pub fn load(directory: Option<PathBuf>) -> Self {
        let mut icon = Self {
            directory,
            ..Self::default()
        };
        if let Some(directory) = &icon.directory {
            match load_preference(directory) {
                Ok(selected) => icon.selected = selected,
                Err(error) => icon.status = format!("已使用默认图标。{error}"),
            }
        }
        icon
    }

    pub fn startup_bitmap(&self) -> Bitmap {
        bitmap(self.selected.as_deref().unwrap_or(DEFAULT))
    }

    pub fn toolbar(&mut self, ui: &mut Ui<'_>) {
        #[cfg(windows)]
        if !self.taskbar_icon_set {
            self.taskbar_icon_set = set_taskbar_icon();
        }
        if ui.button("应用图标").ghost().clicked() {
            if self.previews.is_empty() {
                self.previews = PRESETS.iter().map(|(_, bytes)| bitmap(bytes)).collect();
            }
            ui.open_dialog(PANEL);
        }
    }

    pub fn show(&mut self, ui: &mut Ui<'_>) -> bool {
        if let Some(path) = ui
            .file_dialog_result(PICKER)
            .and_then(|paths| paths.first())
        {
            let path = path.clone();
            let (send, receive) = mpsc::channel();
            let wake = ui.waker();
            self.importing = Some(receive);
            std::thread::spawn(move || {
                if send.send(import_icon(&path)).is_ok() {
                    wake.wake();
                }
            });
        }
        if let Some(result) = self
            .importing
            .as_ref()
            .and_then(|task| match task.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => Some(Err("图标读取任务已中断。".into())),
                Err(TryRecvError::Empty) => None,
            })
        {
            self.importing = None;
            match result {
                Ok(png) => self.apply(Some(&png)),
                Err(error) => self.status = format!("无法导入图标 · {error}"),
            }
        }
        let selected = self.selected.as_deref().unwrap_or(DEFAULT);
        let current = PRESETS.iter().position(|(_, png)| *png == selected);
        let disabled = self.directory.is_none() || self.importing.is_some();
        let mut action = None;
        ui.dialog(PANEL).title("应用图标").children(|ui| {
            ui.column().w_fill().gap(14).children(|ui| {
                ui.text(match current {
                    Some(index) => format!("当前选择：{}", PRESETS[index].0),
                    None => "当前选择：自定义图标".into(),
                });
                ui.grid_cols(3).w_fill().gap(12).children(|ui| {
                    for (index, ((label, _), preview)) in
                        PRESETS.iter().zip(&self.previews).enumerate()
                    {
                        ui.column().items_center().gap(6).children(|ui| {
                            ui.image(preview).size(64., 64.).alt(*label);
                            let button = ui.button(*label).w(100).disabled(disabled);
                            let button = if current == Some(index) {
                                button.primary()
                            } else {
                                button.outline()
                            };
                            if button.clicked() {
                                action = Some(Action::Preset(index));
                            }
                        });
                    }
                });
                if self.importing.is_some() {
                    ui.text("正在读取图标…").text_sm().muted();
                } else if self.directory.is_none() {
                    ui.text("无法访问本机设置目录。").text_sm().muted();
                } else if !self.status.is_empty() {
                    ui.text(&self.status).text_sm().muted();
                } else if self.changed {
                    ui.text("已保存，重启后生效。").text_sm().muted();
                }
                ui.row().w_fill().gap(8).children(|ui| {
                    if ui
                        .button("导入 PNG / ICO…")
                        .outline()
                        .disabled(disabled)
                        .clicked()
                    {
                        action = Some(Action::Import);
                    }
                    if self.changed && ui.button("重启应用").primary().disabled(disabled).clicked()
                    {
                        action = Some(Action::Restart);
                    }
                    if ui.button("完成").ghost().clicked() {
                        action = Some(Action::Close);
                    }
                });
            });
        });
        match action {
            Some(Action::Preset(index)) => self.apply((index != 0).then_some(PRESETS[index].1)),
            Some(Action::Import) => ui.show_file_dialog(
                PICKER,
                FileDialog::open_file()
                    .title("导入应用图标")
                    .filter("PNG / ICO", &["png", "ico"]),
            ),
            Some(Action::Close) => ui.close_dialog(PANEL),
            Some(Action::Restart) => return true,
            None => {}
        }
        false
    }

    pub fn report(&mut self, message: &str) {
        self.status = message.into();
    }

    fn apply(&mut self, png: Option<&[u8]>) {
        let Some(directory) = &self.directory else {
            return;
        };
        if self.selected.as_deref() == png {
            return;
        }
        if let Err(error) = save_preference(directory, png) {
            self.status = format!("无法保存应用图标 · {error}");
            return;
        }
        self.selected = png.map(<[u8]>::to_vec);
        self.changed = true;
        self.status = match sync_launcher(png.unwrap_or(DEFAULT)) {
            Ok(()) => String::new(),
            Err(error) => format!("图标已保存。更新桌面入口失败 · {error}"),
        };
    }
}

enum Action {
    Preset(usize),
    Import,
    Close,
    Restart,
}

fn bitmap(bytes: &[u8]) -> Bitmap {
    let icon = decode(bytes, EDGE).expect("application icon data was validated");
    Bitmap::from_rgba(icon.width(), icon.height(), icon.into_raw())
        .expect("the application icon has valid RGBA dimensions")
}

fn read_limited(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "请选择普通图像文件。",
        ));
    }
    let mut data = Vec::new();
    file.take(max + 1).read_to_end(&mut data)?;
    if data.len() as u64 > max {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "图像文件过大。"));
    }
    Ok(data)
}

fn decode(bytes: &[u8], max_edge: u32) -> Result<RgbaImage, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    if !matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Ico)) {
        return Err("请选择 PNG 或 ICO 图标。".into());
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_edge);
    limits.max_image_height = Some(max_edge);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    reader
        .decode()
        .map(|image| image.into_rgba8())
        .map_err(|error| error.to_string())
}

fn import_icon(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = read_limited(path, MAX_IMPORT_BYTES).map_err(|error| error.to_string())?;
    let source = decode(&bytes, 4096)?;
    if !source.pixels().any(|pixel| pixel[3] != 0) {
        return Err("图标是全透明的。".into());
    }
    let scaled = image::DynamicImage::ImageRgba8(source)
        .resize(EDGE, EDGE, image::imageops::FilterType::Lanczos3)
        .into_rgba8();
    let mut icon = RgbaImage::new(EDGE, EDGE);
    image::imageops::replace(
        &mut icon,
        &scaled,
        i64::from((EDGE - scaled.width()) / 2),
        i64::from((EDGE - scaled.height()) / 2),
    );
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(icon.as_raw(), EDGE, EDGE, image::ExtendedColorType::Rgba8)
        .map_err(|error| error.to_string())?;
    Ok(png)
}

fn load_preference(directory: &Path) -> Result<Option<Vec<u8>>, String> {
    let bytes = match read_limited(&directory.join(PREFERENCE), MAX_ICON_BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || decode(&bytes, EDGE)?.dimensions() != (EDGE, EDGE)
    {
        return Err("已保存的图标无法读取。".into());
    }
    Ok(Some(bytes))
}

fn save_preference(directory: &Path, png: Option<&[u8]>) -> io::Result<()> {
    let path = directory.join(PREFERENCE);
    match png {
        Some(png) => write_icon(&path, png),
        None => match fs::remove_file(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        },
    }
}

fn write_icon(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let directory = path.parent().expect("icon path has a parent");
    fs::create_dir_all(directory)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn sync_launcher(png: &[u8]) -> io::Result<()> {
    const APP_ID: &str = "app.quireloft.Native";
    let Some(data) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::home_dir().map(|path| path.join(".local/share")))
    else {
        return Ok(());
    };
    if data
        .join("applications")
        .join(format!("{APP_ID}.desktop"))
        .is_file()
    {
        write_icon(
            &data
                .join("icons/hicolor/256x256/apps")
                .join(format!("{APP_ID}.png")),
            png,
        )?;
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn sync_launcher(_png: &[u8]) -> io::Result<()> {
    Ok(())
}

#[cfg(windows)]
fn set_taskbar_icon() -> bool {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumThreadWindows, GetWindowTextW, SendMessageW, ICON_BIG, ICON_SMALL, WM_GETICON,
        WM_SETICON,
    };

    unsafe extern "system" fn find_main(window: HWND, result: LPARAM) -> i32 {
        let mut title = [0; 64];
        let length = unsafe { GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32) };
        if !title[..length.max(0) as usize]
            .iter()
            .copied()
            .eq(crate::WINDOW_TITLE.encode_utf16())
        {
            return 1;
        }
        // EnumThreadWindows calls this function synchronously with the pointer below.
        unsafe { *(result as *mut HWND) = window };
        0
    }

    let mut window: HWND = null_mut();
    // CPUI owns the small icon handle for the window's lifetime. Share it with
    // the large icon slot that the Windows taskbar requests.
    unsafe {
        EnumThreadWindows(
            GetCurrentThreadId(),
            Some(find_main),
            (&mut window as *mut HWND) as LPARAM,
        );
        if window.is_null() {
            return false;
        }
        let icon = SendMessageW(window, WM_GETICON, ICON_SMALL as usize, 0);
        if icon == 0 {
            return false;
        }
        SendMessageW(window, WM_SETICON, ICON_BIG as usize, icon);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_square_and_load_after_restart() {
        let directory = tempfile::tempdir().unwrap();
        let mut seen = Vec::new();
        for (name, png) in PRESETS {
            let pixels = bitmap(png);
            assert_eq!(pixels.size(), (EDGE, EDGE));
            assert!(!seen.contains(&pixels), "duplicate icon: {name}");
            seen.push(pixels);
            save_preference(directory.path(), Some(png)).unwrap();
            let restored = AppIcon::load(Some(directory.path().to_owned()));
            assert_eq!(restored.startup_bitmap(), bitmap(png));
        }
        save_preference(directory.path(), None).unwrap();
        assert!(load_preference(directory.path()).unwrap().is_none());
        assert_eq!(
            AppIcon::load(Some(directory.path().into())).startup_bitmap(),
            bitmap(DEFAULT)
        );
    }

    #[test]
    fn imports_png_and_ico_and_keeps_aspect_ratio() {
        let directory = tempfile::tempdir().unwrap();
        let rectangle = RgbaImage::from_pixel(24, 12, image::Rgba([30, 90, 180, 255]));
        for extension in ["png", "ico"] {
            let source = directory.path().join(format!("图标.{extension}"));
            rectangle.save(&source).unwrap();
            let imported = decode(&import_icon(&source).unwrap(), EDGE).unwrap();
            assert_eq!(imported.dimensions(), (EDGE, EDGE));
            assert_eq!(imported.get_pixel(128, 0)[3], 0);
            assert_eq!(imported.get_pixel(128, 128).0, [30, 90, 180, 255]);
        }
        let invalid = directory.path().join("damaged.png");
        fs::write(&invalid, b"not an image").unwrap();
        assert!(import_icon(&invalid).is_err());
        fs::write(directory.path().join(PREFERENCE), b"damaged settings").unwrap();
        assert_eq!(
            AppIcon::load(Some(directory.path().into())).startup_bitmap(),
            bitmap(DEFAULT)
        );
    }
}
