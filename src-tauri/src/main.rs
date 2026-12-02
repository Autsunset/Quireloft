#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod launch;
mod library;
mod office;
#[cfg(windows)]
mod print_menu;
mod raster;
mod session;
mod storage;
#[cfg(windows)]
mod webview_memory;
use tauri::Manager;

#[tauri::command]
fn system_ui_language() -> Option<String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
        let mut buffer = [0u16; 85];
        // The returned length includes the terminating NUL.
        let count = unsafe {
            LCIDToLocaleName(
                u32::from(GetUserDefaultUILanguage()),
                buffer.as_mut_ptr(),
                buffer.len() as i32,
                0,
            )
        };
        if count > 1 {
            return String::from_utf16(&buffer[..count as usize - 1]).ok();
        }
    }
    None
}

fn main() {
    tauri::Builder::default()
        .manage(launch::LaunchFiles::default())
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            launch::receive(
                app,
                args.into_iter().skip(1).map(Into::into),
                std::path::Path::new(&cwd),
            );
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .setup(|app| {
            #[cfg(windows)]
            if let Some(main) = app.get_webview_window("main") {
                print_menu::install(&main);
                webview_memory::track(main);
            }
            app.manage(library::History::new(app.path().app_local_data_dir()?));
            launch::receive(
                app.handle(),
                std::env::args_os().skip(1),
                &std::env::current_dir()?,
            );
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            system_ui_language,
            storage::open_source,
            storage::encode_legacy,
            storage::latex_markdown,
            storage::source_range,
            storage::begin_output,
            storage::output_bytes,
            storage::output_copy,
            storage::finish_output,
            raster::raster_open,
            raster::raster_plane,
            office::office_open,
            office::office_blocks,
            office::office_image,
            office::office_grid,
            office::office_find,
            office::output_office,
            launch::take_launch_files,
            library::list_directory,
            library::inspect_paths,
            library::recent_entries,
            library::remember_entry,
            library::forget_recent,
            library::restore_recent,
            session::new_session_draft,
            session::save_session,
            session::load_session,
        ])
        .run(tauri::generate_context!())
        .expect("failed to launch Quireloft");
}
