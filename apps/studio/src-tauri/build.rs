fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "load_settings",
            "save_settings",
            "connect_mock",
            "disconnect_mock",
        ]),
    ))
    .expect("Studio Tauri build configuration");
}
