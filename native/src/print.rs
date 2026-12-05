use crate::pdf_source::PdfSource;
use crate::preview::Pixels;
use cpui::{App, Bitmap, Context, Offscreen, TextAntialias};
#[cfg(target_os = "linux")]
use quireloft_pdf::imposition::Paper;
use quireloft_pdf::{
    imposition::{self, ImagePage, Settings},
    PdfDocument,
};
use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

pub type Prepare = Box<dyn FnOnce() -> Result<Source, String> + Send>;

#[derive(Clone)]
pub struct Source {
    pub title: String,
    pub sheet: Option<String>,
    pub current: usize,
    pub last: usize,
    pub default_settings: Settings,
    data: Data,
}

#[derive(Clone)]
enum Data {
    File(PdfSource),
    Pages(Arc<Mutex<Pages>>),
}

struct Pages {
    render: Box<dyn FnMut(usize) -> Result<ImagePage, String> + Send>,
    recent: VecDeque<(usize, ImagePage)>,
}

impl Pages {
    fn page(&mut self, index: usize) -> Result<ImagePage, String> {
        let page = match self.recent.iter().position(|(id, _)| *id == index) {
            Some(slot) => self.recent.remove(slot).unwrap().1,
            None => (self.render)(index)?,
        };
        self.recent.push_front((index, page.clone()));
        self.recent.truncate(4);
        Ok(page)
    }
}

impl Source {
    pub fn file(source: PdfSource) -> Self {
        let title = source
            .path
            .file_name()
            .unwrap_or(source.path.as_os_str())
            .to_string_lossy()
            .into_owned();
        Self {
            title,
            sheet: None,
            current: source.current,
            last: source.last,
            default_settings: Settings::default(),
            data: Data::File(source),
        }
    }

    pub fn pages(
        title: String,
        current: usize,
        last: usize,
        settings: Settings,
        render: impl FnMut(usize) -> Result<ImagePage, String> + Send + 'static,
    ) -> Self {
        Self {
            title,
            sheet: None,
            current: current.clamp(1, last),
            last,
            default_settings: settings,
            data: Data::Pages(Arc::new(Mutex::new(Pages {
                render: Box::new(render),
                recent: VecDeque::new(),
            }))),
        }
    }

    pub fn image(title: String, bitmap: Pixels) -> Self {
        let size = (bitmap.width as f32 * 0.75, bitmap.height as f32 * 0.75);
        Self::pages(title, 1, 1, Settings::default(), move |_| {
            image_page(size, (bitmap.width, bitmap.height), &bitmap.rgba, false)
        })
    }

    fn write(
        &self,
        pages: &[usize],
        settings: &Settings,
        output: &mut impl Write,
    ) -> Result<(), String> {
        match &self.data {
            Data::File(file) => imposition::write_pdf(&file.read()?, pages, settings, output),
            Data::Pages(data) => {
                let mut data = data.lock().map_err(|_| "打印文档读取中断。")?;
                imposition::write_images(pages, settings, output, |index| data.page(index))
            }
        }
    }

    pub fn preview(
        &self,
        first: usize,
        side: &[Option<usize>],
        settings: &Settings,
        grayscale: bool,
        bounds: (u32, u32),
    ) -> Result<Bitmap, String> {
        let mut bytes = Vec::new();
        match &self.data {
            Data::File(file) => {
                imposition::write_side(&file.read()?, first, side, settings, &mut bytes)?
            }
            Data::Pages(data) => {
                let mut data = data.lock().map_err(|_| "打印文档读取中断。")?;
                imposition::write_image_side(first, side, settings, &mut bytes, |index| {
                    data.page(index)
                })?;
            }
        }
        let pdf = open_pdf(bytes)?;
        let (w, h) = pdf.page_dimensions()[0];
        let scale = (bounds.0 as f32 / w).min(bounds.1 as f32 / h);
        let bitmap = pdf.render_page(0, scale)?;
        let (width, height) = (u32::from(bitmap.width), u32::from(bitmap.height));
        let mut rgba = bitmap.into_rgba();
        if grayscale {
            for pixel in rgba.chunks_exact_mut(4) {
                let gray = luminance(pixel[0], pixel[1], pixel[2]);
                pixel[..3].fill(gray);
            }
        }
        Bitmap::from_rgba(width, height, rgba).ok_or_else(|| "无法显示打印预览。".into())
    }
}

