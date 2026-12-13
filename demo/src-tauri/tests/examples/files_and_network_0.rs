#[cfg(desktop)]
fn read_text(file: std::fs::File) -> Result<String, &'static str> {
    use std::io::Read;
    const LIMIT: u64 = 2 * 1024 * 1024;
    let metadata = file.metadata().map_err(|_| "metadata_failed")?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err("unsupported_file");
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "read_failed")?;
    if bytes.len() as u64 > LIMIT {
        return Err("too_large");
    }
    String::from_utf8(bytes).map_err(|_| "invalid_utf8")
}

#[cfg(desktop)]
fn pick_text(app: tauri::AppHandle) -> Result<Option<String>, &'static str> {
    use tauri_plugin_dialog::DialogExt;
    let selection = app
        .dialog()
        .file()
        .add_filter("Text", &["md", "txt"])
        .blocking_pick_file();
    let Some(selection) = selection else {
        return Ok(None);
    };
    let path = selection.into_path().map_err(|_| "unsupported_location")?;
    let info = path.symlink_metadata().map_err(|_| "metadata_failed")?;
    if !info.is_file() {
        return Err("regular_file_required");
    }
    let file = std::fs::File::open(path).map_err(|_| "open_failed")?;
    read_text(file).map(Some)
}

#[cfg(desktop)]
#[derive(Default)]
struct ImportGate(std::sync::Arc<std::sync::atomic::AtomicBool>);

#[cfg(desktop)]
struct ImportPermit(std::sync::Arc<std::sync::atomic::AtomicBool>);

#[cfg(desktop)]
impl ImportGate {
    fn reserve(&self) -> Result<ImportPermit, &'static str> {
        use std::sync::atomic::Ordering;
        self.0.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| "picker_unavailable")?;
        Ok(ImportPermit(self.0.clone()))
    }
}

#[cfg(desktop)]
impl Drop for ImportPermit {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

#[cfg(desktop)]
#[tauri::command]
async fn import_text(
    app: tauri::AppHandle,
    webview: tauri::Webview,
    state: tauri::State<'_, ImportGate>,
) -> Result<Option<String>, &'static str> {
    if webview.label() != "main" {
        return Err("caller_denied");
    }
    let permit = state.inner().reserve()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = permit;
        pick_text(app)
    })
    .await
    .map_err(|_| "worker_failed")?
}
