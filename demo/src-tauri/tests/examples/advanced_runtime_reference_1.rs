#[cfg(desktop)]
fn activate_editor(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let result = window
        .unminimize()
        .and_then(|_| window.show())
        .and_then(|_| window.set_focus());
    if result.is_err() {
        eprintln!("Editor activation failed");
    }
}

#[cfg(desktop)]
fn install_tray(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::{
        menu::{Menu, MenuItem},
        tray::TrayIconBuilder,
    };
    let show = MenuItem::with_id(app, "show", "Show editor", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show])?;
    let icon = app.default_window_icon().ok_or("missing icon")?.clone();
    TrayIconBuilder::new()
        .icon(icon)
        .menu(&menu)
        .on_menu_event(|app, event| {
            if event.id.as_ref() == "show" {
                activate_editor(app);
            }
        })
        .build(app)?;
    Ok(())
}
