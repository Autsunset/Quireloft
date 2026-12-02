use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{WebviewWindow, WindowEvent};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
};
use windows_core::Interface;

pub fn track(window: WebviewWindow) {
    let view = window.clone();
    let minimized = AtomicBool::new(false);
    window.on_window_event(move |event| {
        if !matches!(event, WindowEvent::Resized(_) | WindowEvent::Focused(_)) {
            return;
        }
        let Ok(low) = view.is_minimized() else { return };
        if minimized.swap(low, Ordering::Relaxed) == low {
            return;
        }
        // with_webview executes the COM calls on the window's UI thread. Earlier
        // WebView2 runtimes can continue with their normal memory management.
        let _ = view.with_webview(move |platform| unsafe {
            if let Ok(core) = platform
                .controller()
                .CoreWebView2()
                .and_then(|v| v.cast::<ICoreWebView2_19>())
            {
                let target = if low {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                } else {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                };
                let _ = core.SetMemoryUsageTargetLevel(target);
            }
        });
    });
}
