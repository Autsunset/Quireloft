use crate::storage::{blocking, raster_input};
use quireloft_raster::TiffDocument;
use std::sync::Mutex;
use tauri::{ipc::Response, Manager, Resource, ResourceId, Webview};

struct Stack(Mutex<TiffDocument>);
impl Resource for Stack {}

#[tauri::command]
pub async fn raster_open(
    webview: Webview,
    source: ResourceId,
) -> Result<(ResourceId, String), String> {
    blocking(move || {
        let stack = raster_input(&webview, source)?;
        let info = stack.info()?;
        Ok((
            webview.resources_table().add(Stack(Mutex::new(stack))),
            info,
        ))
    })
    .await
}
#[tauri::command]
pub async fn raster_plane(
    webview: Webview,
    rid: ResourceId,
    series: usize,
    c: usize,
    z: usize,
    t: usize,
) -> Result<Response, String> {
    let stack = webview
        .resources_table()
        .get::<Stack>(rid)
        .map_err(|e| e.to_string())?;
    blocking(move || {
        stack
            .0
            .lock()
            .map_err(|e| e.to_string())?
            .preview_plane(series, c, z, t)
            .map(Response::new)
    })
    .await
}
