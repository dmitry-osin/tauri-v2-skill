use crate::session::{lock, Intent, Notes, Outcome, Request, Session, Shared};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult};

pub struct Store {
    path: PathBuf,
    writer: File,
}

fn load(path: &Path) -> io::Result<Notes> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Notes::default()),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    file.take(1025).read_to_end(&mut bytes)?;
    if bytes.len() > 1024 {
        return Err(io::Error::other("invalid local snapshot"));
    }
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

fn save(path: &Path, notes: Notes) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("invalid store"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp, &notes)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

pub fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let dir = app.path().app_local_data_dir()?;
    std::fs::create_dir_all(&dir)?;
    let writer = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("session.lock"))?;
    writer.try_lock()?;
    let path = dir.join("session-v1.json");
    let notes = load(&path)?;
    app.manage(Arc::new(Mutex::new(Session::new(notes))));
    app.manage(Store { path, writer });
    if tray(app).is_err() {
        eprintln!("Tray unavailable, use window close");
    }
    Ok(())
}

fn tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::MenuBuilder;
    use tauri::tray::TrayIconBuilder;
    let menu = MenuBuilder::new(app)
        .text("show", "Open")
        .text("restart", "Restart")
        .text("quit", "Quit")
        .build()?;
    let mut tray = TrayIconBuilder::new().menu(&menu);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_menu_event(|app, event| match event.id.as_ref() {
        "show" => show(app),
        "quit" => {
            request(app, Intent::Quit);
        }
        "restart" => {
            request(app, Intent::Restart);
        }
        _ => {}
    })
    .build(app)?;
    Ok(())
}

fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window
            .unminimize()
            .and_then(|_| window.show())
            .and_then(|_| window.set_focus());
    }
}

fn drain(state: &Shared) -> Outcome<()> {
    for _ in 0..100 {
        if !lock(state)?.busy() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err("worker_timeout")
}

fn decide(notes: Option<Notes>, choice: MessageDialogResult, path: &Path) -> Outcome<bool> {
    let Some(data) = notes else {
        return Ok(true);
    };
    match choice {
        MessageDialogResult::Yes => save(path, data).map(|_| true).map_err(|_| "save_failed"),
        MessageDialogResult::No => Ok(true),
        _ => Ok(false),
    }
}

fn confirm(app: &AppHandle, snapshot: Option<Notes>, intent: Intent) -> Outcome<bool> {
    drain(&app.state::<Shared>())?;
    if snapshot.is_none() {
        return Ok(true);
    }
    let title = match intent {
        Intent::Quit => "Quit application",
        Intent::Restart => "Restart application",
    };
    let choice = app.dialog().message("Save changes to both notes?\nChoose Yes to save, No to discard changes, or Cancel to keep working.")
        .title(title)
        .buttons(MessageDialogButtons::YesNoCancel)
        .blocking_show_with_result();
    decide(snapshot, choice, &app.state::<Store>().path)
}

fn complete(app: AppHandle, snapshot: Option<Notes>, intent: Intent) {
    let answer = confirm(&app, snapshot, intent).and_then(|ok| {
        if ok && intent == Intent::Restart {
            // The replacement process may start before this process has exited.
            app.state::<Store>()
                .writer
                .unlock()
                .map_err(|_| "unlock_failed")?;
        }
        Ok(ok)
    });
    let ok = answer == Ok(true);
    let state = app.state::<Shared>();
    let result = lock(&state).and_then(|mut s| s.resolve(ok));
    if answer.is_err() || result.is_err() {
        show(&app);
        app.dialog()
            .message("Shutdown cancelled. Check write access and try again.")
            .blocking_show();
        return;
    }
    if !ok {
        show(&app);
        return;
    }
    match intent {
        Intent::Quit => app.exit(0),
        Intent::Restart => app.request_restart(),
    }
}

// Return true only for the final exit event after the barrier has committed.
pub fn request(app: &AppHandle, intent: Intent) -> bool {
    let Some(state) = app.try_state::<Shared>() else {
        return false;
    };
    let decision = lock(&state).map(|mut s| s.request());
    match decision {
        Ok(Request::Approved) => true,
        Ok(Request::Begin(snapshot)) => {
            let handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || complete(handle, snapshot, intent));
            false
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use MessageDialogResult::{Cancel, No, Yes};

    #[test]
    fn cancel_discard_and_save_have_distinct_effects() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.json");
        let value = Notes { revisions: [7, 2] };
        assert_eq!(decide(Some(value), Cancel, &path), Ok(false));
        assert_eq!(decide(Some(value), No, &path), Ok(true));
        assert!(!path.exists());
        assert_eq!(decide(Some(value), Yes, &path), Ok(true));
        assert_eq!(load(&path).unwrap(), value);
        save(&path, Notes::default()).unwrap();
        assert_eq!(load(&path).unwrap(), Notes::default());
    }

    #[test]
    fn corrupt_state_is_preserved_and_failed_save_blocks_exit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.json");
        std::fs::write(&path, b"incomplete").unwrap();
        assert!(load(&path).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"incomplete");
        assert_eq!(
            decide(Some(Notes::default()), Yes, dir.path()),
            Err("save_failed")
        );
    }
}
