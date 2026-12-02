use crate::storage::{blocking, check_scope};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{Manager, Webview};
use tauri_plugin_fs::FsExt;
use tempfile::NamedTempFile;

const LIMIT: usize = 30;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Entry {
    path: PathBuf,
    folder: bool,
}

pub struct History {
    file: PathBuf,
    lock: Mutex<()>,
}

fn same_path(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        let key = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
        key(a) == key(b)
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

impl History {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            file: dir.join("recent.json"),
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> Result<Vec<Entry>, String> {
        let file = match File::open(&self.file) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("无法读取打开记录：{e}")),
        };
        let mut entries: Vec<Entry> = serde_json::from_reader(file)
            .map_err(|e| format!("无法读取打开记录，请清空记录后重试：{e}"))?;
        entries.retain(|entry| entry.path.is_absolute());
        entries.truncate(LIMIT);
        Ok(entries)
    }

    fn write(&self, entries: &[Entry]) -> Result<(), String> {
        let dir = self.file.parent().ok_or("历史记录目录无效。")?;
        let save = || -> std::io::Result<()> {
            fs::create_dir_all(dir)?;
            let mut temp = NamedTempFile::new_in(dir)?;
            serde_json::to_writer(&mut temp, entries)?;
            temp.as_file().sync_all()?;
            temp.persist(&self.file)?;
            Ok(())
        };
        save().map_err(|e| format!("无法保存打开记录：{e}"))
    }

    fn remember(&self, entry: Entry) -> Result<Vec<Entry>, String> {
        let _guard = self.lock.lock().map_err(|e| e.to_string())?;
        let mut entries = self.read()?;
        entries.retain(|other| !same_path(&other.path, &entry.path));
        entries.insert(0, entry);
        entries.truncate(LIMIT);
        self.write(&entries)?;
        Ok(entries)
    }

    fn forget(&self, path: Option<&Path>) -> Result<Vec<Entry>, String> {
        let _guard = self.lock.lock().map_err(|e| e.to_string())?;
        let entries = if let Some(path) = path {
            let mut entries = self.read()?;
            entries.retain(|entry| !same_path(&entry.path, path));
            entries
        } else {
            Vec::new()
        };
        self.write(&entries)?;
        Ok(entries)
    }

    fn lookup(&self, path: &Path) -> Result<Entry, String> {
        self.read()?
            .into_iter()
            .find(|entry| entry.path == path)
            .ok_or_else(|| "此项目已从打开记录中移除。".into())
    }
}

fn file_info(path: &Path) -> Result<fs::Metadata, String> {
    fs::metadata(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => "找不到此项目，可能已移动或删除。".into(),
        ErrorKind::PermissionDenied => "没有权限访问此项目。".into(),
        _ => e.to_string(),
    })
}

#[tauri::command]
pub async fn inspect_paths(webview: Webview, paths: Vec<PathBuf>) -> Result<Vec<Entry>, String> {
    blocking(move || {
        paths
            .into_iter()
            .map(|path| {
                check_scope(&webview, &path)?;
                let folder = file_info(&path)?.is_dir();
                Ok(Entry { path, folder })
            })
            .collect()
    })
    .await
}

#[tauri::command]
pub async fn list_directory(webview: Webview, path: PathBuf) -> Result<Vec<Entry>, String> {
    blocking(move || {
        check_scope(&webview, &path)?;
        let mut result = Vec::new();
        for child in fs::read_dir(path).map_err(|e| format!("无法读取文件夹：{e}"))? {
            let child = child.map_err(|e| e.to_string())?;
            let path = child.path();
            let Ok(mut kind) = child.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                if !webview.fs_scope().is_allowed(&path) {
                    continue;
                }
                let Ok(meta) = fs::metadata(&path) else {
                    continue;
                };
                kind = meta.file_type();
            }
            if (kind.is_dir() || kind.is_file()) && path.to_str().is_some() {
                result.push(Entry {
                    path,
                    folder: kind.is_dir(),
                });
            }
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
pub async fn recent_entries(webview: Webview) -> Result<Vec<Entry>, String> {
    blocking(move || webview.state::<History>().read()).await
}

#[tauri::command]
pub async fn remember_entry(webview: Webview, entry: Entry) -> Result<Vec<Entry>, String> {
    blocking(move || {
        check_scope(&webview, &entry.path)?;
        let info = file_info(&entry.path)?;
        if !(if entry.folder {
            info.is_dir()
        } else {
            info.is_file()
        }) {
            return Err("项目类型已改变。".into());
        }
        webview.state::<History>().remember(entry)
    })
    .await
}

#[tauri::command]
pub async fn forget_recent(webview: Webview, path: Option<PathBuf>) -> Result<Vec<Entry>, String> {
    blocking(move || webview.state::<History>().forget(path.as_deref())).await
}

#[tauri::command]
pub async fn restore_recent(webview: Webview, path: PathBuf) -> Result<Entry, String> {
    blocking(move || {
        // Resolve the stored entry before restoring its original file or folder grant.
        let entry = webview.state::<History>().lookup(&path)?;
        let info = file_info(&entry.path)?;
        let scope = webview.fs_scope();
        if entry.folder && info.is_dir() {
            scope.allow_directory(&entry.path, true)
        } else if !entry.folder && info.is_file() {
            scope.allow_file(&entry.path)
        } else {
            return Err("项目类型已改变，请重新选择。".into());
        }
        .map_err(|e| e.to_string())?;
        Ok(entry)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_history_survives_restart_and_forgets_only_requested_paths() {
        let dir = tempfile::tempdir().unwrap();
        let store = History::new(dir.path().into());
        let path = |i| dir.path().join(format!("{i}/同名.py"));
        for i in 0..=LIMIT {
            store
                .remember(Entry {
                    path: path(i),
                    folder: false,
                })
                .unwrap();
        }
        let restored = History::new(dir.path().into());
        assert!(restored.lookup(&path(0)).is_err());
        let items = restored
            .remember(Entry {
                path: path(1),
                folder: false,
            })
            .unwrap();
        assert_eq!(items.len(), LIMIT);
        assert_eq!(items[0].path, path(1));
        restored.forget(Some(&path(1))).unwrap();
        assert!(restored.lookup(&path(1)).is_err());
        assert!(restored.lookup(&path(2)).is_ok());
        restored.forget(None).unwrap();
        assert!(store.read().unwrap().is_empty());
    }
}
