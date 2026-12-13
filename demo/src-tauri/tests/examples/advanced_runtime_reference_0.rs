#[cfg(desktop)]
#[tauri::command]
async fn show_settings(app: tauri::AppHandle) -> Result<(), &'static str> {
    use tauri::Manager;
    let window = match app.get_webview_window("settings") {
        Some(window) => window,
        None => tauri::WebviewWindowBuilder::new(
            &app,
            "settings",
            tauri::WebviewUrl::App("settings.html".into()),
        )
        .build()
        .map_err(|_| "window_creation_failed")?,
    };
    window.unminimize().map_err(|_| "window_restore_failed")?;
    window.show().map_err(|_| "window_show_failed")?;
    window.set_focus().map_err(|_| "window_focus_failed")
}
