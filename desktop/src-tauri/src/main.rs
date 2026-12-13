#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desktop;
mod editor;
mod files;
mod store;
mod watch;

use desktop::Shell;
use editor::{Editor, Stamp, View};
use std::path::PathBuf;
use std::sync::{atomic::Ordering, Mutex};
use tauri::{AppHandle, Manager, RunEvent, Runtime, Webview};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult};

type ResultCode<T> = Result<T, &'static str>;

struct Permit<R: Runtime>(AppHandle<R>);
impl<R: Runtime> Drop for Permit<R> {
    fn drop(&mut self) {
        self.0.state::<Shell>().busy.store(false, Ordering::Release);
    }
}

async fn worker<R: Runtime, T: Send + 'static>(
    app: AppHandle<R>,
    webview: Webview<R>,
    task: impl FnOnce(&AppHandle<R>) -> ResultCode<T> + Send + 'static,
) -> ResultCode<T> {
    if webview.label() != "main" {
        return Err("denied");
    }
    if app.state::<Shell>().busy.swap(true, Ordering::AcqRel) {
        return Err("busy");
    }
    let guard = Permit(app);
    tauri::async_runtime::spawn_blocking(move || {
        let handle = &guard.0;
        let result = task(handle);
        if matches!(result,Err(code) if code!="cancelled") {
            if let Ok(mut e) = handle.state::<Mutex<Editor>>().lock() {
                e.store.log(store::Event::Error);
            }
        }
        result
    })
    .await
    .map_err(|_| "worker")?
}

fn edit<R: Runtime, T>(
    app: &AppHandle<R>,
    op: impl FnOnce(&mut Editor) -> ResultCode<T>,
) -> ResultCode<T> {
    let state = app.state::<Mutex<Editor>>();
    let mut editor = state.lock().map_err(|_| "state")?;
    op(&mut editor)
}

fn approve<R: Runtime>(app: &AppHandle<R>, message: &str) -> ResultCode<()> {
    let choice = app
        .dialog()
        .message(message)
        .title("Desk Notes")
        .buttons(MessageDialogButtons::YesNo)
        .blocking_show_with_result();
    if matches!(choice, MessageDialogResult::Yes) {
        Ok(())
    } else {
        Err("cancelled")
    }
}

fn discard<R: Runtime>(app: &AppHandle<R>, stamp: Stamp) -> ResultCode<()> {
    if edit(app, |e| e.check(stamp))? {
        approve(
            app,
            "Discard unsaved changes and delete the draft? Choose No to save them first.",
        )?;
    }
    Ok(())
}

fn choose<R: Runtime>(app: &AppHandle<R>, save: bool) -> ResultCode<PathBuf> {
    let picker = app
        .dialog()
        .file()
        .add_filter("Markdown", &["md", "markdown"]);
    let selected = if save {
        picker.set_file_name("note.md").blocking_save_file()
    } else {
        picker.blocking_pick_file()
    };
    selected
        .ok_or("cancelled")?
        .into_path()
        .map_err(|_| "unsupported_file")
}

fn check_delivery<R: Runtime>(app: &AppHandle<R>, token: Option<u32>) -> ResultCode<()> {
    let Some(id) = token else { return Ok(()) };
    let shell = app.state::<Shell>();
    if !shell.inbox.lock().map_err(|_| "state")?.current(id) {
        return Err("cancelled");
    }
    Ok(())
}

fn document_changed<R: Runtime>(app: &AppHandle<R>) {
    if let Ok(mut inbox) = app.state::<Shell>().inbox.lock() {
        inbox.document_changed();
    }
}

fn proposed<R: Runtime>(app: &AppHandle<R>) -> ResultCode<PathBuf> {
    let path = app
        .state::<Shell>()
        .inbox
        .lock()
        .map_err(|_| "state")?
        .take_path()
        .ok_or("cancelled")?;
    approve(
        app,
        &format!(
            "Open this file from an external request?\n\n{}",
            path.display()
        ),
    )?;
    Ok(path)
}

