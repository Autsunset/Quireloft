use crate::storage::{blocking, check_scope};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
};
use tauri::{Manager, Webview};
use tauri_plugin_fs::FsExt;
use tempfile::{Builder, NamedTempFile};

#[derive(Deserialize, Serialize)]
pub struct Session {
    folder: Option<PathBuf>,
    tabs: Vec<Tab>,
    active: Option<usize>,
    sidebar: bool,
}

#[derive(Deserialize, Serialize)]
struct Tab {
    path: Option<PathBuf>,
    draft: Option<PathBuf>,
    #[serde(flatten)]
    view: serde_json::Map<String, serde_json::Value>,
}

fn directory(webview: &Webview) -> Result<PathBuf, String> {
    webview
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())
}

fn is_draft(path: &Path, dir: &Path) -> bool {
    path.parent() == Some(dir)
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("draft-") && n.ends_with(".ql"))
}

#[tauri::command]
pub async fn new_session_draft(webview: Webview) -> Result<PathBuf, String> {
    let dir = directory(&webview)?.join("drafts");
    blocking(move || {
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let (_, path) = Builder::new()
            .prefix("draft-")
            .suffix(".ql")
            .tempfile_in(dir)
            .and_then(|f| f.keep().map_err(|e| e.error))
            .map_err(|e| e.to_string())?;
        webview
            .fs_scope()
            .allow_file(&path)
            .map_err(|e| e.to_string())?;
        Ok(path)
    })
    .await
}

#[tauri::command]
pub async fn save_session(webview: Webview, session: Session) -> Result<(), String> {
    let dir = directory(&webview)?;
    blocking(move || {
        if let Some(folder) = &session.folder {
            check_scope(&webview, folder)?;
        }
        let drafts = dir.join("drafts");
        for tab in &session.tabs {
            if let Some(path) = &tab.path {
                check_scope(&webview, path)?;
            }
            if let Some(path) = &tab.draft {
                if !is_draft(path, &drafts) || !path.is_file() {
                    return Err("草稿文件无效。".into());
                }
                check_scope(&webview, path)?;
            }
        }
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut temp = NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
        serde_json::to_writer(&mut temp, &session).map_err(|e| e.to_string())?;
        temp.as_file().sync_all().map_err(|e| e.to_string())?;
        temp.persist(dir.join("session.json"))
            .map_err(|e| e.to_string())?;
        // Retire the previous generation only after its replacement was committed.
        if let Ok(files) = fs::read_dir(&drafts) {
            for file in files.flatten() {
                let path = file.path();
                if is_draft(&path, &drafts)
                    && !session.tabs.iter().any(|t| t.draft.as_ref() == Some(&path))
                {
                    let _ = fs::remove_file(path);
                }
            }
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn load_session(webview: Webview) -> Result<Option<Session>, String> {
    let dir = directory(&webview)?;
    blocking(move || {
        let file = match File::open(dir.join("session.json")) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let session: Session = serde_json::from_reader(file).map_err(|e| e.to_string())?;
        let scope = webview.fs_scope();
        if let Some(folder) = &session.folder {
            if folder.is_dir() {
                scope
                    .allow_directory(folder, true)
                    .map_err(|e| e.to_string())?;
            }
        }
        for tab in &session.tabs {
            if let Some(path) = &tab.path {
                scope.allow_file(path).map_err(|e| e.to_string())?;
            }
            if let Some(path) = &tab.draft {
                if !is_draft(path, &dir.join("drafts")) {
                    return Err("草稿路径无效。".into());
                }
                scope.allow_file(path).map_err(|e| e.to_string())?;
            }
        }
        Ok(Some(session))
    })
    .await
}