pub struct Job {
    pub source: Source,
    pub pages: Vec<usize>,
    pub settings: Settings,
    pub grayscale: bool,
}

impl From<PdfSource> for Source {
    fn from(source: PdfSource) -> Self {
        Self::file(source)
    }
}

pub fn original_size() -> Settings {
    Settings {
        paper: imposition::Paper::Original,
        margin_mm: 0.,
        ..Settings::default()
    }
}

pub fn render_page(
    app: &mut impl App,
    points: (f32, f32),
    layout_scale: f32,
) -> Result<ImagePage, String> {
    static FONTS: OnceLock<cpui::FontSet> = OnceLock::new();
    let (w, h) = points;
    let resolution = 3.0_f32
        .min(8192. / w.max(h))
        .min((4_000_000.0 / w / h).sqrt());
    let mut target = Offscreen::with_fonts(
        w * layout_scale,
        h * layout_scale,
        resolution / layout_scale,
        FONTS.get_or_init(crate::theme::fonts),
    )
    .map_err(|error| error.to_string())?;
    let mut theme = crate::theme::light();
    theme.background = cpui::Color::hex(0xffffff);
    theme.surface = theme.background;
    theme.foreground = cpui::Color::hex(0x171717);
    let mut ctx = Context::new(theme);
    ctx.set_text_antialias(TextAntialias::Grayscale);
    // The Word table renderer measures its rows in the preceding frame.
    for _ in 0..4 {
        ctx.frame(&mut target, app);
    }
    let snapshot = target.snapshot();
    let rgb = snapshot
        .pixels
        .iter()
        .flat_map(|pixel| [(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8])
        .collect();
    ImagePage::new(points, (snapshot.width, snapshot.height), rgb)
}

fn image_page(
    points: (f32, f32),
    size: (u32, u32),
    rgba: &[u8],
    grayscale: bool,
) -> Result<ImagePage, String> {
    let rgb = rgba
        .chunks_exact(4)
        .flat_map(|pixel| {
            let alpha = u16::from(pixel[3]);
            let white = |c: u8| ((u16::from(c) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
            let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(white);
            if grayscale {
                [luminance(r, g, b); 3]
            } else {
                [r, g, b]
            }
        })
        .collect();
    ImagePage::new(points, size, rgb)
}

fn luminance(r: u8, g: u8, b: u8) -> u8 {
    ((299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) + 500) / 1000) as u8
}

fn open_pdf(bytes: Vec<u8>) -> Result<PdfDocument, String> {
    let mut pdf = PdfDocument::new(bytes);
    if pdf.open("")? == 0 {
        return Err("无法打开打印文档。".into());
    }
    Ok(pdf)
}

impl Job {
    pub fn export(self, path: &Path) -> Result<(), String> {
        crate::files::write_new_with(path, |output| {
            if self.grayscale {
                self.write_grayscale(output)
            } else {
                self.source.write(&self.pages, &self.settings, output)
            }
            .map_err(std::io::Error::other)
        })
        .map_err(|error| error.to_string())
    }

    fn write_grayscale(&self, output: &mut impl Write) -> Result<(), String> {
        let mut composed = Vec::new();
        self.source
            .write(&self.pages, &self.settings, &mut composed)?;
        let pdf = open_pdf(composed)?;
        let sizes = pdf.page_dimensions();
        let pages: Vec<_> = (0..sizes.len()).collect();
        imposition::write_images(&pages, &original_size(), output, |index| {
            let bitmap = pdf.render_page(index, 3.0)?;
            let size = (u32::from(bitmap.width), u32::from(bitmap.height));
            image_page(sizes[index], size, &bitmap.into_rgba(), true)
        })
    }
}

#[cfg(target_os = "linux")]
pub fn submit(job: Job) -> Result<bool, String> {
    use std::process::{Command, Stdio};

    let Job {
        source,
        pages,
        settings,
        grayscale,
    } = job;
    let mut file = tempfile::tempfile().map_err(|error| error.to_string())?;
    source.write(&pages, &settings, &mut file)?;
    std::io::Seek::rewind(&mut file).map_err(|error| error.to_string())?;
    let mut command = Command::new("lp");
    command
        .arg("-t")
        .arg(&source.title)
        .arg("-o")
        .arg("print-scaling=none")
        .stdin(file);
    if let Some(media) = match settings.paper {
        Paper::A4 => Some("media=A4"),
        Paper::Letter => Some("media=Letter"),
        Paper::Original => None,
    } {
        command.arg("-o").arg(media);
    }
    if grayscale {
        command.arg("-o").arg("print-color-mode=monochrome");
    }
    let output = command
        .arg("-")
        .stdout(Stdio::null())
        .output()
        .map_err(|error| format!("无法启动系统打印命令 lp · {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(true)
}

#[cfg(windows)]
mod windows {
    use super::{luminance, open_pdf, Job, Pixels};
    use std::ffi::OsStr;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::Storage::Xps::*;
    use windows_sys::Win32::UI::Controls::Dialogs::*;

    struct Printer(PRINTDLGW);

    impl Drop for Printer {
        fn drop(&mut self) {
            // PrintDlgW gives the caller ownership of these handles even on cancellation.
            unsafe {
                if !self.0.hDC.is_null() {
                    DeleteDC(self.0.hDC);
                }
                if !self.0.hDevMode.is_null() {
                    GlobalFree(self.0.hDevMode);
                }
                if !self.0.hDevNames.is_null() {
                    GlobalFree(self.0.hDevNames);
                }
            }
        }
    }

    pub fn submit(job: Job) -> Result<bool, String> {
        let Job {
            source,
            pages,
            settings,
            grayscale,
        } = job;
        let mut composed = Vec::new();
        source.write(&pages, &settings, &mut composed)?;
        let pdf = open_pdf(composed)?;
        let count = pdf.page_dimensions().len();
        let title = OsStr::new(&source.title);
        print_pages(title, 1, count.min(u16::MAX as usize), grayscale, |page| {
            let bitmap = pdf.render_page(page, 3.0)?;
            let (width, height) = (u32::from(bitmap.width), u32::from(bitmap.height));
            Ok(Pixels {
                width,
                height,
                rgba: bitmap.into_rgba().into(),
            })
        })
    }

    fn print_pages(
        title: &OsStr,
        current: usize,
        count: usize,
        grayscale: bool,
        render: impl Fn(usize) -> Result<Pixels, String>,
    ) -> Result<bool, String> {
        let mut printer = Printer(PRINTDLGW {
            lStructSize: size_of::<PRINTDLGW>() as u32,
            Flags: PD_RETURNDC
                | PD_NOSELECTION
                | PD_USEDEVMODECOPIESANDCOLLATE
                | PD_HIDEPRINTTOFILE,
            nMinPage: 1,
            nMaxPage: count as u16,
            nFromPage: current.min(count) as u16,
            nToPage: count as u16,
            nCopies: 1,
            ..Default::default()
        });
        // The dialog configures an HDC for GDI printing. All GDI calls run on this worker.
        unsafe {
            if PrintDlgW(&mut printer.0) == 0 {
                let code = CommDlgExtendedError();
                return if code == 0 {
                    Ok(false)
                } else {
                    Err(format!("无法打开系统打印窗口 · {code:#x}"))
                };
            }
            let hdc = printer.0.hDC;
            if hdc.is_null() {
                return Err("打印机未提供绘图设备。".into());
            }
            let title: Vec<_> = title.encode_wide().chain([0]).collect();
            let doc = DOCINFOW {
                cbSize: size_of::<DOCINFOW>() as i32,
                lpszDocName: title.as_ptr(),
                ..Default::default()
            };
            if StartDocW(hdc, &doc) <= 0 {
                return Err("无法开始打印作业。".into());
            }
            let (first, last) = if printer.0.Flags & PD_PAGENUMS != 0 {
                (
                    usize::from(printer.0.nFromPage).clamp(1, count),
                    usize::from(printer.0.nToPage).clamp(1, count),
                )
            } else {
                (current.min(count), count)
            };
            for page in (first.min(last) - 1)..last {
                if let Err(error) =
                    render(page).and_then(|bitmap| draw_page(hdc, &bitmap, grayscale))
                {
                    AbortDoc(hdc);
                    return Err(error);
                }
            }
            if EndDoc(hdc) <= 0 {
                return Err("无法提交打印作业。".into());
            }
        }
        Ok(true)
    }

    fn draw_page(hdc: HDC, bitmap: &Pixels, grayscale: bool) -> Result<(), String> {
        let (width, height) = (bitmap.width, bitmap.height);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // pixels and the bitmap header are kept alive for the synchronous GDI draw call.
        unsafe {
            let paper_w = GetDeviceCaps(hdc, HORZRES as i32);
            let paper_h = GetDeviceCaps(hdc, VERTRES as i32);
            if paper_w <= 0 || paper_h <= 0 || StartPage(hdc) <= 0 {
                return Err("无法创建打印页面。".into());
            }
            let rotate = (width > height) != (paper_w > paper_h);
            let (width, height, pixels) = printer_pixels(bitmap, rotate, grayscale);
            let mut info = info;
            info.bmiHeader.biWidth = width as i32;
            info.bmiHeader.biHeight = -(height as i32);
            let scale =
                (f64::from(paper_w) / f64::from(width)).min(f64::from(paper_h) / f64::from(height));
            let w = (f64::from(width) * scale) as i32;
            let h = (f64::from(height) * scale) as i32;
            SetStretchBltMode(hdc, HALFTONE);
            let rows = StretchDIBits(
                hdc,
                (paper_w - w) / 2,
                (paper_h - h) / 2,
                w,
                h,
                0,
                0,
                width as i32,
                height as i32,
                pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            if rows <= 0 || EndPage(hdc) <= 0 {
                return Err("无法绘制打印页面。".into());
            }
        }
        Ok(())
    }

    fn printer_pixels(bitmap: &Pixels, rotate: bool, grayscale: bool) -> (u32, u32, Vec<u8>) {
        let (w, h) = (bitmap.width as usize, bitmap.height as usize);
        let mut output = vec![0; bitmap.rgba.len()];
        for (i, pixel) in bitmap.rgba.chunks_exact(4).enumerate() {
            let alpha = u16::from(pixel[3]);
            let white = |c: u8| ((u16::from(c) * alpha + 255 * (255 - alpha)) / 255) as u8;
            let at = if rotate {
                (i % w) * h + h - (i / w) - 1
            } else {
                i
            };
            let (r, g, b) = (white(pixel[0]), white(pixel[1]), white(pixel[2]));
            let bgra = if grayscale {
                let gray = luminance(r, g, b);
                [gray, gray, gray, 0]
            } else {
                [b, g, r, 0]
            };
            output[at * 4..at * 4 + 4].copy_from_slice(&bgra);
        }
        if rotate {
            (bitmap.height, bitmap.width, output)
        } else {
            (bitmap.width, bitmap.height, output)
        }
    }
}

#[cfg(windows)]
pub use windows::submit;

#[cfg(not(any(windows, target_os = "linux")))]
pub fn submit(_job: Job) -> Result<bool, String> {
    Err("当前平台不支持原生打印。".into())
}
