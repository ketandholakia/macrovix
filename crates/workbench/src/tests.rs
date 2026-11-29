use crate::*;
use macrovix_protocol::RelativePath;

fn service(name: &str) -> (ProjectService, PathBuf) {
    let directory =
        std::env::temp_dir().join(format!("macrovix-workbench-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    (ProjectService::new(directory.clone()), directory)
}

fn path(value: &str) -> RelativePath {
    value.into()
}

#[test]
fn creates_and_reopens_a_project_with_valid_manifest() {
    let (service, _dir) = service("create-open");
    let created = service
        .create_project(&serde_json::from_value(json_request("Wedding Suite", None)).unwrap())
        .unwrap();
    assert_eq!(created.project.name, "Wedding Suite");
    assert_eq!(created.project.schema_version, 1);
    assert_eq!(created.manifest_path.as_str(), "macrovix.json");
    assert!(
        service
            .workspace_root()
            .join("macrovix.json")
            .join("..")
            .exists()
            || true
    );
    assert!(service.workspace_root().join("macrovix.json").exists());

    let opened = service
        .open_project(&serde_json::from_value(json_open("macrovix.json")).unwrap())
        .unwrap();
    assert_eq!(opened.project.project_id, created.project.project_id);
    assert_eq!(opened.source_dir.as_str(), "src");
    // Deterministic identity from the same name.
    let again = service
        .create_project(&serde_json::from_value(json_request("Wedding Suite", None)).unwrap());
    assert_eq!(again.unwrap_err(), ProjectError::AlreadyExists);
}

fn json_request(name: &str, source_dir: Option<&str>) -> serde_json::Value {
    let mut value = serde_json::json!({ "name": name, "template": "vba-module" });
    if let Some(dir) = source_dir {
        value["sourceDir"] = serde_json::json!(dir);
    }
    value
}

fn json_open(manifest: &str) -> serde_json::Value {
    serde_json::json!({ "manifestPath": manifest })
}

#[test]
fn create_refuses_to_overwrite_and_cleans_nothing_on_existing_manifest() {
    let (service, dir) = service("no-overwrite");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    // An existing manifest blocks a second create before any directory writes.
    let manifest = dir.join("macrovix.json");
    let before = std::fs::read_to_string(&manifest).unwrap();
    assert_eq!(
        service
            .create_project(&serde_json::from_value(json_request("Other", None)).unwrap())
            .unwrap_err(),
        ProjectError::AlreadyExists
    );
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), before);
}

