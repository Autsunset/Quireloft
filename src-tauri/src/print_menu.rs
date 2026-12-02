use tauri::WebviewWindow;
use webview2_com::{
    CoTaskMemPWSTR, ContextMenuRequestedEventHandler, CustomItemSelectedEventHandler,
    Microsoft::Web::WebView2::Win32::*,
};
use windows_core::{Interface, PWSTR};

// Keep the system menu, including its translated caption and all editing commands.
// The print command needs to prepare pages held by a document worker first.
pub fn install(window: &WebviewWindow) {
    let target = window.clone();
    let _ = window.with_webview(move |platform| unsafe {
        let Ok(core) = platform
            .controller()
            .CoreWebView2()
            .and_then(|v| v.cast::<ICoreWebView2_11>())
        else {
            return;
        };
        let Ok(env) = platform.environment().cast::<ICoreWebView2Environment9>() else {
            return;
        };
        let mut replacement = None;
        let handler = ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let items = args.MenuItems()?;
            let mut count = 0;
            items.Count(&mut count)?;
            for index in 0..count {
                let item = items.GetValueAtIndex(index)?;
                let mut name = PWSTR::null();
                item.Name(&mut name)?;
                if CoTaskMemPWSTR::from(name).to_string() != "print" {
                    let mut shortcut = PWSTR::null();
                    item.ShortcutKeyDescription(&mut shortcut)?;
                    if !CoTaskMemPWSTR::from(shortcut)
                        .to_string()
                        .eq_ignore_ascii_case("Ctrl+P")
                    {
                        continue;
                    }
                }
                if replacement.is_none() {
                    let mut label = PWSTR::null();
                    item.Label(&mut label)?;
                    let label = CoTaskMemPWSTR::from(label);
                    let custom = env.CreateContextMenuItem(
                        *label.as_ref().as_pcwstr(),
                        None,
                        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
                    )?;
                    let target = target.clone();
                    let selected = CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                        let _ = target.eval("window.dispatchEvent(new Event('quireloft-print'))");
                        Ok(())
                    }));
                    custom.add_CustomItemSelected(&selected, &mut 0)?;
                    replacement = Some(custom);
                }
                if let Some(custom) = &replacement {
                    items.InsertValueAtIndex(index, custom)?;
                    items.RemoveValueAtIndex(index + 1)?;
                }
                break;
            }
            Ok(())
        }));
        let _ = core.add_ContextMenuRequested(&handler, &mut 0);
    });
}