#[tauri::command]
async fn desk_view<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    fence: Option<Stamp>,
    probe: Option<(u32, [u32; 4])>,
) -> ResultCode<View> {
    worker(app, webview, move |h| {
        edit(h, |e| match probe {
            Some((picker, operation)) => e.probe_picker(picker, operation),
            None => e.snapshot(fence),
        })
    })
    .await
}
#[tauri::command]
async fn open_note<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    menu: Option<u32>,
    stamp: Stamp,
    kind: String,
    operation: [u32; 4],
) -> ResultCode<View> {
    worker(app, webview, move |h| {
        let shell = h.state::<Shell>();
        let _dialog = shell.dialog(menu)?;
        edit(h, |e| e.check_write(stamp))?;
        let path = match kind.as_str() {
            "new" => None,
            "open" => Some(choose(h, false)?),
            "incoming" => Some(proposed(h)?),
            _ => return Err("invalid_action"),
        };
        discard(h, stamp)?;
        edit(h, |e| {
            e.open(stamp, path)?;
            document_changed(h);
            e.operation = Some(operation);
            Ok(e.view())
        })
    })
    .await
}
#[tauri::command]
async fn commit_note<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    stamp: Stamp,
    text: String,
    operation: [u32; 4],
) -> ResultCode<(Stamp, bool)> {
    worker(app, webview, move |h| {
        edit(h, |e| {
            let next = e.commit(stamp, text)?;
            e.operation = Some(operation);
            Ok((next, e.check(next)?))
        })
    })
    .await
}
// A null stamp selects an independent export. The path never crosses IPC.
#[tauri::command]
async fn pick_save<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    menu: Option<u32>,
    stamp: Option<Stamp>,
    operation: [u32; 4],
    picker: u32,
    retire: Option<u32>,
) -> ResultCode<()> {
    worker(app, webview, move |h| {
        let valid = check_delivery(h, menu);
        edit(h, |e| e.admit_after(picker, stamp, retire))?;
        // Consume an admitted picker even when Quit has superseded the menu item.
        valid?;
        let shell = h.state::<Shell>();
        let _dialog = shell.dialog(menu)?;
        let path = choose(h, true)?;
        edit(h, |e| e.remember_choice(operation, stamp, path))
    })
    .await
}

#[tauri::command]
async fn export_copy<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    text: String,
    operation: [u32; 4],
) -> ResultCode<()> {
    worker(app, webview, move |h| {
        let (path, data) = edit(h, |e| {
            Ok((e.take_choice(operation, true)?, e.export_bytes(&text)?))
        })?;
        files::replace(&path, None, &data)
    })
    .await
}

#[tauri::command]
async fn save_note<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    menu: Option<u32>,
    stamp: Stamp,
    as_new: bool,
    pending: Option<String>,
    operation: [u32; 4],
) -> ResultCode<View> {
    worker(app, webview, move |h| {
        // A user-confirmed picker is already in progress. Guard only a direct save.
        if !as_new && !edit(h, |e| Ok(e.needs_picker()))? {
            check_delivery(h, menu)?;
        }
        edit(h, |e| {
            e.check_write(stamp)?;
            let path = if as_new || e.needs_picker() {
                Some(e.take_choice(operation, false)?)
            } else {
                None
            };
            let switched = path.is_some();
            e.save_current(stamp, path, pending)?;
            if switched {
                document_changed(h);
            }
            e.operation = Some(operation);
            Ok(e.view())
        })
    })
    .await
}
#[derive(serde::Serialize)]
struct Pulse {
    wrap: bool,
    wrap_revision: u32,
    external: bool,
    native: bool,
    action: Option<&'static str>,
    delivery: Option<u32>,
    shortcut: bool,
    available: bool,
}

#[tauri::command]
async fn next_action<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    ack: Option<u32>,
) -> ResultCode<Pulse> {
    worker(app, webview, move |h| {
        let shell = h.state::<Shell>();
        let (external, native, wrap, wrap_revision) = edit(h, |e| {
            Ok((e.scan(false), e.native(), e.wrap(), e.wrap_revision))
        })?;
        let (action, delivery) = shell.inbox.lock().map_err(|_| "state")?.poll(ack);
        Ok(Pulse {
            wrap,
            wrap_revision,
            external,
            native,
            action,
            delivery,
            shortcut: shell.shortcut.load(Ordering::Acquire),
            available: shell.available.load(Ordering::Acquire),
        })
    })
    .await
}
#[tauri::command]
async fn set_wrap<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    value: bool,
    expected: u32,
) -> ResultCode<()> {
    worker(app, webview, move |h| {
        edit(h, |e| e.set_wrap(value, expected))
    })
    .await
}
fn exit<R: Runtime>(app: &AppHandle<R>) {
    app.state::<Shell>().approved.store(true, Ordering::Release);
    app.exit(0);
}

