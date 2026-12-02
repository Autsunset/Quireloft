use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_fs::FsExt;

#[derive(Default)]
pub struct LaunchFiles(Mutex<Vec<PathBuf>>);

pub fn receive(app: &AppHandle, args: impl IntoIterator<Item = OsString>, cwd: &Path) {
    let paths: Vec<_> = args
        .into_iter()
        .map(|arg| cwd.join(arg))
        .filter(|path| path.is_file() || path.is_dir())
        .collect();
    if paths.is_empty() {
        return;
    }
    if let Ok(mut queue) = app.state::<LaunchFiles>().0.lock() {
        for path in paths {
            if !queue.contains(&path) {
                queue.push(path)
            }
        }
    }
    let _ = app.emit_to("main", "launch-files", ());
}

#[tauri::command]
pub fn take_launch_files(
    app: AppHandle,
    files: State<LaunchFiles>,
) -> Result<Vec<PathBuf>, String> {
    let paths = std::mem::take(&mut *files.0.lock().map_err(|e| e.to_string())?);
    // Grant access only to paths the OS passed to this launch. Web content cannot
    // add paths to this queue or request a wider filesystem scope.
    for path in &paths {
        let grant = if path.is_dir() {
            app.fs_scope().allow_directory(path, true)
        } else {
            app.fs_scope().allow_file(path)
        };
        grant.map_err(|e| e.to_string())?;
    }
    Ok(paths)
}
