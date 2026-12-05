use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::UNIX_EPOCH,
};
use tauri::{
    ipc::{InvokeBody, Request, Response},
    Manager, Resource, ResourceId, Webview,
};
use tauri_plugin_fs::FsExt;
use tempfile::NamedTempFile;

struct Source {
    file: Mutex<File>,
    stamp: String,
    size: u64,
}
impl Resource for Source {}

struct Output {
    file: Mutex<Option<NamedTempFile>>,
    path: PathBuf,
    expected: Option<String>,
}
impl Resource for Output {}

fn stamp(metadata: &fs::Metadata) -> String {
    let time = metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{time}", metadata.len())
}

pub(crate) fn check_scope(webview: &Webview, path: &Path) -> Result<(), String> {
    if path.is_absolute() && webview.fs_scope().is_allowed(path) {
        Ok(())
    } else {
        Err("请通过文件对话框选择此文件。".into())
    }
}

fn check_destination(path: &Path, expected: Option<&str>) -> Result<(), String> {
    if let Some(expected) = expected {
        if fs::metadata(path).map(|m| stamp(&m)).ok().as_deref() != Some(expected) {
            return Err("磁盘上的文件已经改变。请另存为新文件，或重新打开原件。".into());
        }
    }
    Ok(())
}

pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn encode_legacy(text: String, encoding: String) -> Result<Response, String> {
    blocking(move || quireloft_office::encode_legacy(&text, &encoding).map(Response::new)).await
}
#[tauri::command]
pub async fn latex_markdown(text: String) -> Result<String, String> {
    blocking(move || Ok(quireloft_office::latex_markdown(&text))).await
}

#[tauri::command]
pub async fn open_source(
    webview: Webview,
    path: PathBuf,
) -> Result<(ResourceId, u64, String), String> {
    check_scope(&webview, &path)?;
    blocking(move || {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("所选路径不是普通文件。".into());
        }
        let version = stamp(&meta);
        let rid = webview.resources_table().add(Source {
            file: Mutex::new(file),
            stamp: version.clone(),
            size: meta.len(),
        });
        Ok((rid, meta.len(), version))
    })
    .await
}

fn read_span<T>(
    source: &Source,
    start: u64,
    end: u64,
    action: impl FnOnce(&mut io::Take<&mut File>, u64) -> io::Result<T>,
) -> Result<T, String> {
    let mut file = source.file.lock().map_err(|e| e.to_string())?;
    let info = file.metadata().map_err(|e| e.to_string())?;
    if start > end || end > info.len() || stamp(&info) != source.stamp {
        return Err("读取期间源文件发生变化，请重新打开。".into());
    }
    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;
    let mut slice = (&mut *file).take(end - start);
    let result = action(&mut slice, end - start).map_err(|e| e.to_string())?;
    if slice.limit() != 0 {
        return Err("读取未完成，请重新打开文件。".into());
    }
    Ok(result)
}

pub(crate) fn raster_input(
    webview: &Webview,
    rid: ResourceId,
) -> Result<quireloft_raster::TiffDocument, String> {
    let source = webview
        .resources_table()
        .get::<Source>(rid)
        .map_err(|e| e.to_string())?;
    quireloft_raster::TiffDocument::from_ranges(source.size, move |start, bytes| {
        let end = start
            .checked_add(bytes.len() as u64)
            .ok_or(io::ErrorKind::InvalidInput)?;
        read_span(&source, start, end, |range, _| range.read_exact(bytes)).map_err(io::Error::other)
    })
}

pub(crate) fn office_input(webview: &Webview, rid: ResourceId) -> Result<Vec<u8>, String> {
    let src = webview
        .resources_table()
        .get::<Source>(rid)
        .map_err(|e| e.to_string())?;
    read_span(&src, 0, src.size, |reader, length| {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(usize::try_from(length).map_err(io::Error::other)?)
            .map_err(io::Error::other)?;
        reader.read_to_end(&mut bytes)?;
        Ok(bytes)
    })
}

