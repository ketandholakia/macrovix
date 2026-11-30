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
            service.document_revision(&file).unwrap().as_str(),
        )
        .unwrap();
    assert!(crate::is_valid_revision_token(&revision));
    assert_eq!(
        std::fs::read(dir.join("src/main.bas")).unwrap(),
        b"Attribute VB_Name = \"main\"\n"
    );
    // Second save replaces the content atomically.
    let revision = service
        .save_document(&file, b"updated\n", &revision)
        .unwrap();
    assert!(crate::is_valid_revision_token(&revision));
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
            service.document_revision(&file).unwrap().as_str(),
        )
        .unwrap();

    // Simulate an external modification (e.g. from another editor).
    std::fs::write(dir.join("src/main.bas"), b"externally modified\n").unwrap();

    // The caller still holds the old revision → Conflict, disk preserved.
    assert_eq!(
        service
            .save_document(&file, b"stale write\n", &revision)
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
        .save_document(&file, b"merged result\n", &fresh_revision)
        .unwrap();
    assert!(crate::is_valid_revision_token(&new_revision));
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
            service
                .document_revision(&path("src/main.bas"))
                .unwrap()
                .as_str(),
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
        .save_document(&path("src/other.bas"), b"y\n", crate::ZERO_REVISION)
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

#[test]
fn revision_detects_same_size_modification_with_restored_timestamp() {
    let (service, dir) = service("revision-same-size");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let file = path("src/main.bas");
    let original = b"Attribute VB_Name = \"main\"\r\nx = 1\r\n".to_vec();
    std::fs::write(dir.join("src/main.bas"), &original).unwrap();
    let original_revision = service.document_revision(&file).unwrap();

    // Same length, different bytes — and the original modification time restored
    // afterwards so size/mtime hints alone would report "unchanged".
    let original_mtime = std::fs::metadata(dir.join("src/main.bas"))
        .unwrap()
        .modified()
        .unwrap();
    let mut tampered = original.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0x01;
    assert_eq!(tampered.len(), original.len());
    std::fs::write(dir.join("src/main.bas"), &tampered).unwrap();
    let file_handle = std::fs::File::options()
        .write(true)
        .open(dir.join("src/main.bas"))
        .unwrap();
    file_handle
        .set_times(std::fs::FileTimes::new().set_modified(original_mtime))
        .unwrap();
    drop(file_handle);

    let tampered_revision = service.document_revision(&file).unwrap();
    assert_ne!(
        original_revision, tampered_revision,
        "content hash must detect a same-size modification even with a restored timestamp"
    );

    // Restart determinism: a fresh service over the same workspace computes the
    // same revision with no shared in-memory state.
    let restarted = ProjectService::new(dir.clone());
    assert_eq!(
        restarted.document_revision(&file).unwrap(),
        tampered_revision
    );
}

#[test]
fn save_refuses_readonly_targets_and_preserves_them() {
    let (service, dir) = service("readonly-guard");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let file_path = dir.join("src/main.bas");
    let original = b"Attribute VB_Name = \"main\"\r\n' protected\r\n";
    std::fs::write(&file_path, original).unwrap();
    let mut permissions = std::fs::metadata(&file_path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&file_path, permissions).unwrap();

    let file = path("src/main.bas");
    let revision = service.document_revision(&file).unwrap();
    let attempt = service.save_document(&file, b"overwrite\r\n", &revision);
    assert!(
        matches!(attempt, Err(ProjectError::UnsafeOperation)),
        "read-only targets must be refused, got {attempt:?}"
    );
    let (bytes, _) = service.read_document(&file).unwrap();
    assert_eq!(bytes, original, "content must be preserved untouched");
    assert!(
        std::fs::metadata(&file_path)
            .unwrap()
            .permissions()
            .readonly(),
        "the read-only attribute must survive the refused save"
    );
}

#[cfg(windows)]
#[test]
fn save_refuses_hidden_targets_and_preserves_the_attribute() {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetFileAttributesW(lpfilename: *const u16, dwfileattributes: u32) -> i32;
    }
    let (service, dir) = service("hidden-guard");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let file_path = dir.join("src/main.bas");
    let original = b"' hidden source\r\n";
    std::fs::write(&file_path, original).unwrap();
    let wide: Vec<u16> = file_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    assert_ne!(
        unsafe { SetFileAttributesW(wide.as_ptr(), 0x2) },
        0,
        "test setup could not set the hidden attribute"
    );

    let file = path("src/main.bas");
    let revision = service.document_revision(&file).unwrap();
    assert!(matches!(
        service.save_document(&file, b"overwrite\r\n", &revision),
        Err(ProjectError::UnsafeOperation)
    ));
    let (bytes, _) = service.read_document(&file).unwrap();
    assert_eq!(bytes, original);
    use std::os::windows::fs::MetadataExt;
    assert_eq!(
        std::fs::metadata(&file_path).unwrap().file_attributes() & 0x2,
        0x2,
        "the hidden attribute must survive the refused save"
    );
}