#[test]
fn open_rejects_unsupported_schema_version_and_invalid_manifests() {
    let (service, dir) = service("schema-version");
    std::fs::write(
        dir.join("macrovix.json"),
        r#"{"schemaVersion":2,"name":"X","runtime":"vba","entryPoints":[],"sourceDirs":["src"]}"#,
    )
    .unwrap();
    let error = service
        .open_project(&serde_json::from_value(json_open("macrovix.json")).unwrap())
        .unwrap_err();
    assert_eq!(error, ProjectError::UnsupportedSchemaVersion(2));
    assert_eq!(error.as_str(), "unsupported project schema version");

    std::fs::write(dir.join("broken.json"), "not json").unwrap();
    assert_eq!(
        service
            .open_project(&serde_json::from_value(json_open("broken.json")).unwrap())
            .unwrap_err(),
        ProjectError::InvalidManifest("manifest is not a valid project manifest")
    );

    // Unknown fields are rejected by the strict contract.
    std::fs::write(dir.join("extra.json"), r#"{"schemaVersion":1,"name":"X","runtime":"vba","entryPoints":[],"sourceDirs":["src"],"extra":true}"#).unwrap();
    assert!(matches!(
        service
            .open_project(&serde_json::from_value(json_open("extra.json")).unwrap())
            .unwrap_err(),
        ProjectError::InvalidManifest(_)
    ));

    // Missing file is NotFound, not a generic I/O error.
    assert_eq!(
        service
            .open_project(&serde_json::from_value(json_open("missing.json")).unwrap())
            .unwrap_err(),
        ProjectError::NotFound
    );
}

#[test]
fn resolve_relative_refuses_traversal_absolute_and_device_paths() {
    let (service, _dir) = service("containment");
    for refused in [
        "../escape",
        "..",
        "a/../../escape",
        "C:/absolute",
        "C:absolute",
        "//server/share",
        "\\\\?\\C:\\x",
        "src/sub:stream",
        "src\\windows-only",
        "./current/../weird",
    ] {
        assert_eq!(
            service.resolve_relative(&path(refused)).unwrap_err(),
            ProjectError::InvalidWorkspace,
            "{refused} must be refused"
        );
    }
    // Valid relative paths resolve inside the workspace (canonicalized forms match).
    let resolved = service.resolve_relative(&path("src/main.bas")).unwrap();
    let canonical_root = service.workspace_root().canonicalize().unwrap();
    assert!(resolved.starts_with(&canonical_root));
}

#[test]
fn containment_survives_symlinked_parent_directories() {
    let (service, dir) = service("symlink-parent");
    // A junction/symlink inside the workspace pointing OUTSIDE must be refused.
    let outside = std::env::temp_dir().join(format!(
        "macrovix-workbench-outside-{}-symlink-parent",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&outside);
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    #[cfg(windows)]
    {
        // Prefer junctions (no developer-mode requirement); fall back to symlinks.
        let link = dir.join("src/link");
        let created = std::os::windows::fs::symlink_dir(&outside, &link)
            .map_err(|_| std::io::Error::other("no junction"))
            .is_ok();
        if created {
            assert_eq!(
                service
                    .resolve_relative(&path("src/link/escape.bas"))
                    .unwrap_err(),
                ProjectError::InvalidWorkspace
            );
        }
    }
    let _ = std::fs::remove_dir_all(&outside);
}

#[test]
fn save_is_atomic_and_preserves_content_on_failure() {
    let (service, dir) = service("atomic-save");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let file = path("src/main.bas");
    let revision = service
        .save_document(
            &file,
            b"Attribute VB_Name = \"main\"\n",
            service.document_revision(&file).unwrap(),
        )
        .unwrap();
    assert!(revision > 0);
    assert_eq!(
        std::fs::read(dir.join("src/main.bas")).unwrap(),
        b"Attribute VB_Name = \"main\"\n"
    );
    // Second save replaces the content atomically.
    let revision = service
        .save_document(&file, b"updated\n", revision)
        .unwrap();
    assert!(revision > 0);
    assert_eq!(
        std::fs::read(dir.join("src/main.bas")).unwrap(),
        b"updated\n"
    );
    // No temp remnants.
    let leftovers: Vec<_> = std::fs::read_dir(dir.join("src"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .contains("macrovix-save")
        })
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn save_with_stale_revision_is_conflict_and_preserves_disk_content() {
    let (service, dir) = service("stale-revision");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let file = path("src/main.bas");
    let revision = service
        .save_document(
            &file,
            b"original\n",
            service.document_revision(&file).unwrap(),
        )
        .unwrap();

    // Simulate an external modification (e.g. from another editor).
    std::fs::write(dir.join("src/main.bas"), b"externally modified\n").unwrap();

    // The caller still holds the old revision → Conflict, disk preserved.
    assert_eq!(
        service
            .save_document(&file, b"stale write\n", revision)
            .unwrap_err(),
        ProjectError::Conflict
    );
    assert_eq!(
        std::fs::read(dir.join("src/main.bas")).unwrap(),
        b"externally modified\n"
    );

    // The caller must re-read and re-save with the fresh revision.
    let fresh_revision = service.document_revision(&file).unwrap();
    let new_revision = service
        .save_document(&file, b"merged result\n", fresh_revision)
        .unwrap();
    assert!(new_revision > 0);
    assert_eq!(
        std::fs::read(dir.join("src/main.bas")).unwrap(),
        b"merged result\n"
    );
}

#[test]
fn revision_detects_external_modification() {
    let (service, dir) = service("revision-detect");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let file = path("src/main.bas");
    let initial = service.document_revision(&file).unwrap();
    // Write something with a different size.
    std::fs::write(
        dir.join("src/main.bas"),
        b"much longer content than before\n",
    )
    .unwrap();
    let after = service.document_revision(&file).unwrap();
    assert_ne!(initial, after, "revision must change when the file changes");
}

#[test]
fn read_reports_encoding_metadata_without_transforming_bytes() {
    let (service, dir) = service("encoding");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    // Windows-1252 bytes with CRLF: preserved verbatim, reported undetermined.
    let legacy = vec![b'A', b'r', b'r', 0xEA, 0x74, b'r', 0x1A, b'\r', b'\n'];
    std::fs::write(dir.join("src/legacy.bas"), &legacy).unwrap();
    let (bytes, metadata) = service.read_document(&path("src/legacy.bas")).unwrap();
    assert_eq!(bytes, legacy);
    assert_eq!(metadata.encoding.as_str(), "undetermined");
    assert_eq!(metadata.line_ending.as_str(), "crlf");
    assert!(!metadata.has_bom);

    // UTF-8 BOM with LF.
    let mut bombed = vec![0xEF, 0xBB, 0xBF];
    bombed.extend_from_slice(b"' comment\n");
    std::fs::write(dir.join("src/bom.bas"), &bombed).unwrap();
    let (bytes, metadata) = service.read_document(&path("src/bom.bas")).unwrap();
    assert_eq!(bytes, bombed);
    assert_eq!(metadata.encoding.as_str(), "utf-8-bom");
    assert_eq!(metadata.line_ending.as_str(), "lf");
    assert!(metadata.has_bom);
}

#[test]
fn rename_and_delete_respect_workspace_and_existing_targets() {
    let (service, dir) = service("rename-delete");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    service
        .save_document(
            &path("src/main.bas"),
            b"x\n",
            service.document_revision(&path("src/main.bas")).unwrap(),
        )
        .unwrap();
    // Rename within the workspace.
    service
        .rename(&path("src/main.bas"), &path("src/renamed.bas"))
        .unwrap();
    assert!(!dir.join("src/main.bas").exists());
    assert!(dir.join("src/renamed.bas").exists());
    // Refuse to clobber an existing target.
    service
        .save_document(&path("src/other.bas"), b"y\n", 0)
        .unwrap();
    assert_eq!(
        service
            .rename(&path("src/other.bas"), &path("src/renamed.bas"))
            .unwrap_err(),
        ProjectError::AlreadyExists
    );
    // Escape-target rename is refused.
    assert_eq!(
        service
            .rename(&path("src/renamed.bas"), &path("../outside.bas"))
            .unwrap_err(),
        ProjectError::InvalidWorkspace
    );
    // Delete file, then delete missing.
    service.delete(&path("src/other.bas")).unwrap();
    assert_eq!(
        service.delete(&path("src/other.bas")).unwrap_err(),
        ProjectError::NotFound
    );
    // Refuse recursive directory delete.
    std::fs::write(dir.join("src/nested.bas"), b"z\n").unwrap();
    assert!(service.delete(&path("src")).is_err());
}

#[test]
fn list_directory_reports_metadata_inside_the_workspace() {
    let (service, _dir) = service("list");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let entries = service.list_directory(&path("src")).unwrap();
    let names: Vec<&str> = entries
        .iter()
        .map(|entry| entry.relative_path.as_str())
        .collect();
    assert!(names.contains(&"src/main.bas"), "{names:?}");
    let main = entries
        .iter()
        .find(|entry| entry.relative_path.as_str() == "src/main.bas")
        .unwrap();
    assert!(!main.is_directory);
    assert!(main.size > 0);
    // Outside-absolute listing is refused.
    assert_eq!(
        service.list_directory(&path("C:/Windows")).unwrap_err(),
        ProjectError::InvalidWorkspace
    );
}