pub(crate) fn write_output(webview: &Webview, rid: ResourceId, bytes: &[u8]) -> Result<(), String> {
    let output = webview
        .resources_table()
        .get::<Output>(rid)
        .map_err(|e| e.to_string())?;
    let mut guard = output.file.lock().map_err(|e| e.to_string())?;
    guard
        .as_mut()
        .ok_or("保存会话已结束。")?
        .write_all(bytes)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn source_range(
    webview: Webview,
    rid: ResourceId,
    start: u64,
    end: u64,
) -> Result<Response, String> {
    let source = webview
        .resources_table()
        .get::<Source>(rid)
        .map_err(|e| e.to_string())?;
    if end.saturating_sub(start) > 2 * 1024 * 1024 {
        return Err("读取范围过大。".into());
    }
    blocking(move || {
        read_span(&source, start, end, |reader, length| {
            let mut bytes = Vec::with_capacity(length as usize);
            reader.read_to_end(&mut bytes)?;
            Ok(Response::new(bytes))
        })
    })
    .await
}

#[tauri::command]
pub async fn begin_output(
    webview: Webview,
    path: PathBuf,
    expected: Option<String>,
) -> Result<ResourceId, String> {
    check_scope(&webview, &path)?;
    blocking(move || {
        check_destination(&path, expected.as_deref())?;
        let parent = path.parent().ok_or("保存路径无效。")?;
        let file = make_output(parent).map_err(|e| format!("无法在目标目录创建临时文件：{e}"))?;
        #[cfg(unix)]
        if let Ok(meta) = fs::metadata(&path) {
            file.as_file()
                .set_permissions(meta.permissions())
                .map_err(|e| format!("无法保留文件权限：{e}"))?;
        }
        #[cfg(windows)]
        if fs::metadata(&path).is_ok_and(|meta| meta.permissions().readonly()) {
            return Err("目标文件是只读的，请另存到可写文件。".into());
        }
        Ok(webview.resources_table().add(Output {
            file: Mutex::new(Some(file)),
            path,
            expected,
        }))
    })
    .await
}

#[tauri::command]
pub async fn output_bytes(webview: Webview, request: Request<'_>) -> Result<(), String> {
    let rid = request
        .headers()
        .get("x-output")
        .and_then(|s| s.to_str().ok())
        .and_then(|s| s.parse().ok())
        .ok_or("保存会话无效。")?;
    let output = webview
        .resources_table()
        .get::<Output>(rid)
        .map_err(|e| e.to_string())?;
    let bytes = match request.body() {
        InvokeBody::Raw(bytes) => bytes.clone(),
        _ => return Err("需要二进制数据。".into()),
    };
    blocking(move || {
        let mut file = output.file.lock().map_err(|e| e.to_string())?;
        file.as_mut()
            .ok_or("保存会话已结束。")?
            .write_all(&bytes)
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn output_copy(
    webview: Webview,
    rid: ResourceId,
    source: ResourceId,
    start: u64,
    end: u64,
) -> Result<(), String> {
    let output = webview
        .resources_table()
        .get::<Output>(rid)
        .map_err(|e| e.to_string())?;
    let source = webview
        .resources_table()
        .get::<Source>(source)
        .map_err(|e| e.to_string())?;
    blocking(move || {
        let mut guard = output.file.lock().map_err(|e| e.to_string())?;
        let file = guard.as_mut().ok_or("保存会话已结束。")?;
        read_span(&source, start, end, |reader, _| {
            io::copy(reader, file).map(|_| ())
        })
    })
    .await
}

#[tauri::command]
pub async fn finish_output(
    webview: Webview,
    rid: ResourceId,
    new_only: Option<bool>,
) -> Result<String, String> {
    let output = webview
        .resources_table()
        .get::<Output>(rid)
        .map_err(|e| e.to_string())?;
    blocking(move || {
        let mut guard = output.file.lock().map_err(|e| e.to_string())?;
        let temp = guard.take().ok_or("保存会话已结束。")?;
        temp.as_file()
            .sync_all()
            .map_err(|e| format!("临时文件同步失败：{e}"))?;
        check_destination(&output.path, output.expected.as_deref())?;
        let meta = temp.as_file().metadata().map_err(|e| e.to_string())?;
        if new_only == Some(true) {
            let mut temp = temp;
            let stem = output
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy();
            let ext = output
                .path
                .extension()
                .unwrap_or_default()
                .to_string_lossy();
            for index in 1u64.. {
                let path = if index == 1 {
                    output.path.clone()
                } else {
                    output
                        .path
                        .with_file_name(format!("{stem} ({index}).{ext}"))
                };
                check_scope(&webview, &path)?;
                match temp.persist_noclobber(&path) {
                    Ok(_) => break,
                    Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => temp = e.file,
                    Err(e) => return Err(e.error.to_string()),
                }
            }
        } else {
            persist_output(temp, &output.path).map_err(|e| format!("替换目标文件失败：{e}"))?;
        }
        Ok(stamp(&meta))
    })
    .await
}

#[cfg(not(windows))]
fn make_output(dir: &Path) -> io::Result<NamedTempFile> {
    NamedTempFile::new_in(dir)
}
#[cfg(not(windows))]
fn persist_output(temp: NamedTempFile, path: &Path) -> io::Result<()> {
    temp.persist(path).map(|_| ()).map_err(|e| e.error)
}

#[cfg(windows)]
fn make_output(dir: &Path) -> io::Result<NamedTempFile> {
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
    use windows_sys::Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE},
        Storage::FileSystem::DELETE,
    };
    tempfile::Builder::new().make_in(dir, |path| {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
            .open(path)
    })
}

#[cfg(windows)]
fn persist_output(temp: NamedTempFile, path: &Path) -> io::Result<()> {
    use std::{
        mem,
        os::windows::{ffi::OsStrExt, io::AsRawHandle},
        ptr,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FileRenameInfoEx, SetFileInformationByHandle, FILE_RENAME_INFO,
    };
    // FileRenameInfoEx preserves existing read handles on NTFS, including the
    // source used by our paged editor after its original path has been replaced.
    let name: Vec<u16> = path.as_os_str().encode_wide().collect();
    let name_length = name
        .len()
        .checked_mul(2)
        .ok_or_else(|| io::Error::other("文件名过长"))?;
    let length = mem::size_of::<FILE_RENAME_INFO>() + name_length;
    let mut aligned = vec![0usize; length.div_ceil(mem::size_of::<usize>())];
    let info = aligned.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    const REPLACE_IF_EXISTS: u32 = 1;
    const POSIX_SEMANTICS: u32 = 2;
    // The allocation has pointer alignment and room for the flexible UTF-16
    // array. The API copies this buffer synchronously while the source is open.
    let ok = unsafe {
        (*info).Anonymous.Flags = REPLACE_IF_EXISTS | POSIX_SEMANTICS;
        (*info).FileNameLength = u32::try_from(name_length).map_err(io::Error::other)?;
        ptr::copy_nonoverlapping(
            name.as_ptr(),
            ptr::addr_of_mut!((*info).FileName).cast::<u16>(),
            name.len(),
        );
        SetFileInformationByHandle(
            temp.as_file().as_raw_handle(),
            FileRenameInfoEx,
            info.cast(),
            u32::try_from(length).map_err(io::Error::other)?,
        )
    };
    if ok != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if matches!(error.raw_os_error(), Some(1 | 50 | 87 | 120)) {
        return temp.persist(path).map(|_| ()).map_err(|e| e.error);
    }
    Err(error)
}
