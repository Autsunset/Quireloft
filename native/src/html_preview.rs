//! Native HTML preview backed by the system browser engine.
//!
//! The document is served from a private custom protocol instead of being
//! converted to Markdown. Relative images, stylesheets and scripts therefore
//! retain their normal browser semantics.

use crate::markdown::Mode;
use cpui::{Sizing, Ui};
use std::cell::Cell;
use std::path::{Path, PathBuf};

const HTML_AREA_TAG: u32 = u32::MAX - 41;

thread_local! {
    static SUSPENDED: Cell<bool> = const { Cell::new(false) };
}

pub fn set_suspended(suspended: bool) {
    SUSPENDED.with(|value| value.set(suspended));
}

fn is_suspended() -> bool {
    SUSPENDED.with(Cell::get)
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::borrow::Cow;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::num::NonZeroIsize;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, SetWindowLongW, GWL_STYLE, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    };
    use wry::http::{Request, Response, StatusCode};
    use wry::raw_window_handle::{
        HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
    };
    use wry::{NewWindowResponse, Rect, WebView, WebViewBuilder};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    static PENDING_DISPOSE: OnceLock<Mutex<Vec<u64>>> = OnceLock::new();

    thread_local! {
        // WebView2 is UI-thread affine and intentionally never stored in a
        // TextDocument, which can cross the open/save worker boundaries.
        static NATIVE: RefCell<HashMap<u64, NativePreview>> = RefCell::new(HashMap::new());
    }

    pub fn new_id() -> u64 {
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    }

    fn pending_dispose() -> &'static Mutex<Vec<u64>> {
        PENDING_DISPOSE.get_or_init(|| Mutex::new(Vec::new()))
    }

    fn drain_disposed(registry: &mut HashMap<u64, NativePreview>) {
        if let Ok(mut pending) = pending_dispose().lock() {
            for id in pending.drain(..) {
                registry.remove(&id);
            }
        }
    }

    pub fn has_native(id: u64) -> bool {
        NATIVE.with(|registry| registry.borrow().contains_key(&id))
    }

    pub fn hide(id: u64) {
        NATIVE.with(|registry| {
            let mut registry = registry.borrow_mut();
            drain_disposed(&mut registry);
            if let Some(native) = registry.get_mut(&id) {
                native.hide();
            }
        });
    }

    pub fn dispose(id: u64) {
        let removed = NATIVE.with(|registry| registry.borrow_mut().remove(&id).is_some());
        if !removed {
            // A document can be dropped by an open worker. Queue its ID for
            // the UI thread rather than touching a WebView from that worker.
            if let Ok(mut pending) = pending_dispose().lock() {
                pending.push(id);
            }
        }
    }

    pub fn sync(
        id: u64,
        protocol: Arc<ProtocolState>,
        desired: Desired,
        revision: u64,
    ) -> Result<bool, String> {
        NATIVE.with(|registry| {
            let mut registry = registry.borrow_mut();
            drain_disposed(&mut registry);
            if !desired.visible {
                if let Some(native) = registry.get_mut(&id) {
                    native.hide();
                }
                return Ok(false);
            }
            if !registry.contains_key(&id) {
                let native = create(protocol)?;
                registry.insert(id, native);
            }
            registry
                .get_mut(&id)
                .expect("HTML preview inserted above")
                .sync(desired, revision)
        })
    }

    pub struct ProtocolState {
        root: PathBuf,
        document: Mutex<String>,
    }

    impl ProtocolState {
        pub fn new(path: &Path, source: String) -> Arc<Self> {
            let root = path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .canonicalize()
                .unwrap_or_else(|_| {
                    path.parent()
                        .unwrap_or_else(|| Path::new("."))
                        .to_path_buf()
                });
            Arc::new(Self {
                root,
                document: Mutex::new(source),
            })
        }

        pub fn replace_document(&self, source: &str) {
            if let Ok(mut document) = self.document.lock() {
                document.clear();
                document.push_str(source);
            }
        }
    }

    fn response(
        status: StatusCode,
        content_type: &str,
        body: Vec<u8>,
    ) -> Response<Cow<'static, [u8]>> {
        Response::builder()
            .status(status)
            .header("Content-Type", content_type)
            .header("Cache-Control", "no-cache")
            .body(Cow::Owned(body))
            .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())))
    }

    fn error(status: StatusCode, message: &str) -> Response<Cow<'static, [u8]>> {
        response(
            status,
            "text/plain; charset=utf-8",
            message.as_bytes().to_vec(),
        )
    }

    fn percent_decode(value: &str) -> Option<String> {
        let bytes = value.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' {
                if index + 2 >= bytes.len() {
                    return None;
                }
                let high = (bytes[index + 1] as char).to_digit(16)?;
                let low = (bytes[index + 2] as char).to_digit(16)?;
                decoded.push(((high << 4) | low) as u8);
                index += 3;
            } else {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
        String::from_utf8(decoded).ok()
    }

    fn mime_type(path: &Path) -> &'static str {
        match path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "html" | "htm" | "xhtml" => "text/html; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "js" | "mjs" => "text/javascript; charset=utf-8",
            "json" => "application/json; charset=utf-8",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "bmp" => "image/bmp",
            "ico" => "image/x-icon",
            "avif" => "image/avif",
            "woff" => "font/woff",
            "woff2" => "font/woff2",
            "ttf" => "font/ttf",
            "otf" => "font/otf",
            "mp3" => "audio/mpeg",
            "mp4" => "video/mp4",
            "webm" => "video/webm",
            "wasm" => "application/wasm",
            "xml" => "application/xml; charset=utf-8",
            "txt" => "text/plain; charset=utf-8",
            _ => "application/octet-stream",
        }
    }

    pub fn serve(
        state: &ProtocolState,
        request: &Request<Vec<u8>>,
    ) -> Response<Cow<'static, [u8]>> {
        let uri = request.uri().to_string();
        let parsed = match url::Url::parse(&uri) {
            Ok(url) => url,
            Err(_) => return error(StatusCode::BAD_REQUEST, "Invalid preview URL"),
        };
        let local_scheme = parsed.scheme() == "quireloft"
            && parsed.host_str().is_some_and(|host| host == "localhost");
        let mapped_scheme = parsed.scheme() == "http"
            && parsed
                .host_str()
                .is_some_and(|host| host == "quireloft.localhost");
        if !local_scheme && !mapped_scheme {
            return error(StatusCode::FORBIDDEN, "Preview origin is not allowed");
        }
        let path = match percent_decode(parsed.path().trim_start_matches('/')) {
            Some(path) => path,
            None => return error(StatusCode::BAD_REQUEST, "Invalid resource path"),
        };
        if path.is_empty() || path == "index.html" {
            return match state.document.lock() {
                Ok(document) => response(
                    StatusCode::OK,
                    "text/html; charset=utf-8",
                    document.as_bytes().to_vec(),
                ),
                Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "Document is unavailable"),
            };
        }
        if path.contains('\0')
            || path.contains('\\')
            || path.split('/').any(|part| part == ".." || part == ".")
        {
            return error(StatusCode::FORBIDDEN, "Resource path is not allowed");
        }
        let candidate = state.root.join(path);
        let canonical = match candidate.canonicalize() {
            Ok(path) => path,
            Err(_) => return error(StatusCode::NOT_FOUND, "Resource not found"),
        };
        if !canonical.starts_with(&state.root) || !canonical.is_file() {
            return error(
                StatusCode::FORBIDDEN,
                "Resource is outside the document directory",
            );
        }
        match std::fs::read(&canonical) {
            Ok(bytes) => response(StatusCode::OK, mime_type(&canonical), bytes),
            Err(_) => error(StatusCode::NOT_FOUND, "Resource could not be read"),
        }
    }

    struct ParentWindow(HWND);

    impl HasWindowHandle for ParentWindow {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let hwnd = NonZeroIsize::new(self.0 as isize).ok_or(HandleError::Unavailable)?;
            let raw = RawWindowHandle::Win32(Win32WindowHandle::new(hwnd));
            Ok(unsafe { WindowHandle::borrow_raw(raw) })
        }
    }

    pub struct NativePreview {
        webview: WebView,
        bounds: Option<Rect>,
        visible: bool,
        zoom: Option<f64>,
        loaded_revision: u64,
    }

    #[derive(Clone, Copy)]
    pub struct Desired {
        pub rect: cpui::Rect,
        pub scale: f32,
        pub zoom: f32,
        pub visible: bool,
    }

    fn physical_bounds(desired: Desired) -> Rect {
        let scale = desired.scale.max(0.1) as f64;
        let x = (desired.rect.x as f64 * scale).round() as i32;
        let y = (desired.rect.y as f64 * scale).round() as i32;
        let width = (desired.rect.w.max(1.0) as f64 * scale).round().max(1.0) as u32;
        let height = (desired.rect.h.max(1.0) as f64 * scale).round().max(1.0) as u32;
        Rect {
            position: wry::dpi::PhysicalPosition::new(x, y).into(),
            size: wry::dpi::PhysicalSize::new(width, height).into(),
        }
    }

    pub fn create(protocol: Arc<ProtocolState>) -> Result<NativePreview, String> {
        let hwnd = crate::windows_window::main_window();
        if hwnd.is_null() {
            return Err("主窗口尚未准备好".into());
        }
        let parent = ParentWindow(hwnd);
        // CPUI presents a software bitmap over the whole main window. Without
        // WS_CLIPCHILDREN that present paints over the native WebView child.
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            SetWindowLongW(
                hwnd,
                GWL_STYLE,
                (style | WS_CLIPCHILDREN | WS_CLIPSIBLINGS) as i32,
            );
        }
        let handler_state = protocol.clone();
        let builder = WebViewBuilder::new()
            .with_visible(false)
            .with_focused(false)
            .with_custom_protocol("quireloft".to_owned(), move |_, request| {
                serve(&handler_state, &request)
            })
            .with_navigation_handler(|url| {
                if url.starts_with("quireloft://localhost/")
                    || url.starts_with("http://quireloft.localhost/")
                {
                    true
                } else {
                    if url.starts_with("https://") || url.starts_with("http://") {
                        let _ = webbrowser::open(&url);
                    }
                    false
                }
            })
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_url("quireloft://localhost/index.html?revision=1");
        let webview = builder
            .build_as_child(&parent)
            .map_err(|error| format!("无法初始化 WebView2：{error}"))?;
        Ok(NativePreview {
            webview,
            bounds: None,
            visible: false,
            zoom: None,
            loaded_revision: 1,
        })
    }

    impl NativePreview {
        pub fn hide(&mut self) {
            let _ = self.webview.set_visible(false);
            self.visible = false;
        }

        pub fn sync(&mut self, desired: Desired, revision: u64) -> Result<bool, String> {
            if !desired.visible {
                self.hide();
                return Ok(false);
            }
            let mut changed = false;
            let bounds = physical_bounds(desired);
            if self.bounds != Some(bounds) {
                self.webview
                    .set_bounds(bounds)
                    .map_err(|error| error.to_string())?;
                self.bounds = Some(bounds);
                changed = true;
            }
            let zoom = desired.zoom.max(0.1) as f64;
            if self.zoom != Some(zoom) {
                self.webview.zoom(zoom).map_err(|error| error.to_string())?;
                self.zoom = Some(zoom);
                changed = true;
            }
            if self.loaded_revision != revision {
                self.webview.reload().map_err(|error| error.to_string())?;
                self.loaded_revision = revision;
                changed = true;
            }
            if !self.visible {
                self.webview
                    .set_visible(true)
                    .map_err(|error| error.to_string())?;
                self.visible = true;
                changed = true;
            }
            Ok(changed)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn request(uri: &str) -> Request<Vec<u8>> {
            Request::builder().uri(uri).body(Vec::new()).unwrap()
        }

        #[test]
        fn serves_html_and_relative_resources() {
            let directory = tempfile::tempdir().unwrap();
            std::fs::create_dir(directory.path().join("images")).unwrap();
            std::fs::write(directory.path().join("images/pixel.svg"), "<svg/>").unwrap();
            let state = ProtocolState::new(
                &directory.path().join("index.html"),
                "<h1>Real browser</h1><script>window.ok=true</script>".into(),
            );
            let html = serve(&state, &request("quireloft://localhost/index.html"));
            assert_eq!(html.status(), StatusCode::OK);
            assert!(String::from_utf8_lossy(html.body()).contains("<script>"));
            let image = serve(&state, &request("quireloft://localhost/images/pixel.svg"));
            assert_eq!(image.status(), StatusCode::OK);
            assert_eq!(
                image.headers().get("Content-Type").unwrap(),
                "image/svg+xml"
            );
        }

        #[test]
        fn rejects_escaping_resources_and_foreign_origins() {
            let directory = tempfile::tempdir().unwrap();
            let state = ProtocolState::new(&directory.path().join("index.html"), "ok".into());
            // `url::Url` normalizes dot segments before the handler sees them;
            // either rejection or a normalized in-root 404 is safe, but never
            // serve a file outside the document directory.
            let traversal = serve(&state, &request("quireloft://localhost/%2e%2e/secret"));
            assert!(matches!(
                traversal.status(),
                StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
            ));
            assert_eq!(
                serve(&state, &request("https://example.com/index.html")).status(),
                StatusCode::FORBIDDEN
            );
        }
    }
}

