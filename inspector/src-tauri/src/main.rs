#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
fn main() {
    inspector_sample::builder()
        .run(tauri::generate_context!())
        .expect("Inspector failed");
}