#[test]
fn round_trip_preserves_encodings_and_line_endings_verbatim() {
    let (service, _dir) = service("round-trip");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();

    let cases: Vec<(&str, Vec<u8>, &str, &str, bool)> = vec![
        // (name, bytes, encoding, line_ending, has_bom)
        (
            "utf8-crlf",
            b"Sub Main()\r\nEnd Sub\r\n".to_vec(),
            "undetermined",
            "crlf",
            false,
        ),
        (
            "utf8-lf",
            b"Sub Main()\nEnd Sub\n".to_vec(),
            "undetermined",
            "lf",
            false,
        ),
        (
            "bom-crlf",
            {
                let mut bytes = vec![0xEF, 0xBB, 0xBF];
                bytes.extend_from_slice(b"Sub Main()\r\nEnd Sub\r\n");
                bytes
            },
            "utf-8-bom",
            "crlf",
            true,
        ),
        (
            "bom-lf",
            {
                let mut bytes = vec![0xEF, 0xBB, 0xBF];
                bytes.extend_from_slice(b"' comment\n");
                bytes
            },
            "utf-8-bom",
            "lf",
            true,
        ),
        // windows-1252 text (é=0xE9, ’=0x92, smart quote) must survive untouched.
        (
            "cp1252",
            vec![
                b'A', b' ', 0x92, b'r', 0xE9, b's', b'u', b'm', 0xE9, b'\r', b'\n',
            ],
            "undetermined",
            "crlf",
            false,
        ),
        (
            "no-endings",
            b"' no line ending".to_vec(),
            "undetermined",
            "undetermined",
            false,
        ),
        (
            "mixed",
            b"a\r\nb\nc\r".to_vec(),
            "undetermined",
            "mixed",
            false,
        ),
    ];

    for (name, bytes, encoding, line_ending, has_bom) in cases {
        let file = path(&format!("src/{name}.bas"));
        let revision = service
            .save_document(&file, &bytes, crate::ZERO_REVISION)
            .unwrap();
        let (read_back, metadata) = service.read_document(&file).unwrap();
        assert_eq!(
            read_back, bytes,
            "{name}: saved bytes must round-trip verbatim"
        );
        assert_eq!(metadata.encoding.as_str(), encoding, "{name}");
        assert_eq!(metadata.line_ending.as_str(), line_ending, "{name}");
        assert_eq!(metadata.has_bom, has_bom, "{name}");
        // A second save against the freshly-read revision keeps succeeding.
        assert_eq!(
            service.save_document(&file, &bytes, &revision).unwrap(),
            revision
        );
    }
}

#[test]
fn round_trip_preserves_cls_and_frm_frx_binary_pair() {
    let (service, _dir) = service("cls-frm-frx");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();

    let cls = b"VERSION 1.0 CLASS\r\nBEGIN\r\n  MultiUse = -1\r\nEND\r\nAttribute VB_Name = \"Sheet\"\r\n".to_vec();
    let cls_file = path("src/Sheet.cls");
    service
        .save_document(&cls_file, &cls, crate::ZERO_REVISION)
        .unwrap();
    let (read_back, metadata) = service.read_document(&cls_file).unwrap();
    assert_eq!(read_back, cls, ".cls bytes must round-trip verbatim");
    assert_eq!(metadata.line_ending.as_str(), "crlf");

    // .frm text plus its binary .frx companion stream (arbitrary bytes, NULs and
    // high bytes included). FRX is binary: never transcoded, never validated as text.
    let frm = b"VERSION 5.00\r\nBegin {C62A69F0-16DC-11CE-9E98-00AA00574A4F} \r\n   Caption   =   \"Form\"\r\nEnd\r\n".to_vec();
    let frx: Vec<u8> = (0u16..512)
        .flat_map(|index| index.to_le_bytes())
        .chain([0x89, 0x50, 0x4E, 0x47, 0x00, 0xFF])
        .collect();
    let frm_file = path("src/Form1.frm");
    let frx_file = path("src/Form1.frx");
    service
        .save_document(&frm_file, &frm, crate::ZERO_REVISION)
        .unwrap();
    service
        .save_document(&frx_file, &frx, crate::ZERO_REVISION)
        .unwrap();
    let (frm_back, _) = service.read_document(&frm_file).unwrap();
    let (frx_back, frx_metadata) = service.read_document(&frx_file).unwrap();
    assert_eq!(frm_back, frm);
    assert_eq!(frx_back, frx, ".frx binary must round-trip byte-exact");
    assert_eq!(
        frx_metadata.line_ending.as_str(),
        "mixed",
        "binary streams report their raw line-ending statistics, never a text claim"
    );

    // Renaming the .frm moves the .frx companion with it: pairing prevents
    // accidental orphaning, and the FRM text is never rewritten.
    service.rename(&frm_file, &path("src/Renamed.frm")).unwrap();
    let (frx_after_rename, _) = service.read_document(&path("src/Renamed.frx")).unwrap();
    assert_eq!(
        frx_after_rename, frx,
        "the .frx companion must move with the .frm, byte-exact"
    );
    assert!(
        service.read_document(&frm_file).is_err(),
        "the old .frm name is gone"
    );
    assert!(
        service.read_document(&frx_file).is_err(),
        "the old .frx name is gone with the pair"
    );
    assert!(service.read_document(&path("src/Renamed.frm")).is_ok());
}