// A native-only escape hatch. Never discard an existing checkpoint here.
fn emergency_exit<R: Runtime>(app: &AppHandle<R>) {
    if app.state::<Shell>().busy.swap(true, Ordering::AcqRel) {
        return;
    }
    let guard = Permit(app.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let handle = &guard.0;
        if approve(handle, "Quit without saving? You may lose changes in this window. The last draft on disk will remain.").is_ok() {
            if let Ok(mut editor) = handle.state::<Mutex<Editor>>().lock() {
                editor.finish();
            }
            exit(handle);
        }
    });
}

fn close_checked<R: Runtime>(h: &AppHandle<R>, stamp: Stamp) -> ResultCode<()> {
    let frame = h
        .get_webview_window("main")
        .and_then(|w| desktop::capture(&w));
    let result = edit(h, |e| {
        if frame.is_some_and(|f| e.store.save_frame(f).is_err()) {
            e.store.log(store::Event::Error);
            eprintln!("Window geometry unavailable");
        }
        e.close(stamp)
    });
    if result != Err("recovery_failed") {
        return result;
    }
    approve(
        h,
        "Could not delete the draft. It may reappear on startup. Quit anyway?",
    )?;
    edit(h, |e| {
        e.check(stamp)?;
        e.finish();
        Ok(())
    })
}

#[tauri::command]
async fn close_note<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    stamp: Stamp,
    pending: bool,
    preserve: Option<bool>,
) -> ResultCode<()> {
    worker(app, webview, move |h| {
        let recovery = edit(h, |e| { e.check(stamp)?; Ok(e.store.degraded) })?;
        if recovery || preserve == Some(true) {
            approve(h,"Close without deleting the draft? Any draft on disk will remain in your profile. Make sure you have saved the text you need separately.")?;
            edit(h, |e| e.finish_preserving(stamp))?;
            exit(h);
            return Ok(());
        }
        if pending || edit(h, |e| e.check(stamp))? {
            approve(h,"Close without saving and delete the draft? To save a copy, choose No, then Save As…")?;
        }
        close_checked(h,stamp)?;
        exit(h);
        Ok(())
    }).await
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let dir = app.path().app_local_data_dir()?;
    store::prepare(&dir)?;
    let lease = store::private_file(&dir.join("desk.lock"))?;
    lease.try_lock()?;
    app.manage(lease);
    let store = if std::env::var("DESK_NOTES_SESSION_ONLY").as_deref() == Ok("1") {
        store::Store::memory(&dir)
    } else {
        store::Store::open(&dir)
    }
    .map_err(std::io::Error::other)?;
    if let (Some(w), Some(f)) = (app.get_webview_window("main"), store.frame()) {
        desktop::restore(&w, f);
    }
    app.manage(Mutex::new(
        Editor::new(store).map_err(std::io::Error::other)?,
    ));
    desktop::arguments(
        &app.state::<Shell>(),
        std::env::args_os(),
        &std::env::current_dir()?,
    );
    desktop::install(app)?;
    Ok(())
}

fn register<R: Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder
        .manage(Shell::default())
        .invoke_handler(tauri::generate_handler![
            desk_view,
            open_note,
            commit_note,
            pick_save,
            save_note,
            next_action,
            close_note,
            export_copy,
            set_wrap
        ])
}

