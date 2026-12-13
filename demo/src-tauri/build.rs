fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&["greet", "version"]);
    let attributes = tauri_build::Attributes::new().app_manifest(manifest);
    tauri_build::try_build(attributes).expect("Tauri build configuration failed");
}
