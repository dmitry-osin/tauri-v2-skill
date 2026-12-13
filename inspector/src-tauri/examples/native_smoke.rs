//! Test-only WebView probes for development and embedded builds.
use std::{
    collections::HashSet,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tauri::{webview::PageLoadEvent, AppHandle, Manager};

const CHECK: &str = r##"(() => {
  const button = document.querySelector("button");
  const rows = [...document.querySelectorAll("li")];
  if (!button || button.disabled || rows.length !== 3) return 0;
  if (document.querySelector(".failed")) return -1;
  const label = document.querySelector("#label")?.textContent;
  if (label !== "__LABEL__") return -1;
  const expected = label === "main"
    ? ["UTF-8 bytes · 2", "Scope denied", "Size limit exceeded"]
    : ["ACL denied", "ACL denied", "ACL denied"];
  if (rows.some((row, i) => row.lastChild?.textContent !== expected[i])) return -1;
  if (window.__checkedRows === undefined) {
    window.__checkedRows = rows[0];
    button.click();
    return 0;
  }
  return window.__checkedRows === rows[0] ? 0 : 1;
})()"##;

fn check(app: &AppHandle, label: &str) -> Result<(), String> {
    let view = app.get_webview_window(label).ok_or("missing webview")?;
    let script = CHECK.replace("__LABEL__", label);
    for _ in 0..100 {
        thread::sleep(Duration::from_millis(150));
        let (tx, rx) = mpsc::channel();
        view.eval_with_callback(&script, move |value| {
            let _ = tx.send(value);
        })
        .map_err(|e| e.to_string())?;
        let result = rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        match result.trim_matches('"') {
            "1" => return Ok(()),
            "-1" => return Err(format!("unexpected IPC result for {label}")),
            _ => continue,
        }
    }
    Err(format!("timeout waiting for {label}"))
}

fn check_pages(app: &AppHandle, pages: mpsc::Receiver<String>) -> Result<(), String> {
    // WebKit can queue an early eval without retaining its callback.
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut pending = HashSet::from(["main", "preview"]);
    while !pending.is_empty() {
        let label = pages
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|err| format!("waiting for page load {pending:?}: {err}"))?;
        pending.remove(label.as_str());
    }
    check(app, "main")?;
    check(app, "preview")
}

fn main() {
    let expected = if tauri::is_dev() { "dev" } else { "embedded" };
    assert_eq!(std::env::var("INSPECTOR_MODE").as_deref(), Ok(expected));
    let (loaded, pages) = mpsc::channel();
    let app = inspector_sample::builder()
        .on_page_load(move |view, payload| {
            if matches!(payload.event(), PageLoadEvent::Finished) {
                let _ = loaded.send(view.label().to_owned());
            }
        })
        .build(tauri::generate_context!())
        .expect("native smoke build");
    let (tx, rx) = mpsc::channel();
    let mut pages = Some(pages);
    let code = app.run_return(move |handle, event| {
        if let tauri::RunEvent::Ready = event {
            let Some(pages) = pages.take() else { return };
            let handle = handle.clone();
            let tx = tx.clone();
            thread::spawn(move || {
                let result = check_pages(&handle, pages);
                let _ = tx.send(result);
                handle.exit(0);
            });
        }
    });
    assert_eq!(code, 0);
    rx.try_recv()
        .expect("premature exit")
        .expect("WebView checks");
}
