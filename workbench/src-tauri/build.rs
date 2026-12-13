fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&[
        "session_view",
        "edit_note",
        "run_job",
        "cancel_job",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("invalid workbench manifest");
}