fn main() {
    let app = register(tauri::Builder::default())
        .plugin(tauri_plugin_single_instance::init(desktop::forwarded))
        .plugin(tauri_plugin_dialog::init())
        .setup(setup)
        .on_window_event(|w, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if !w.state::<Shell>().approved.load(Ordering::Acquire) {
                    api.prevent_close();
                    desktop::enqueue(w.app_handle(), "close");
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("Desk Notes initialization failed");
    app.run(|app, event| match event {
        RunEvent::ExitRequested { api, .. }
            if !app.state::<Shell>().approved.load(Ordering::Acquire) =>
        {
            api.prevent_exit();
            desktop::enqueue(app, "close");
        }
        #[cfg(target_os = "macos")]
        RunEvent::Opened { urls } => {
            if let Ok(mut q) = app.state::<Shell>().inbox.lock() {
                for url in urls
                    .iter()
                    .take(12)
                    .filter(|u| u.scheme() == "file" && u.host_str().is_none())
                {
                    if let Ok(path) = url.to_file_path() {
                        q.file(path);
                    }
                }
            }
        }
        _ => {}
    });
}

#[cfg(test)]
mod grants {
    use super::*;
    use serde_json::{json, Value};
    use tauri::{
        ipc::{CallbackFn, InvokeBody},
        test::{get_ipc_response, mock_builder, INVOKE_KEY},
        webview::InvokeRequest,
        WebviewWindowBuilder,
    };

    fn local() -> &'static str {
        if tauri::is_dev() {
            "http://localhost:5193/"
        } else if cfg!(windows) {
            "http://tauri.localhost/"
        } else {
            "tauri://localhost/"
        }
    }

    fn call(label: &str, url: &str, cmd: &str, body: Value) -> Result<Value, Value> {
        invoke_with_guard(label, url, cmd, body, false)
    }

    fn invoke_with_guard(
        label: &str,
        url: &str,
        cmd: &str,
        body: Value,
        busy: bool,
    ) -> Result<Value, Value> {
        let dir = tempfile::tempdir().unwrap();
        let db = store::Store::memory(dir.path()).unwrap();
        let app = register(mock_builder())
            .manage(Mutex::new(Editor::new(db).unwrap()))
            .build(tauri::generate_context!(test = true))
            .unwrap();
        app.state::<Shell>().busy.store(busy, Ordering::Release);
        if cmd == "next_action" && body["ack"] == 0 {
            app.state::<Shell>().inbox.lock().unwrap().action("open");
        }
        let w = WebviewWindowBuilder::new(&app, label, Default::default())
            .build()
            .unwrap();
        let request = InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: url.parse().unwrap(),
            body: InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        };
        get_ipc_response(&w, request).map(|r| r.deserialize().unwrap())
    }

    #[test]
    fn probe_cannot_retire_a_stamp_during_a_native_dialog() {
        let body = json!({"fence":{"id":0,"revision":0}});
        let denied = invoke_with_guard("main", local(), "desk_view", body.clone(), true);
        assert_eq!(denied, Err(json!("busy")));
        let allowed = call("main", local(), "desk_view", body.clone()).unwrap();
        assert_eq!(allowed["retired"], body["fence"]);
        assert_eq!(allowed["stamp"]["revision"], 1);
    }

    #[test]
    fn picker_probes_preserve_the_document_fence() {
        let args = json!({"fence":{"id":0,"revision":0},"probe":[1,[1,2,3,4]]});
        assert_eq!(
            invoke_with_guard("main", local(), "desk_view", args.clone(), true),
            Err(json!("busy"))
        );
        let v = call("main", local(), "desk_view", args).unwrap();
        assert_eq!(v["stamp"], json!({"id":0,"revision":0}));
        assert_eq!(v["chosen"], false);
        assert_eq!(v["picker"], 1);
    }

    #[test]
    fn view_serializes_storage_and_document_contract() {
        let v = call("main", local(), "desk_view", json!({})).unwrap();
        for key in [
            "volatile",
            "needs_picker",
            "degraded",
            "chosen",
            "dirty",
            "wrap",
            "recovered",
            "external",
            "native",
            "recovery_pending",
            "frame_invalid",
            "format_conflict",
        ] {
            assert!(v[key].is_boolean(), "{key}");
        }
        assert_eq!(v["volatile"], true);
        assert_eq!(v["wrap_revision"], 0);
        assert_eq!(v["needs_picker"], true);
        assert_eq!(v["degraded"], false);
        assert_eq!(v["stamp"], json!({"id":0,"revision":0}));
        for key in ["operation", "retired"] {
            assert_eq!(v.get(key), Some(&Value::Null));
        }
        let v = call(
            "main",
            local(),
            "open_note",
            json!({"stamp":v["stamp"],"kind":"new","operation":[1,2,3,4]}),
        )
        .unwrap();
        assert_eq!(v["operation"], json!([1, 2, 3, 4]));
    }

    #[test]
    fn pulse_delivers_a_numbered_action() {
        let v = call("main", local(), "next_action", json!({"ack":0})).unwrap();
        assert_eq!(
            v,
            json!({"action":"open","delivery":1,"wrap":true,"wrap_revision":0,
            "external":false,"native":false,"shortcut":false,"available":false})
        );
    }

    #[test]
    fn wrap_requires_the_current_version() {
        for args in [
            json!({"value":false}),
            json!({"value":true,"expected":null}),
            json!({"value":true,"expected":1}),
        ] {
            assert!(call("main", local(), "set_wrap", args).is_err());
        }
    }

    #[test]
    fn local_main_reads_initial_note() {
        let v = call("main", local(), "desk_view", json!({})).unwrap();
        assert_eq!(v["text"], "");
        assert_eq!(v["dirty"], false);
    }

    #[test]
    fn unlisted_webview_rejected_by_acl() {
        let err = call("preview", local(), "desk_view", json!({})).unwrap_err();
        assert!(err.to_string().contains("not allowed"), "{err}");
    }

    #[test]
    fn remote_origin_rejected_by_acl() {
        let err = call("main", "https://example.invalid/", "desk_view", json!({})).unwrap_err();
        assert!(err.to_string().contains("not allowed"), "{err}");
    }

    #[test]
    fn checkpoint_arguments_reach_the_editor() {
        let args = json!({"stamp":{"id":0,"revision":0},"text":"draft","operation":[1,2,3,4]});
        let reply = call("main", local(), "commit_note", args).unwrap();
        assert_eq!(reply, json!([{"id":0,"revision":1},true]));
    }

    #[test]
    fn other_commands_decode_their_payloads() {
        let stamp = json!({"id":0,"revision":0});
        let op = json!([1, 2, 3, 4]);
        let fresh = call(
            "main",
            local(),
            "open_note",
            json!({"stamp":stamp,"kind":"new","operation":op}),
        )
        .unwrap();
        assert_eq!(fresh["stamp"]["id"], 1);
        assert!(call(
            "main",
            local(),
            "set_wrap",
            json!({"value":false,"expected":0})
        )
        .is_ok());
        let next = call("main", local(), "next_action", json!({"ack":1})).unwrap();
        assert_eq!(next["action"], Value::Null);
        let export = call(
            "main",
            local(),
            "export_copy",
            json!({"text":"test","operation":op}),
        );
        assert_eq!(export, Err(json!("choose_file")));
        let pick = call(
            "main",
            local(),
            "pick_save",
            json!({"stamp":{"id":3,"revision":0},"operation":op,"picker":1}),
        );
        assert_eq!(pick, Err(json!("stale")));
    }

    #[test]
    fn retired_menu_delivery_never_starts_a_dialog_or_switch() {
        let payload = json!({"menu":42,"operation":[1,2,3,4],"stamp":{"id":0,"revision":0}});
        let mut open = payload.clone();
        open["kind"] = json!("new");
        assert_eq!(
            call("main", local(), "open_note", open),
            Err(json!("cancelled"))
        );
        let mut pick = payload;
        pick["picker"] = json!(1);
        assert_eq!(
            call("main", local(), "pick_save", pick),
            Err(json!("cancelled"))
        );
    }

    #[test]
    fn optional_arguments_reject_wrong_types_before_worker_admission() {
        let stamp = json!({"id":0,"revision":0});
        let op = json!([1, 2, 3, 4]);
        for (cmd, key, mut args, value) in [
            ("desk_view", "fence", json!({}), stamp.clone()),
            (
                "open_note",
                "menu",
                json!({"stamp":stamp,"kind":"new","operation":op}),
                json!(1),
            ),
            (
                "pick_save",
                "menu",
                json!({"operation":op,"picker":1}),
                json!(1),
            ),
            (
                "save_note",
                "menu",
                json!({"stamp":stamp,"asNew":false,"operation":op}),
                json!(1),
            ),
            ("next_action", "ack", json!({}), json!(3)),
            (
                "close_note",
                "preserve",
                json!({"stamp":stamp,"pending":false}),
                json!(true),
            ),
            (
                "save_note",
                "pending",
                json!({"stamp":stamp,"asNew":false,"operation":op}),
                json!("text"),
            ),
            (
                "pick_save",
                "retire",
                json!({"operation":op,"picker":2}),
                json!(1),
            ),
            (
                "pick_save",
                "stamp",
                json!({"operation":op,"picker":1}),
                stamp,
            ),
        ] {
            for valid in [Value::Null, value] {
                args[key] = valid;
                assert_eq!(
                    invoke_with_guard("main", local(), cmd, args.clone(), true),
                    Err(json!("busy"))
                );
            }
            args[key] = json!([]);
            let err = invoke_with_guard("main", local(), cmd, args, true).unwrap_err();
            assert!(err.to_string().contains(key), "{cmd}: {err}");
        }
    }

    #[test]
    fn save_arguments_reach_the_handler_without_a_picker() {
        let mut args = json!({"stamp":{"id":0,"revision":0},"asNew":true,
                              "operation":[1,2,3,4],"pending":"draft"});
        let err = call("main", local(), "save_note", args.clone()).unwrap_err();
        assert_eq!(err, "choose_file");
        args.as_object_mut().unwrap().remove("asNew");
        args["as_new"] = json!(true);
        let err = call("main", local(), "save_note", args).unwrap_err();
        assert!(err.to_string().contains("asNew"), "{err}");
    }
}
