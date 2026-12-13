# Desktop runtime, sidecars and deep links

[Windows and WebViews](#windows-and-webviews) · [Tray, menu and exit](#tray-menu-and-exit) · [Sidecar](#sidecar) · [Deep links](#deep-links) · [Protocols](#protocols)

## Windows and WebViews

Use `tauri::Manager` and `app.get_webview_window(label)` for unified windows in stable v2. The lower-level `get_window` requires the unstable feature. Keep privileged labels and routes under Rust control.

Create windows from an async command or a separate thread. A synchronous command or event handler can deadlock on Windows. The following desktop fragment assumes a bundled `settings.html` and a single WebviewWindow per label. If using a SPA, replace the path with an actual packaged entry and trusted route.

```rust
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
```

Serialize concurrent creation attempts per label in apps with several producers. Handle closing, minimized windows, destroyed views, navigation and stale state. Give settings its own capability only as necessary. Do not copy editor grants to new windows.

## Tray, menu and exit

Enable `tauri` feature `tray-icon` for desktop. Call this helper from setup. Provide an actual default icon. Handle menu activation on Linux where click events vary. Use a macOS template icon where appropriate.

```rust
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
```

Route Quit, window close, OS exit and updates through a shared save/cancel flow. Distinguish hide-to-tray from termination. Keep a reachable exit action even when the tray is unavailable. Test hidden, minimized, already visible and closed states independently. Test production launches on Windows, Linux tray dependencies and macOS activation.

The small tray helper above only restores a live editor. For a runnable close barrier, native Quit and Restart, use [lifecycle and jobs](lifecycle-and-jobs.md). Keep a non-tray path to exit.

## Sidecar

Audit binary provenance, digest, signing and supported targets. Bundle only trusted executables. Use a target suffix on disk such as `binaries/formatter-x86_64-pc-windows-msvc.exe`, `binaries/formatter-aarch64-apple-darwin`, `binaries/formatter-x86_64-apple-darwin` or `binaries/formatter-x86_64-unknown-linux-gnu`. Match the actual build target.

```json
{
  "bundle": { "externalBin": ["binaries/formatter"] }
}
```

Prefer a fixed Rust operation using `tauri_plugin_shell::ShellExt` with `app.shell().sidecar("formatter")?`. Pass fixed arguments as separate values. No JS shell grant is needed. Authorize the wrapper with the app manifest. Avoid passing user text as options or interpreter input. Use a controlled working directory and environment. Limit concurrency, time and output, drain both streams, check status, terminate on cancellation and reap children. Avoid collecting unbounded output.

For a deliberately direct JS interface, the name in `Command.sidecar` and the capability must match `bundle.externalBin` exactly. This independent example fixes the version argument. In shell 2.6.0 the plugin can substitute fixed arguments and ignore surplus array positions. A resolved promise does not imply the supplied argument was forwarded. The JS caller can still set `cwd` and `env`. Use direct JS only when that freedom is acceptable. For a strict policy expose a Rust command without free-form launch options, clear inherited secrets, set a controlled environment and working directory, and grant no direct JS execution.

Test the actual argv with a harmless fixture reporting only its test arguments, a synthetic variable and test working directory. Check that unexpected input never reaches the program. Require rejection only where the Rust wrapper promises rejection. Never dump a real environment. [Argument handling](https://docs.rs/crate/tauri-plugin-shell/2.6.0/source/src/scope.rs) · [Process options](https://docs.rs/crate/tauri-plugin-shell/2.6.0/source/src/commands.rs)

```json
{
  "identifier": "formatter-version",
  "platforms": ["linux", "windows", "macOS"],
  "webviews": ["main"],
  "permissions": [{
    "identifier": "shell:allow-execute",
    "allow": [{ "name": "binaries/formatter", "sidecar": true, "args": ["--version"] }]
  }]
}
```

Call `Command.sidecar('binaries/formatter', ['--version']).execute()` from `@tauri-apps/plugin-shell`. Use `shell:allow-spawn` only for a separately reviewed spawn operation. For ordinary executables specify `name` and `cmd` pointing to the intended program. Match arguments in order. Never expose a general interpreter, package manager or unrestricted argument vector as a convenience.

## Deep links

Use the deep-link plugin. For an existing single-instance desktop app on Windows and Linux enable the single-instance plugin's `deep-link` feature, register it first and then register deep-link. If the app accepts multiple instances handle the new process explicitly.

```json
{
  "plugins": {
    "deep-link": {
      "desktop": { "schemes": ["sampleeditor"] },
      "mobile": [{ "scheme": ["sampleeditor"], "appLink": false }]
    }
  }
}
```

Import `tauri_plugin_deep_link::DeepLinkExt`. Register `app.deep_link().on_open_url(...)` for later deliveries and check `app.deep_link().get_current()?` on startup. Deduplicate races and queue only validated actions until the UI is ready. Custom schemes can be invoked externally. Verify association files and platform signing for universal or app links.

Parse into a URL type. Require an exact scheme, host, port policy, route and allowed query fields. Reject malformed or repeated parameters and unexpected credentials. Validate OAuth state and expiry for callbacks. Never log whole URLs or turn a link directly into a filesystem, shell or updater operation. Check runtime-registered schemes and forwarded arguments separately.

For active content, read [protocol classification and navigation](architecture-and-isolation.md) before registering a handler. Do not serve arbitrary HTML under a privileged local scheme.

## Protocols

Prefer [scoped assets](files-and-network.md) for private local media. For a custom scheme use `register_uri_scheme_protocol` or its asynchronous counterpart. Define the allowed origins, methods, normalized paths, response bounds, content type and error policy. Keep private responses out of shared caches. Test platform-specific scheme mapping and reject unexpected origins before access.

[Window creation](https://docs.rs/tauri/2.13.0/tauri/webview/struct.WebviewWindowBuilder.html) · [Tray](https://v2.tauri.app/learn/system-tray/) · [Sidecar](https://v2.tauri.app/develop/sidecar/) · [Deep links](https://v2.tauri.app/plugin/deep-linking/) · [Protocols](https://docs.rs/tauri/2.13.0/tauri/struct.Builder.html)
