fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "load_settings",
            "save_settings",
            "connect_mock",
            "disconnect_mock",
            "workbench_list_projects",
            "workbench_project_state",
            "workbench_list_directory",
            "workbench_read_document",
            "workbench_export_document_pair",
            "workbench_create_project",
            "workbench_save_document",
            "workbench_rename_document",
            "workbench_delete_document",
            "workbench_import_document_pair",
            "workbench_save_editor_session",
            "workbench_save_layout",
            "workbench_save_recovery_buffer",
            "workbench_discard_recovery_buffer",
        ]),
    ))
    .expect("Studio Tauri build configuration");
}
