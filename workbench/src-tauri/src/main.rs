#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Mutex;
use tauri::{ipc::JavaScriptChannelId, Manager};
mod lifecycle;
mod session;
use session::{authorize, lock, Intent, Lease, Notes, Outcome, Shared};
use tauri::{ipc::Channel, RunEvent, State, Webview, WindowEvent};

#[tauri::command]
fn session_view<R: tauri::Runtime>(
    webview: Webview<R>,
    state: State<'_, Shared>,
    retire_edit: Option<u32>,
    retire_run: Option<u32>,
) -> Outcome<session::SessionView> {
    authorize(webview.label())?;
    let view = lock(&state)?.inspect(retire_edit, retire_run);
    if !view.covers(retire_edit, retire_run) {
        return Err("invalid_ticket");
    }
    Ok(view)
}

#[tauri::command]
fn edit_note<R: tauri::Runtime>(
    webview: Webview<R>,
    state: State<'_, Shared>,
    index: usize,
    ticket: u32,
) -> Outcome<session::SessionView> {
    authorize(webview.label())?;
    lock(&state)?.apply_edit(index, ticket)
}

#[tauri::command]
fn cancel_job<R: tauri::Runtime>(
    webview: Webview<R>,
    state: State<'_, Shared>,
    id: u32,
) -> Outcome<()> {
    authorize(webview.label())?;
    lock(&state)?.cancel(webview.label(), id)
}

#[derive(serde::Serialize)]
struct Tick {
    id: u32,
    percent: u8,
}

fn process(job: Lease, send: impl Fn(Tick) -> Outcome<()>) -> Outcome<Notes> {
    // Simulated bounded work. The invoke result is the only success signal.
    for step in 0..40 {
        let percent = step * 2 + step / 2;
        job.report(percent)?;
        send(Tick {
            id: job.id,
            percent,
        })?;
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    job.finish()
}

// The same JS channel must use one native counter for the whole page.
#[derive(Default)]
struct Progress(Mutex<Option<Sender>>);

struct Sender {
    key: String,
    channel: Option<Channel<Tick>>,
}

impl Progress {
    fn sender(
        &self,
        key: String,
        bind: impl FnOnce(JavaScriptChannelId) -> Channel<Tick>,
    ) -> Outcome<Channel<Tick>> {
        // A callback identifier is a short serialized u32, never application data.
        if key.len() > 32 {
            return Err("invalid_channel");
        }
        let id = key.parse().map_err(|_| "invalid_channel")?;
        let mut slot = self.0.lock().map_err(|_| "state_unavailable")?;
        if let Some(current) = slot.as_ref() {
            if current.key == key {
                return current.channel.clone().ok_or("receiver_closed");
            }
        }
        let channel = bind(id);
        let previous = slot.replace(Sender {
            key,
            channel: Some(channel.clone()),
        });
        drop(slot);
        drop(previous);
        Ok(channel)
    }

    fn for_job(
        &self,
        key: String,
        bind: impl FnOnce(JavaScriptChannelId) -> Channel<Tick>,
    ) -> Outcome<Option<Channel<Tick>>> {
        match self.sender(key, bind) {
            Err("receiver_closed") => Ok(None),
            result => result.map(Some),
        }
    }

    // A failed send consumed an index. Never restart this key at zero.
    fn disconnect(&self, key: &str) {
        let old = self
            .0
            .lock()
            .ok()
            .and_then(|mut slot| slot.as_mut().filter(|s| s.key == key)?.channel.take());
        drop(old);
    }

    fn release(&self) {
        let previous = self.0.lock().ok().and_then(|mut slot| slot.take());
        drop(previous);
    }
}

#[tauri::command]
async fn run_job<R: tauri::Runtime>(
    webview: Webview<R>,
    state: State<'_, Shared>,
    on_progress: String,
    ticket: u32,
) -> Outcome<Notes> {
    let job = Lease::admit(&state, webview.label(), ticket)?;
    let progress = webview.state::<Progress>();
    let sender = if on_progress == "snapshot" {
        progress.release();
        None
    } else {
        progress.for_job(on_progress.clone(), |id| id.channel_on(webview.clone()))?
    };
    tauri::async_runtime::spawn_blocking(move || {
        process(job, |tick| {
            let Some(sender) = &sender else {
                return Ok(());
            };
            sender.send(tick).map_err(|_| {
                webview.state::<Progress>().disconnect(&on_progress);
                "receiver_closed"
            })
        })
    })
    .await
    .map_err(|_| "worker_failed")?
}

fn register<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder
        .manage(Progress::default())
        .invoke_handler(tauri::generate_handler![
            session_view,
            edit_note,
            run_job,
            cancel_job
        ])
}

