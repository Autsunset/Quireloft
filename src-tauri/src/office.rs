use crate::storage::{blocking, office_input, write_output};
use quireloft_office::OfficeFile;
use std::sync::{Arc, Mutex};
use tauri::{ipc::Response, Manager, Resource, ResourceId, Webview};

struct Book(Mutex<OfficeFile>);
impl Resource for Book {}
fn book(webview: &Webview, rid: ResourceId) -> Result<Arc<Book>, String> {
    webview
        .resources_table()
        .get(rid)
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn office_open(
    webview: Webview,
    source: ResourceId,
    extension: String,
) -> Result<(ResourceId, String), String> {
    blocking(move || {
        let doc = OfficeFile::new(office_input(&webview, source)?, &extension)?;
        let info = doc.info();
        let id = webview.resources_table().add(Book(Mutex::new(doc)));
        Ok((id, info))
    })
    .await
}
#[tauri::command]
pub async fn office_blocks(
    webview: Webview,
    rid: ResourceId,
    start: usize,
    count: usize,
) -> Result<String, String> {
    let book = book(&webview, rid)?;
    blocking(move || {
        book.0
            .lock()
            .map_err(|e| e.to_string())?
            .blocks(start, count)
    })
    .await
}
#[tauri::command]
pub async fn office_image(
    webview: Webview,
    rid: ResourceId,
    id: String,
) -> Result<Response, String> {
    let book = book(&webview, rid)?;
    blocking(move || {
        book.0
            .lock()
            .map_err(|e| e.to_string())?
            .image(&id)
            .map(Response::new)
    })
    .await
}
#[tauri::command]
pub async fn office_grid(
    webview: Webview,
    rid: ResourceId,
    index: usize,
    origin: (u32, u32),
    extent: (u32, u32),
    changes: String,
) -> Result<String, String> {
    let book = book(&webview, rid)?;
    blocking(move || {
        book.0
            .lock()
            .map_err(|e| e.to_string())?
            .viewport(index, origin.0, origin.1, extent.0, extent.1, &changes)
    })
    .await
}
#[tauri::command]
pub async fn office_find(
    webview: Webview,
    rid: ResourceId,
    index: usize,
    query: String,
    changes: String,
) -> Result<String, String> {
    let book = book(&webview, rid)?;
    blocking(move || {
        book.0
            .lock()
            .map_err(|e| e.to_string())?
            .search_sheet(index, &query, &changes)
    })
    .await
}
#[tauri::command]
pub async fn output_office(
    webview: Webview,
    rid: ResourceId,
    office: ResourceId,
    changes: String,
) -> Result<(), String> {
    let book = book(&webview, office)?;
    blocking(move || {
        let bytes = book.0.lock().map_err(|e| e.to_string())?.export(&changes)?;
        write_output(&webview, rid, &bytes)
    })
    .await
}
