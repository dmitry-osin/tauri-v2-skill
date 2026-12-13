pub fn register<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder.plugin(tauri_plugin_metrics::init())
}

pub fn builder() -> tauri::Builder<tauri::Wry> {
    register(tauri::Builder::default())
}