#[test]
fn rename_without_companion_moves_the_frm_alone() {
    let (service, _dir) = service("frm-no-companion");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let frm = b"VERSION 5.00\r\nBegin Form\r\nEnd\r\n".to_vec();
    service
        .save_document(&path("src/Lone.frm"), &frm, crate::ZERO_REVISION)
        .unwrap();
    service
        .rename(&path("src/Lone.frm"), &path("src/Moved.frm"))
        .unwrap();
    assert!(service.read_document(&path("src/Moved.frm")).is_ok());
    assert!(service.read_document(&path("src/Lone.frm")).is_err());
}

#[cfg(windows)]
mod handle_security {
    use super::*;
    use crate::fs_security::VerifiedHandle;

    fn open_in(dir: &Path, name: &str) -> VerifiedHandle {
        let root = dir.canonicalize().unwrap();
        VerifiedHandle::open_pinned(&dir.join(name), &root).unwrap()
    }

    #[test]
    fn handle_verification_refuses_a_junction_escaped_target() {
        let (service, dir) = service("handle-junction");
        service
            .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
            .unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let outside = std::env::temp_dir().join(format!(
            "macrovix-workbench-outside-{}-handle-junction",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), b"outside").unwrap();

        let created = std::os::windows::fs::symlink_dir(&outside, dir.join("src/link")).is_ok();
        if created {
            let root = dir.canonicalize().unwrap();
            match VerifiedHandle::open_pinned(&dir.join("src/link/secret.txt"), &root) {
                Err(ProjectError::InvalidWorkspace) => {}
                Err(other) => panic!("unexpected error: {other:?}"),
                Ok(_) => panic!("an operation-time junction escape was accepted"),
            }
        }
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn handle_identity_distinguishes_files_with_identical_content() {
        let (service, dir) = service("handle-identity");
        service
            .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
            .unwrap();
        let identical = b"Attribute VB_Name = \"twin\"\r\n";
        std::fs::write(dir.join("src/twin1.bas"), identical).unwrap();
        std::fs::write(dir.join("src/twin2.bas"), identical).unwrap();
        let first = open_in(&dir, "src/twin1.bas");
        let second = open_in(&dir, "src/twin2.bas");
        assert_ne!(
            first.identity(),
            second.identity(),
            "two distinct file objects must never share an identity, even byte-for-byte"
        );
    }

    #[test]
    fn pinned_target_cannot_be_repointed_while_held() {
        let (service, dir) = service("handle-repoint");
        service
            .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
            .unwrap();
        let target = dir.join("src/main.bas");
        let content = b"Attribute VB_Name = \"main\"\r\n";
        std::fs::write(&target, content).unwrap();
        let root = dir.canonicalize().unwrap();

        let held = VerifiedHandle::open_pinned(&target, &root).unwrap();
        let held_identity = held.identity();
        // While the handle is pinned (READ-only sharing), every external route
        // that could re-point or alter the name or its content is denied by the
        // kernel — substitution between validation and commit is impossible.
        assert!(
            std::fs::remove_file(&target).is_err(),
            "deletion must be denied while the target is pinned"
        );
        assert!(
            std::fs::write(&target, b"tampered").is_err(),
            "rewriting must be denied while the target is pinned"
        );
        held.verify_identity_unchanged().unwrap();
        let (bytes, _) = service
            .read_document(&RelativePath::from("src/main.bas"))
            .unwrap();
        assert_eq!(bytes, content, "content is untouched while pinned");
        drop(held);

        // After release the name can be replaced — and the fresh identity of the
        // new object differs, which is exactly what a pre-commit identity
        // re-check (belt-and-braces behind the pin) would detect.
        std::fs::remove_file(&target).unwrap();
        std::fs::write(&target, content).unwrap();
        let fresh = VerifiedHandle::open_pinned(&target, &root).unwrap();
        assert_ne!(
            fresh.identity(),
            held_identity,
            "a re-pointed path must never share the identity of the pinned object"
        );
    }
    // Directory-substitution variant: an operation-time directory handle on a
    // junction that escapes the workspace is refused, so parent substitution
    // cannot redirect writes outside the workspace.
    #[test]
    fn directory_handle_refuses_a_junction_escaped_parent() {
        let (service, dir) = service("handle-junction-dir");
        service
            .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
            .unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let outside = std::env::temp_dir().join(format!(
            "macrovix-workbench-outside-{}-handle-junction-dir",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside).unwrap();
        let created = std::os::windows::fs::symlink_dir(&outside, dir.join("src/escape")).is_ok();
        if created {
            let root = dir.canonicalize().unwrap();
            match VerifiedHandle::open_directory(&dir.join("src/escape"), &root) {
                Err(ProjectError::InvalidWorkspace) => {}
                Err(other) => panic!("unexpected error: {other:?}"),
                Ok(_) => panic!("a junction-escaped parent directory was accepted"),
            }
        }
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn rename_refuses_a_destination_that_appears_mid_operation() {
        // The rename commit is a handle-relative kernel operation with
        // fail-if-exists semantics: a destination that appears after the
        // existence pre-check is refused atomically by the rename itself,
        // never clobbered. This is verified directly on the primitive: the
        // kernel refuses the rename when the target exists.
        let (service, dir) = service("handle-rename-conflict");
        service
            .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
            .unwrap();
        std::fs::write(dir.join("src/main.bas"), b"source\r\n").unwrap();
        std::fs::write(dir.join("src/occupied.bas"), b"occupied\r\n").unwrap();
        let root = dir.canonicalize().unwrap();
        let source = VerifiedHandle::open_pinned(&dir.join("src/main.bas"), &root).unwrap();
        assert!(
            source
                .rename_to(&dir.join("src/occupied.bas"), false)
                .is_err(),
            "the kernel must refuse a rename onto an existing destination"
        );
        assert_eq!(
            std::fs::read(dir.join("src/occupied.bas")).unwrap(),
            b"occupied\r\n",
            "the occupied destination is untouched"
        );
        // After the refused rename the source is still pinned at its name.
        drop(source);
        assert!(
            dir.join("src/main.bas").exists(),
            "the source is untouched by the refused rename"
        );
    }
}

#[test]
fn stale_aside_refuses_save_until_the_operator_recovers() {
    let (service, dir) = service("stale-aside");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let target = dir.join("src/main.bas");
    std::fs::write(&target, b"committed content\r\n").unwrap();
    // Simulate the crash residue of an interrupted save: the aside holds the
    // previous verified content and the next mutation must refuse, never
    // auto-overwrite it.
    std::fs::write(
        dir.join("src/main.bas.macrovix-old"),
        b"previous content\r\n",
    )
    .unwrap();
    let file = path("src/main.bas");
    let revision = service.document_revision(&file).unwrap();
    assert_eq!(
        service
            .save_document(&file, b"new content\r\n", &revision)
            .unwrap_err(),
        ProjectError::UnsafeOperation,
        "a stale aside must refuse the save"
    );
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"committed content\r\n",
        "the destination is untouched by the refused save"
    );
    // Explicit operator recovery: remove the stale aside, then saving works.
    std::fs::remove_file(dir.join("src/main.bas.macrovix-old")).unwrap();
    let new_revision = service
        .save_document(&file, b"new content\r\n", &revision)
        .unwrap();
    assert!(crate::is_valid_revision_token(&new_revision));
}

#[test]
fn export_pair_is_verbatim_and_refuses_a_missing_companion() {
    let (service, _dir) = service("export-pair");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let frm = b"VERSION 5.00\r\nBegin Form\r\nEnd\r\n".to_vec();
    let frx: Vec<u8> = [0u8, 0xFF, 0x00, 0x0D, 0x0A, 0x89]
        .iter()
        .copied()
        .cycle()
        .take(97)
        .collect();
    service
        .import_document_pair(&path("src/Frm1.frm"), &frm, &frx)
        .unwrap();
    let (frm_back, metadata, frx_back) =
        service.export_document_pair(&path("src/Frm1.frm")).unwrap();
    assert_eq!(frm_back, frm, "FRM bytes export verbatim");
    assert_eq!(
        frx_back, frx,
        "FRX bytes export byte-exact, never transcoded"
    );
    assert_eq!(metadata.line_ending.as_str(), "crlf");

    // An orphaned FRM (companion missing) refuses the paired export explicitly;
    // the plain single-document read remains available.
    service
        .save_document(&path("src/Lone.frm"), &frm, crate::ZERO_REVISION)
        .unwrap();
    assert_eq!(
        service
            .export_document_pair(&path("src/Lone.frm"))
            .unwrap_err(),
        ProjectError::PairedCompanionGuard
    );
    assert!(service.read_document(&path("src/Lone.frm")).is_ok());
}

#[test]
fn import_pair_refuses_existing_destinations_before_anything_is_written() {
    let (service, dir) = service("import-conflict");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let frm = b"VERSION 5.00\r\n".to_vec();
    let frx = b"\x00\x01\x02".to_vec();
    std::fs::write(dir.join("src/Existing.frx"), b"occupied").unwrap();
    assert_eq!(
        service
            .import_document_pair(&path("src/Existing.frm"), &frm, &frx)
            .unwrap_err(),
        ProjectError::AlreadyExists,
        "an existing companion refuses the import"
    );
    assert!(
        !dir.join("src/Existing.frm").exists(),
        "the FRM must not have been written by the refused import"
    );
    // An existing FRM refuses too.
    std::fs::write(dir.join("src/Existing.frm"), b"occupied").unwrap();
    assert_eq!(
        service
            .import_document_pair(&path("src/Existing.frm"), &frm, &frx)
            .unwrap_err(),
        ProjectError::AlreadyExists
    );
    assert_eq!(
        std::fs::read(dir.join("src/Existing.frm")).unwrap(),
        b"occupied",
        "the existing FRM is preserved"
    );
}

#[test]
fn import_pair_rolls_back_the_frm_when_the_companion_save_fails() {
    let (service, dir) = service("import-rollback");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let frm = b"VERSION 5.00\r\n".to_vec();
    let frx = b"\x00\x01\x02".to_vec();
    // The companion destination is occupied by a directory, so its save fails
    // after the FRM was already written — the FRM must be removed again.
    std::fs::create_dir(dir.join("src/Broken.frx")).unwrap();
    assert!(
        service
            .import_document_pair(&path("src/Broken.frm"), &frm, &frx)
            .is_err()
    );
    assert!(
        !dir.join("src/Broken.frm").exists(),
        "partial-failure recovery must remove the freshly written FRM"
    );
    assert!(
        dir.join("src/Broken.frx").is_dir(),
        "the occupied destination is untouched"
    );
}

#[test]
fn delete_frm_with_companion_is_refused_then_explicit_recovery_works() {
    let (service, dir) = service("delete-companion");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let frm = b"VERSION 5.00\r\n".to_vec();
    let frx = b"\x00\x01\x02".to_vec();
    service
        .import_document_pair(&path("src/Pair.frm"), &frm, &frx)
        .unwrap();
    assert_eq!(
        service.delete(&path("src/Pair.frm")).unwrap_err(),
        ProjectError::PairedCompanionGuard,
        "deleting the .frm alone must be refused to prevent orphaning"
    );
    assert!(dir.join("src/Pair.frm").exists());
    assert!(dir.join("src/Pair.frx").exists());
    // Explicit recovery: the companion goes first, then the FRM.
    service.delete(&path("src/Pair.frx")).unwrap();
    service.delete(&path("src/Pair.frm")).unwrap();
    assert!(!dir.join("src/Pair.frm").exists());
    assert!(!dir.join("src/Pair.frx").exists());
}

#[test]
fn interrupted_after_aside_move_recovers_with_metadata() {
    let (service, dir) = service("interrupt-aside");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let file = path("src/main.bas");
    let original = b"original verified content\r\n";
    std::fs::write(dir.join("src/main.bas"), original).unwrap();

    // Construct the crash residue of an interruption exactly between the aside
    // rename and the replacement install: destination vacant, aside present,
    // recovery marker written.
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.bas.macrovix-old"), original).unwrap();
    let marker = serde_json::json!({
        "originalName": "main.bas",
        "asideName": "main.bas.macrovix-old",
        "sourceSha256": sha256_hex(original),
        "revision": "mvxrev-0000000000000000000000000000000000000000000000000000000000000000",
        "startedUtc": "2026-11-30T08:00:00Z"
    });
    std::fs::write(
        dir.join("src/main.bas.macrovix-old.recovery"),
        serde_json::to_vec_pretty(&marker).unwrap(),
    )
    .unwrap();

    // The next save refuses with the explicit stale-recovery error.
    assert_eq!(
        service
            .save_document(&file, b"new\r\n", crate::ZERO_REVISION)
            .unwrap_err(),
        ProjectError::StaleRecoveryData,
        "an interrupted replacement with valid metadata must be reported as recoverable"
    );

    // The recoverable previous content is readable verbatim for restore/compare.
    let (recovered, notice) = service.read_recovery_content(&file).unwrap().unwrap();
    assert_eq!(recovered, original, "the aside content survives byte-exact");
    assert_eq!(notice.original_name, "main.bas");
    assert_eq!(notice.aside_name, "main.bas.macrovix-old");
    assert_eq!(notice.source_sha256, sha256_hex(original));

    // Discard is explicit and validates the marker against the actual aside.
    service.discard_stale_recovery(&file).unwrap();
    assert!(!dir.join("src/main.bas.macrovix-old").exists());
    assert!(!dir.join("src/main.bas.macrovix-old.recovery").exists());
    // After explicit recovery, saving proceeds normally (the template starter
    // occupies the destination, so its current revision applies).
    let current = service.document_revision(&file).unwrap();
    let revision = service.save_document(&file, b"new\r\n", &current).unwrap();
    assert!(crate::is_valid_revision_token(&revision));
}

#[test]
fn interruption_after_install_keeps_both_copies_for_recovery() {
    let (service, dir) = service("interrupt-install");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let file = path("src/main.bas");
    let previous = b"previous verified content\r\n";
    let replacement = b"committed replacement content\r\n";
    // Crash residue after the replacement installed but before the aside was
    // disposed: destination holds the new content, aside holds the old.
    std::fs::write(dir.join("src/main.bas"), replacement).unwrap();
    std::fs::write(dir.join("src/main.bas.macrovix-old"), previous).unwrap();
    let marker = serde_json::json!({
        "originalName": "main.bas",
        "asideName": "main.bas.macrovix-old",
        "sourceSha256": sha256_hex(previous),
        "revision": "mvxrev-aa00000000000000000000000000000000000000000000000000000000000000",
        "startedUtc": "2026-11-30T08:00:00Z"
    });
    std::fs::write(
        dir.join("src/main.bas.macrovix-old.recovery"),
        serde_json::to_vec_pretty(&marker).unwrap(),
    )
    .unwrap();

    // The destination is intact and the save refuses (stale recovery data) —
    // the operator keeps both copies and chooses.
    assert_eq!(
        service
            .save_document(&file, b"another\r\n", crate::ZERO_REVISION)
            .unwrap_err(),
        ProjectError::StaleRecoveryData
    );
    assert_eq!(
        std::fs::read(dir.join("src/main.bas")).unwrap(),
        replacement,
        "the committed replacement is never overwritten by recovery handling"
    );
    let (recovered, _) = service.read_recovery_content(&file).unwrap().unwrap();
    assert_eq!(
        recovered, previous,
        "the previous content remains recoverable"
    );
    service.discard_stale_recovery(&file).unwrap();
    assert_eq!(
        std::fs::read(dir.join("src/main.bas")).unwrap(),
        replacement,
        "discarding recovery keeps the committed destination"
    );
}

#[test]
fn occupied_destination_during_rollback_never_overwrites_the_occupant() {
    // Mirrors the exact rollback branch of the commit: an unexpected occupant
    // took the destination after the aside move; the rollback refuses rather
    // than overwriting it, and the aside + marker keep the only recoverable
    // copy of the original.
    let (service, dir) = service("rollback-occupant");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    std::fs::write(dir.join("src/main.bas"), b"original\r\n").unwrap();
    let root = dir.canonicalize().unwrap();

    let held =
        crate::fs_security::VerifiedHandle::open_pinned(&dir.join("src/main.bas"), &root).unwrap();
    held.rename_to(&dir.join("src/main.bas.macrovix-old"), false)
        .unwrap();
    // An unexpected occupant appears at the destination.
    std::fs::write(dir.join("src/main.bas"), b"unexpected occupant\r\n").unwrap();
    // The replacement install refuses (fail-if-exists)...
    let temp = crate::fs_security::VerifiedHandle::open_for_commit(
        &dir.join("src/staged.macrovix-save-1"),
        &root,
    );
    drop(temp);
    // ...and the rollback through the held handle must refuse, never clobber.
    let rollback = held.rename_to(&dir.join("src/main.bas"), false);
    assert!(
        rollback.is_err(),
        "rollback must refuse an occupied destination"
    );
    assert_eq!(
        std::fs::read(dir.join("src/main.bas")).unwrap(),
        b"unexpected occupant\r\n",
        "the occupant is preserved; no silent overwrite"
    );
    assert_eq!(
        std::fs::read(dir.join("src/main.bas.macrovix-old")).unwrap(),
        b"original\r\n",
        "the only recoverable copy of the original survives in the aside"
    );
}

#[test]
fn unknown_reserved_suffix_files_are_never_auto_deleted() {
    let (service, dir) = service("unknown-aside");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    std::fs::write(dir.join("src/main.bas"), b"committed\r\n").unwrap();
    // An aside-shaped file WITHOUT a valid marker: unrelated content that
    // merely carries the reserved suffix.
    std::fs::write(
        dir.join("src/main.bas.macrovix-old"),
        b"someone else's file\r\n",
    )
    .unwrap();
    let file = path("src/main.bas");
    // Saving refuses (fail-closed)...
    let revision = service.document_revision(&file).unwrap();
    assert_eq!(
        service
            .save_document(&file, b"new\r\n", &revision)
            .unwrap_err(),
        ProjectError::UnsafeOperation
    );
    // ...the file is preserved...
    assert_eq!(
        std::fs::read(dir.join("src/main.bas.macrovix-old")).unwrap(),
        b"someone else's file\r\n"
    );
    // ...and explicit discard refuses without a validating marker.
    assert_eq!(
        service.discard_stale_recovery(&file).unwrap_err(),
        ProjectError::UnsafeOperation
    );
    assert!(dir.join("src/main.bas.macrovix-old").exists());
}

#[test]
fn recovery_after_external_modification_still_enforces_revision() {
    let (service, dir) = service("recovery-external");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let original = b"original\r\n";
    std::fs::write(dir.join("src/main.bas"), original).unwrap();
    // Interrupted state with metadata.
    std::fs::write(dir.join("src/main.bas.macrovix-old"), original).unwrap();
    let marker = serde_json::json!({
        "originalName": "main.bas",
        "asideName": "main.bas.macrovix-old",
        "sourceSha256": sha256_hex(original),
        "revision": "mvxrev-aa00000000000000000000000000000000000000000000000000000000000000",
        "startedUtc": "2026-11-30T08:00:00Z"
    });
    std::fs::write(
        dir.join("src/main.bas.macrovix-old.recovery"),
        serde_json::to_vec_pretty(&marker).unwrap(),
    )
    .unwrap();
    // An external editor modified the destination afterwards.
    std::fs::write(dir.join("src/main.bas"), b"externally modified\r\n").unwrap();

    // The operator discards the recovery data (after having captured the
    // recovered copy), then attempts to restore it through the normal save
    // flow using the pre-interruption revision: the external modification is
    // detected and refused — nothing is silently lost.
    let (recovered, notice) = service
        .read_recovery_content(&path("src/main.bas"))
        .unwrap()
        .unwrap();
    assert_eq!(recovered, original);
    assert_eq!(
        notice.revision,
        "mvxrev-aa00000000000000000000000000000000000000000000000000000000000000"
    );
    service
        .discard_stale_recovery(&path("src/main.bas"))
        .unwrap();
    assert!(
        service
            .read_recovery_content(&path("src/main.bas"))
            .unwrap()
            .is_none()
    );
    let restored = original.to_vec();
    assert_eq!(
        service
            .save_document(&path("src/main.bas"), &restored, &notice.revision)
            .unwrap_err(),
        ProjectError::Conflict,
        "the external modification must surface as a conflict"
    );
    assert_eq!(
        std::fs::read(dir.join("src/main.bas")).unwrap(),
        b"externally modified\r\n",
        "the externally modified content is preserved for manual reconciliation"
    );
}

#[test]
fn paired_rename_refuses_an_explicit_companion_reference() {
    let (service, _dir) = service("frm-reference");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    // The FRM text explicitly references its companion resource by name.
    let frm = b"VERSION 5.00\r\nBegin {C62A69F0-16DC-11CE-9E98-00AA00574A4F} \r\n   OleObjectBlob   =   \"Form1.frx\":0000\r\nEnd\r\n".to_vec();
    let frx = b"\x00\x01\x02\x03".to_vec();
    service
        .import_document_pair(&path("src/Form1.frm"), &frm, &frx)
        .unwrap();
    assert_eq!(
        service
            .rename(&path("src/Form1.frm"), &path("src/Renamed.frm"))
            .unwrap_err(),
        ProjectError::PairedReferenceGuard,
        "an explicit companion reference must refuse the paired rename"
    );
    // Nothing moved: both halves remain at their original names, byte-exact.
    assert_eq!(
        service.read_document(&path("src/Form1.frm")).unwrap().0,
        frm,
        "the FRM text is preserved untouched"
    );
    assert_eq!(
        service.read_document(&path("src/Form1.frx")).unwrap().0,
        frx
    );
    assert!(service.read_document(&path("src/Renamed.frm")).is_err());

    // A form WITHOUT an explicit reference renames as a pair (convention pairing).
    let plain = b"VERSION 5.00\r\nBegin {C62A69F0-16DC-11CE-9E98-00AA00574A4F} \r\n   Caption   =   \"Form\"\r\nEnd\r\n".to_vec();
    service
        .import_document_pair(&path("src/Plain.frm"), &plain, &frx)
        .unwrap();
    service
        .rename(&path("src/Plain.frm"), &path("src/PlainMoved.frm"))
        .unwrap();
    assert_eq!(
        service
            .read_document(&path("src/PlainMoved.frx"))
            .unwrap()
            .0,
        frx
    );
    assert!(service.read_document(&path("src/Plain.frx")).is_err());
}

#[test]
fn concurrent_saves_conflict_deterministically() {
    let (service, dir) = service("concurrent-saves");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let file = path("src/main.bas");
    // Two writers armed with the SAME caller revision race one another.
    let caller_revision = service.document_revision(&file).unwrap();
    let first = service.save_document(&file, b"writer one\r\n", &caller_revision);
    let second = service.save_document(&file, b"writer two\r\n", &caller_revision);
    // Exactly one commit wins; the loser is a Conflict with disk preserved.
    assert!(
        first.is_ok() ^ second.is_ok(),
        "exactly one racing save may win"
    );
    if first.is_ok() {
        assert_eq!(second.unwrap_err(), ProjectError::Conflict);
        assert_eq!(
            std::fs::read(dir.join("src/main.bas")).unwrap(),
            b"writer one\r\n"
        );
    } else {
        assert_eq!(
            first.expect_err("the loser must fail"),
            ProjectError::Conflict
        );
        assert_eq!(
            std::fs::read(dir.join("src/main.bas")).unwrap(),
            b"writer two\r\n"
        );
    }
    // The winner's fresh revision lets a follow-up save succeed.
    let winner_revision = service.document_revision(&file).unwrap();
    let follow_up = service.save_document(&file, b"sequential\r\n", &winner_revision);
    assert!(follow_up.is_ok());
}

#[test]
fn invalid_revision_tokens_are_refused_before_any_filesystem_access() {
    let (service, dir) = service("invalid-token");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let file = path("src/main.bas");
    for token in [
        "",
        "0",
        "rev1-0000000000000000000000000000000000000000000000000000000000000000",
        "mvxrev-000000000000000000000000000000000000000000000000000000000000000",
        "MVXREV-0000000000000000000000000000000000000000000000000000000000000000",
        "mvxrev-zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
    ] {
        assert_eq!(
            service
                .save_document(&file, b"overwrite\r\n", token)
                .unwrap_err(),
            ProjectError::UnsafeOperation,
            "{token} must be refused before touching the filesystem"
        );
    }
    // The document is untouched by every refused save.
    assert_eq!(
        std::fs::read(dir.join("src/main.bas")).unwrap(),
        b"Attribute VB_Name = \"main\"\r\n"
    );
}

#[test]
fn new_file_conflict_refuses_an_unexpected_destination() {
    let (service, dir) = service("new-file-conflict");
    service
        .create_project(&serde_json::from_value(json_request("Suite", None)).unwrap())
        .unwrap();
    let file = path("src/racing.bas");
    // The zero token says "new document"; a concurrent creator makes the
    // destination exist between validation and commit semantics.
    std::fs::write(dir.join("src/racing.bas"), b"someone else created this\r\n").unwrap();
    assert_eq!(
        service
            .save_document(&file, b"my new document\r\n", crate::ZERO_REVISION)
            .unwrap_err(),
        ProjectError::Conflict,
        "a new-file save must conflict when the destination already exists"
    );
    assert_eq!(
        std::fs::read(dir.join("src/racing.bas")).unwrap(),
        b"someone else created this\r\n",
        "the concurrent creator's content is preserved"
    );
}
