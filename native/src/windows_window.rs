use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, Win32WindowHandle, WindowHandle,
};
use std::num::NonZeroIsize;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, EnumThreadWindows, GetWindowRect, GetWindowTextW,
    SetForegroundWindow, WS_EX_TOOLWINDOW, WS_POPUP,
};

pub fn reduce_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION,
    };
    let mut animate = 1_i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut animate as *mut i32).cast(),
            0,
        ) != 0
            && animate == 0
    }
}

pub fn style_frame(dark: bool) -> bool {
    let window = main_window();
    if window.is_null() {
        return false;
    }
    let corners = DWMWCP_ROUND;
    let border = if dark { 0x00484444_u32 } else { 0x00c9c6c3 };
    let margins = MARGINS {
        cyTopHeight: 1,
        ..Default::default()
    };
    // A one-pixel frame allows DWM to draw the window shadow and outer corners.
    unsafe {
        DwmExtendFrameIntoClientArea(window, &margins);
        DwmSetWindowAttribute(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&corners as *const i32).cast(),
            std::mem::size_of_val(&corners) as u32,
        );
        DwmSetWindowAttribute(
            window,
            DWMWA_BORDER_COLOR as u32,
            (&border as *const u32).cast(),
            std::mem::size_of_val(&border) as u32,
        );
    }
    true
}

pub fn main_window() -> HWND {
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
        // The enumeration owns this writable output pointer for the duration of the callback.
        unsafe { *(result as *mut HWND) = window };
        0
    }

    let mut window: HWND = null_mut();
    unsafe {
        EnumThreadWindows(
            GetCurrentThreadId(),
            Some(find_main),
            (&mut window as *mut HWND) as LPARAM,
        );
    }
    window
}

/// The picker owns a window on its own thread so the modal loop leaves CPUI's queue alone.
pub struct DialogParent {
    main: HWND,
    owner: HWND,
}

impl DialogParent {
    pub fn new(window: isize) -> Option<Self> {
        let main = window as HWND;
        if main.is_null() {
            return None;
        }
        let class = windows_sys::w!("STATIC");
        unsafe {
            let mut rect = RECT::default();
            if GetWindowRect(main, &mut rect) == 0 {
                return None;
            }
            let owner = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class,
                null(),
                WS_POPUP,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            if owner.is_null() {
                return None;
            }
            EnableWindow(main, 0);
            Some(Self { main, owner })
        }
    }
}

impl Drop for DialogParent {
    fn drop(&mut self) {
        unsafe {
            EnableWindow(self.main, 1);
            DestroyWindow(self.owner);
            SetForegroundWindow(self.main);
        }
    }
}

impl HasWindowHandle for DialogParent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.owner as isize).ok_or(HandleError::Unavailable)?;
        // The hidden window outlives the borrowed handle and remains on the dialog thread.
        Ok(unsafe { WindowHandle::borrow_raw(Win32WindowHandle::new(hwnd).into()) })
    }
}

impl HasDisplayHandle for DialogParent {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}
