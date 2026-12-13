use tauri::{Emitter, EventTarget};

fn refresh_editor(app: &tauri::AppHandle) -> tauri::Result<()> {
    app.emit_to(EventTarget::webview_window("main"), "document-changed", ())
}
