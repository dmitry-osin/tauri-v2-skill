fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&[
        "desk_view",
        "open_note",
        "commit_note",
        "pick_save",
        "save_note",
        "next_action",
        "close_note",
        "export_copy",
        "set_wrap",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("desk manifest");
}
