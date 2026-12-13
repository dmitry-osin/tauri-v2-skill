#[derive(Default)]
struct Counter(std::sync::Mutex<u32>);

#[tauri::command]
fn increment(state: tauri::State<'_, Counter>) -> Result<u32, &'static str> {
    let mut count = state.inner().0.lock().map_err(|_| "state_unavailable")?;
    *count = count.checked_add(1).ok_or("overflow")?;
    Ok(*count)
}
