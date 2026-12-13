#[tauri::command]
fn echo_bytes(request: tauri::ipc::Request<'_>) -> Result<tauri::ipc::Response, &'static str> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("binary_required");
    };
    if data.len() > 4096 {
        return Err("too_large");
    }
    Ok(tauri::ipc::Response::new(data.clone()))
}