fn main() {
    let app = register(tauri::Builder::default())
        .plugin(tauri_plugin_dialog::init())
        .setup(lifecycle::setup)
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                lifecycle::request(window.app_handle(), Intent::Quit);
            }
        })
        .build(tauri::generate_context!())
        .expect("Workbench startup failed. Check the local snapshot and other instances.");
    app.run(|handle, event| {
        if matches!(event, RunEvent::Exit) {
            handle.state::<Progress>().release();
        }
        if let RunEvent::ExitRequested { api, .. } = event {
            if !lifecycle::request(handle, Intent::Quit) {
                api.prevent_exit();
            }
        }
    });
}

#[test]
fn disconnected_client_releases_the_slot() {
    let state = Shared::default();
    let job = Lease::reserve(&state, "main").unwrap();
    let result = process(job, |_| Err("receiver_closed"));
    assert_eq!(result, Err("receiver_closed"));
    assert!(!lock(&state).unwrap().busy());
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
            "http://localhost:5183/"
        } else if cfg!(windows) {
            "http://tauri.localhost/"
        } else {
            "tauri://localhost/"
        }
    }

    fn call(label: &str, url: &str, cmd: &str, body: Value) -> Result<Value, Value> {
        dispatch(Shared::default(), label, url, cmd, body)
    }

    fn dispatch(
        state: Shared,
        label: &str,
        url: &str,
        cmd: &str,
        body: Value,
    ) -> Result<Value, Value> {
        let app = register(mock_builder())
            .manage(state)
            .build(tauri::generate_context!(test = true))
            .unwrap();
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
    fn edit_cannot_reuse_an_applied_ticket_after_remount() {
        let state = Shared::default();
        let edit = || {
            dispatch(
                state.clone(),
                "main",
                local(),
                "edit_note",
                json!({"ticket":1,"index":0}),
            )
        };
        assert_eq!(edit().unwrap()["revisions"], json!([1, 0]));
        assert_eq!(edit(), Err(json!("retired")));
        let view = dispatch(
            state,
            "main",
            local(),
            "session_view",
            json!({"retireEdit":1}),
        )
        .unwrap();
        assert_eq!(view["revisions"], json!([1, 0]));
        assert_eq!(view["lastEdit"], 1);
    }

    #[test]
    fn retired_edit_cannot_displace_the_next_intent() {
        let state = Shared::default();
        let read = || {
            dispatch(
                state.clone(),
                "main",
                local(),
                "session_view",
                json!({"retireEdit":1}),
            )
            .unwrap()
        };
        assert_eq!(read()["lastEdit"], 1);
        let edit = |ticket, index| {
            dispatch(
                state.clone(),
                "main",
                local(),
                "edit_note",
                json!({"ticket":ticket,"index":index}),
            )
        };
        assert_eq!(edit(2, 1).unwrap()["revisions"], json!([0, 1]));
        assert_eq!(edit(1, 0), Err(json!("retired")));
        assert_eq!(read()["lastEdit"], 2);
        assert_eq!(read()["revisions"], json!([0, 1]));
    }

    #[test]
    fn local_main_reads_revisions() {
        let v = call("main", local(), "session_view", json!({})).unwrap();
        assert_eq!(v["revisions"], json!([0, 0]));
    }

    #[test]
    fn unlisted_webview_rejected_by_acl() {
        let err = call("preview", local(), "session_view", json!({})).unwrap_err();
        assert!(err.to_string().contains("not allowed"), "{err}");
    }

    #[test]
    fn remote_origin_rejected_by_acl() {
        let err = call(
            "main",
            "https://example.invalid/",
            "session_view",
            json!({}),
        )
        .unwrap_err();
        assert!(err.to_string().contains("not allowed"), "{err}");
    }

    #[test]
    fn local_edit_reaches_the_registered_command() {
        let v = call("main", local(), "edit_note", json!({"index":1, "ticket":1})).unwrap();
        assert_eq!(v["revisions"], json!([0, 1]));
    }

    #[test]
    fn snapshot_decodes_both_fences_and_prevents_duplicate_edits() {
        let state = Shared::default();
        let invoke = |cmd, args| dispatch(state.clone(), "main", local(), cmd, args);
        let invalid = invoke("session_view", json!({"retireEdit":1,"retireRun":2}));
        assert_eq!(invalid.unwrap_err(), "invalid_ticket");
        let before = invoke("session_view", json!({})).unwrap();
        assert_eq!(before["lastEdit"], 0);
        assert_eq!(before["lastRun"], 0);
        let v = invoke("session_view", json!({"retireEdit":1,"retireRun":1})).unwrap();
        assert_eq!(v["lastEdit"], 1);
        assert_eq!(v["lastRun"], 1);
        assert!(v["activeJob"].is_null());
        let edit = |ticket: u32| invoke("edit_note", json!({"index":0,"ticket":ticket}));
        assert_eq!(edit(1).unwrap_err(), "retired");
        assert_eq!(edit(2).unwrap()["revisions"], json!([1, 0]));
        assert_eq!(edit(2).unwrap_err(), "retired");
        let job = Lease::admit(&state, "main", 2).unwrap();
        assert_eq!(
            invoke("session_view", json!({"retireRun":2})).unwrap()["activeJob"],
            2
        );
        drop(job);
        let v = invoke("session_view", json!({})).unwrap();
        assert!(v["activeJob"].is_null());
        assert_eq!(v["revisions"], json!([1, 0]));
    }

    #[test]
    fn only_a_local_main_request_can_stop_the_active_job() {
        let state = Shared::default();
        let lease = Lease::reserve(&state, "main").unwrap();
        let cancel = |label, url| {
            dispatch(
                state.clone(),
                label,
                url,
                "cancel_job",
                json!({"id":lease.id}),
            )
        };
        for result in [
            cancel("preview", local()),
            cancel("main", "https://example.invalid/"),
        ] {
            let err = result.unwrap_err();
            assert!(err.to_string().contains("not allowed"), "{err}");
            lease.checkpoint().unwrap();
        }
        cancel("main", local()).unwrap();
        assert_eq!(lease.checkpoint(), Err("cancelled"));
    }

    #[test]
    fn snapshot_transport_reports_live_progress_and_allows_cancellation() {
        let state = Shared::default();
        let runner = state.clone();
        let handle = std::thread::spawn(move || {
            dispatch(
                runner,
                "main",
                local(),
                "run_job",
                json!({"ticket":1,"onProgress":"snapshot"}),
            )
        });
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < until && !handle.is_finished() {
            if lock(&state).unwrap().busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let view = dispatch(state.clone(), "main", local(), "session_view", json!({})).unwrap();
        assert_eq!(view["activeJob"], json!(1));
        assert!(view["progress"].as_u64().unwrap() < 100);
        dispatch(
            state.clone(),
            "main",
            local(),
            "cancel_job",
            json!({"id":1}),
        )
        .unwrap();
        assert_eq!(handle.join().unwrap(), Err(json!("cancelled")));
        assert!(!lock(&state).unwrap().busy());
    }

    #[test]
    fn cancel_id_reaches_the_registered_command() {
        let err = call("main", local(), "cancel_job", json!({"id":1})).unwrap_err();
        assert_eq!(err, json!("inactive"));
    }

    #[test]
    fn cancel_rejects_a_misnamed_id_before_dispatch() {
        let err = call("main", local(), "cancel_job", json!({"jobId":1})).unwrap_err();
        assert!(err.to_string().contains("required key id"), "{err}");
    }

    #[test]
    fn wrong_progress_key_fails_before_job_start() {
        let err = call(
            "main",
            local(),
            "run_job",
            json!({"on_progress":null, "ticket":1}),
        )
        .unwrap_err();
        assert!(err.to_string().contains("onProgress"), "{err}");
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;

    fn bind(_: JavaScriptChannelId) -> Channel<Tick> {
        Channel::new(|_| Ok(()))
    }

    #[test]
    fn one_sender_per_page_and_release_on_exit() {
        let session = Progress::default();
        let key = "__CHANNEL__:42";
        let a = session.sender(key.into(), bind).unwrap();
        let b = session
            .sender(key.into(), |_| panic!("duplicate registration"))
            .unwrap();
        assert_eq!(a.id(), b.id());
        let next = session.sender("__CHANNEL__:43".into(), bind).unwrap();
        assert_ne!(a.id(), next.id());
        session.release();
        assert!(session.0.lock().unwrap().is_none());
    }

    #[test]
    fn malformed_channel_cannot_replace_the_active_sender() {
        let session = Progress::default();
        let key = "__CHANNEL__:7";
        let original = session.sender(key.into(), bind).unwrap();
        for bad in [
            "7",
            "__CHANNEL__:-1",
            "__CHANNEL__:4294967296",
            "__CHANNEL__:00000000000000000000000007",
        ] {
            assert!(matches!(
                session.sender(bad.into(), bind),
                Err("invalid_channel")
            ));
        }
        assert_eq!(
            original.id(),
            session.sender(key.into(), bind).unwrap().id()
        );
    }
}

#[test]
fn disconnected_sender_is_not_rebound_for_the_same_key() {
    let stream = Progress::default();
    let key = "__CHANNEL__:27";
    let bind = |_| Channel::new(|_| Ok(()));
    stream.sender(key.into(), bind).unwrap();
    stream.disconnect(key);
    assert!(matches!(
        stream.sender(key.into(), bind),
        Err("receiver_closed")
    ));
    assert!(stream.sender("__CHANNEL__:28".into(), bind).is_ok());
}

#[test]
fn snapshot_tracks_only_the_current_worker_and_cannot_commit() {
    let state = Shared::default();
    let view = || serde_json::to_value(lock(&state).unwrap().inspect(None, None)).unwrap();
    let job = Lease::reserve(&state, "main").unwrap();
    job.report(65).unwrap();
    job.report(33).unwrap();
    assert_eq!(view()["progress"], 65);
    job.report(100).unwrap();
    assert_eq!(view()["progress"], 99);
    assert_eq!(view()["activeJob"], job.id);
    drop(job);
    assert!(view().get("progress").is_none());
    let next = Lease::reserve(&state, "main").unwrap();
    assert_eq!(view()["progress"], 0);
    lock(&state).unwrap().cancel("main", next.id).unwrap();
    assert_eq!(next.report(70), Err("cancelled"));
}

#[test]
fn disconnected_sender_uses_snapshots_without_rebinding() {
    let stream = Progress::default();
    let key = "__CHANNEL__:42";
    stream
        .sender(key.into(), |_| Channel::new(|_| Ok(())))
        .unwrap();
    stream.disconnect(key);
    for _ in 0..2 {
        assert!(stream
            .for_job(key.into(), |_| panic!("rebound"))
            .unwrap()
            .is_none());
    }
    assert!(matches!(
        stream.for_job("bad".into(), |_| panic!("invalid")),
        Err("invalid_channel")
    ));
}