pub struct HtmlPreview {
    pub mode: Mode,
    pub split_width: f32,
    source: String,
    revision: u64,
    #[cfg(windows)]
    protocol: std::sync::Arc<platform::ProtocolState>,
    #[cfg(windows)]
    native_id: u64,
    #[cfg(windows)]
    desired: Option<platform::Desired>,
    error: Option<String>,
}

impl HtmlPreview {
    pub fn new(path: &Path, source: &str) -> Self {
        Self {
            mode: Mode::Read,
            split_width: 0.0,
            source: source.to_owned(),
            revision: 1,
            #[cfg(windows)]
            protocol: platform::ProtocolState::new(path, source.to_owned()),
            #[cfg(windows)]
            native_id: platform::new_id(),
            #[cfg(windows)]
            desired: None,
            error: None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, source: &str, zoom: f32) {
        let suspended = is_suspended();
        #[cfg(windows)]
        if suspended {
            platform::hide(self.native_id);
        }
        if let Some(error) = self.error.clone() {
            #[cfg(windows)]
            {
                platform::hide(self.native_id);
                self.desired = None;
            }
            ui.column().fill().center().children(|ui| {
                ui.text("HTML 预览不可用").text_size(18);
                ui.text(error).muted();
                ui.text("请切换到“编辑源码”或“源码与预览分栏”。").muted();
            });
            return;
        }
        if self.source != source {
            self.source.clear();
            self.source.push_str(source);
            self.revision = self.revision.wrapping_add(1).max(1);
            #[cfg(windows)]
            {
                self.protocol.replace_document(source);
                ui.waker().wake();
                ui.request_repaint();
            }
        }
        #[cfg(not(windows))]
        {
            let _ = zoom;
            ui.column().fill().center().children(|ui| {
                ui.text("当前平台暂不支持内嵌 HTML 浏览器预览")
                    .text_size(18);
                ui.text("请切换到“编辑源码”，或使用右上角按钮在系统浏览器中打开。")
                    .muted();
            });
            return;
        }
        #[cfg(windows)]
        let response = ui
            .custom_area(HTML_AREA_TAG, Sizing::FILL, Sizing::FILL)
            .opaque()
            .revision(self.revision)
            .response();
        #[cfg(windows)]
        {
            let next = platform::Desired {
                rect: response.rect(),
                scale: ui.scale_factor(),
                zoom,
                visible: !suspended,
            };
            let bounds_changed = self.desired.is_none_or(|previous| {
                previous.rect.x != next.rect.x
                    || previous.rect.y != next.rect.y
                    || previous.rect.w != next.rect.w
                    || previous.rect.h != next.rect.h
                    || previous.scale != next.scale
                    || previous.zoom != next.zoom
                    || previous.visible != next.visible
            });
            self.desired = Some(next);
            if !platform::has_native(self.native_id) || bounds_changed {
                ui.waker().wake();
                ui.request_repaint();
            }
        }
    }

    pub fn hide(&mut self) {
        #[cfg(windows)]
        {
            self.desired = None;
            platform::hide(self.native_id);
        }
    }

    /// Called from App::update, outside CPUI's UI/paint traversal. WebView2
    /// initialization may pump Windows messages, so it must not run in show().
    pub fn update_native(&mut self) -> bool {
        #[cfg(windows)]
        {
            let Some(desired) = self.desired else {
                platform::hide(self.native_id);
                return false;
            };
            if self.error.is_none() {
                match platform::sync(
                    self.native_id,
                    self.protocol.clone(),
                    desired,
                    self.revision,
                ) {
                    Ok(changed) => return changed,
                    Err(error) => {
                        platform::hide(self.native_id);
                        if error == "主窗口尚未准备好" {
                            // The first update can precede native window
                            // initialization. Keep this retryable; show()
                            // will request another update on the next frame.
                            return false;
                        }
                        self.error = Some(format!("HTML 预览更新失败：{error}"));
                        return true;
                    }
                }
            }
        }
        false
    }
}

impl Drop for HtmlPreview {
    fn drop(&mut self) {
        #[cfg(windows)]
        platform::dispose(self.native_id);
    }
}
