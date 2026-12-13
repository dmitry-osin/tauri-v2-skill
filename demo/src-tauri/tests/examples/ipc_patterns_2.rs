#[derive(serde::Serialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
enum Progress {
    Advanced { percent: u8 },
    Complete,
}

#[tauri::command]
async fn demo_progress(on_event: tauri::ipc::Channel<Progress>) -> Result<(), &'static str> {
    for percent in [25, 50, 75] {
        on_event
            .send(Progress::Advanced { percent })
            .map_err(|_| "receiver_closed")?;
    }
    on_event
        .send(Progress::Complete)
        .map_err(|_| "receiver_closed")
}
