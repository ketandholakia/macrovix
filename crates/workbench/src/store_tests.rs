//! Persistence-layer tests on isolated database files (same pattern as the
//! migration tests): project registration, bounded recent history, validated
//! session/layout snapshots, recovery-buffer quotas that refuse instead of
//! discarding, workspace preferences and explicit-vs-implicit deletion
//! semantics.

use crate::store::{
    MAX_RECENT_PROJECTS, MAX_RECOVERY_BUFFER_BYTES, MAX_RECOVERY_BUFFERS_PER_PROJECT,
    RecoveryBufferRecord, WorkbenchStore, rfc3339_utc,
};
use crate::{sha256_hex, testing_block_on};
use macrovix_database::Store;
use macrovix_protocol::LayoutState;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DATABASE: AtomicU64 = AtomicU64::new(0);

struct TestDatabase {
    directory: std::path::PathBuf,
}

impl TestDatabase {
    fn new(name: &str) -> Self {
        loop {
            let sequence = NEXT_DATABASE.fetch_add(1, Ordering::Relaxed);
            let directory = std::env::temp_dir().join(format!(
                "macrovix-workbench-store-{name}-{}-{sequence}",
                std::process::id()
            ));
            match std::fs::create_dir(&directory) {
                Ok(()) => return Self { directory },
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("cannot create a test database directory: {error}"),
            }
        }
    }

    fn path(&self) -> std::path::PathBuf {
        self.directory.join("store.sqlite3")
    }
}

impl Drop for TestDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

async fn open_store(name: &str) -> (TestDatabase, Store, WorkbenchStore) {
    let database = TestDatabase::new(name);
    let store = Store::open(&database.path()).await.unwrap();
    let workbench = WorkbenchStore::new(&store);
    store
        .register_workspace("studio-local", std::path::Path::new("C:/dev/studio"))
        .await
        .unwrap();
    (database, store, workbench)
}

fn buffer_record(buffer_id: &str, content: &str, new_document: bool) -> RecoveryBufferRecord {
    RecoveryBufferRecord {
        buffer_id: buffer_id.into(),
        relative_path: format!("src/{buffer_id}.bas"),
        is_new_document: new_document,
        revision: if new_document {
            "mvxrev-0000000000000000000000000000000000000000000000000000000000000000".into()
        } else {
            "mvxrev-3ae574b7220bc9a63f6267eb8a6c6e7ab34c9a2f7ff6594c01aca9a89faa1004".into()
        },
        source_sha256: if new_document {
            "0".repeat(64)
        } else {
            sha256_hex(b"committed source")
        },
        encoding: "undetermined".into(),
        has_bom: false,
        line_ending: "crlf".into(),
        content: content.into(),
        saved_utc: rfc3339_utc(std::time::SystemTime::now()),
    }
}

#[test]
fn registers_and_reopens_projects_with_bounded_recent_history() {
    testing_block_on(async {
        let (_database, _store, workbench) = open_store("register-recent").await;
        for index in 0..(MAX_RECENT_PROJECTS + 4) {
            let project_id = format!("prj-p{index:02}");
            workbench
                .register_project(
                    "studio-local",
                    &project_id,
                    &format!("Project {index}"),
                    &format!("project-{index}/macrovix.json"),
                )
                .await
                .unwrap();
            workbench.touch_recent(&project_id).await.unwrap();
        }
        let recent = workbench.recent_projects().await.unwrap();
        assert_eq!(recent.len(), MAX_RECENT_PROJECTS, "history is bounded");
        // Newest first; the oldest four were trimmed from history only.
        assert_eq!(
            recent[0].project_id,
            format!("prj-p{:02}", MAX_RECENT_PROJECTS + 3)
        );
        // The trimmed projects still exist with their metadata intact.
        assert!(workbench.project("prj-p00").await.unwrap().is_some());
        // Re-registering the same manifest path in the workspace is refused.
        assert!(
            workbench
                .register_project(
                    "studio-local",
                    "prj-dup",
                    "Duplicate",
                    "project-0/macrovix.json"
                )
                .await
                .is_err()
        );
        // Removing a history entry keeps the project row.
        workbench
            .remove_recent(&recent[0].project_id)
            .await
            .unwrap();
        assert!(
            workbench
                .project(&recent[0].project_id)
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(
            workbench.recent_projects().await.unwrap().len(),
            MAX_RECENT_PROJECTS - 1
        );
    });
}

#[test]
fn session_and_layout_snapshots_round_trip_validated() {
    testing_block_on(async {
        let (_database, _store, workbench) = open_store("session-layout").await;
        workbench
            .register_project("studio-local", "prj-s1", "Session", "macrovix.json")
            .await
            .unwrap();
        assert!(workbench.editor_session("prj-s1").await.unwrap().is_none());
        assert!(workbench.layout("prj-s1").await.unwrap().is_none());
        let state = LayoutState {
            sidebar_width: Some(260),
            bottom_panel_height: Some(180),
            open_tabs: vec![macrovix_protocol::DocumentIdentity {
                document_key: "src/main.bas".into(),
                relative_path: "src/main.bas".into(),
            }],
            active_tab_key: Some("src/main.bas".into()),
            editor_positions: Some(vec![macrovix_protocol::EditorPosition {
                document_key: "src/main.bas".into(),
                line: 12,
                column: 4,
                selection_line: None,
                selection_column: None,
            }]),
            editor_groups: Some(vec![macrovix_protocol::EditorGroup {
                tabs: vec![macrovix_protocol::DocumentIdentity {
                    document_key: "src/main.bas".into(),
                    relative_path: "src/main.bas".into(),
                }],
                active_tab_key: Some("src/main.bas".into()),
            }]),
            editor_view_states: Some(vec![]),
        };
        workbench
            .save_editor_session("prj-s1", &state)
            .await
            .unwrap();
        workbench.save_layout("prj-s1", &state).await.unwrap();
        assert_eq!(
            workbench.editor_session("prj-s1").await.unwrap(),
            Some(state.clone())
        );
        assert_eq!(
            workbench.layout("prj-s1").await.unwrap(),
            Some(state.clone())
        );
        // Updates replace the snapshot; reopening the store persists them.
        let updated = LayoutState {
            sidebar_width: Some(320),
            bottom_panel_height: Some(140),
            open_tabs: vec![],
            active_tab_key: None,
            editor_positions: Some(vec![]),
            editor_groups: Some(vec![]),
            editor_view_states: Some(vec![]),
        };
        workbench
            .save_editor_session("prj-s1", &updated)
            .await
            .unwrap();
        workbench.save_layout("prj-s1", &updated).await.unwrap();
        drop(workbench);
        let reopened = Store::open(&_database.path()).await.unwrap();
        let workbench = WorkbenchStore::new(&reopened);
        assert_eq!(
            workbench.editor_session("prj-s1").await.unwrap(),
            Some(updated.clone())
        );
        assert_eq!(workbench.layout("prj-s1").await.unwrap(), Some(updated));
    });
}

#[test]
fn recovery_buffers_round_trip_and_enforce_quotas_by_refusing() {
    testing_block_on(async {
        let (_database, _store, workbench) = open_store("recovery-quotas").await;
        workbench
            .register_project("studio-local", "prj-r1", "Recovery", "macrovix.json")
            .await
            .unwrap();

        // Per-buffer limit: 1 MiB + 1 is refused, 1 MiB is accepted.
        let oversized = buffer_record("big", &"x".repeat(MAX_RECOVERY_BUFFER_BYTES + 1), false);
        assert!(
            workbench
                .save_recovery_buffer("prj-r1", &oversized)
                .await
                .is_err()
        );
        let at_limit = buffer_record("big", &"x".repeat(MAX_RECOVERY_BUFFER_BYTES), false);
        workbench
            .save_recovery_buffer("prj-r1", &at_limit)
            .await
            .unwrap();

        // Buffer-count limit: the 51st distinct buffer is refused, and nothing
        // was silently discarded (the first 50 remain).
        for index in 0..(MAX_RECOVERY_BUFFERS_PER_PROJECT - 1) {
            workbench
                .save_recovery_buffer(
                    "prj-r1",
                    &buffer_record(&format!("b{index:02}"), "content", true),
                )
                .await
                .unwrap();
        }
        assert_eq!(
            workbench.recovery_buffers("prj-r1").await.unwrap().len(),
            MAX_RECOVERY_BUFFERS_PER_PROJECT
        );
        let fifty_first = buffer_record("overflow", "content", true);
        assert!(
            workbench
                .save_recovery_buffer("prj-r1", &fifty_first)
                .await
                .is_err()
        );
        assert_eq!(
            workbench.recovery_buffers("prj-r1").await.unwrap().len(),
            MAX_RECOVERY_BUFFERS_PER_PROJECT,
            "refusal must not discard existing unsaved content"
        );

        // Updating an existing buffer re-checks the per-project byte budget.
        let grown = buffer_record("b00", &"x".repeat(MAX_RECOVERY_BUFFER_BYTES + 1), true);
        assert!(
            workbench
                .save_recovery_buffer("prj-r1", &grown)
                .await
                .is_err()
        );

        // Integrity constraints: new documents carry zero revision + zero
        // fingerprint; existing documents a nonzero fingerprint.
        let bad_new = RecoveryBufferRecord {
            revision: "mvxrev-bb00000000000000000000000000000000000000000000000000000000000000"
                .into(),
            ..buffer_record("bad-new", "content", true)
        };
        assert!(
            workbench
                .save_recovery_buffer("prj-r1", &bad_new)
                .await
                .is_err()
        );
        let bad_existing = RecoveryBufferRecord {
            source_sha256: "0".repeat(64),
            ..buffer_record("bad-existing", "content", false)
        };
        assert!(
            workbench
                .save_recovery_buffer("prj-r1", &bad_existing)
                .await
                .is_err()
        );

        // Explicit deletion removes exactly one buffer.
        workbench
            .delete_recovery_buffer("prj-r1", "b00")
            .await
            .unwrap();
        let remaining = workbench.recovery_buffers("prj-r1").await.unwrap();
        assert_eq!(remaining.len(), MAX_RECOVERY_BUFFERS_PER_PROJECT - 1);
        assert!(!remaining.iter().any(|record| record.buffer_id == "b00"));
    });
}

#[test]
fn closing_a_project_never_deletes_recovery_data_and_removal_is_explicit() {
    testing_block_on(async {
        let (_database, _store, workbench) = open_store("recovery-close").await;
        workbench
            .register_project("studio-local", "prj-c1", "Closer", "macrovix.json")
            .await
            .unwrap();
        workbench
            .save_recovery_buffer("prj-c1", &buffer_record("buf", "unsaved edits", false))
            .await
            .unwrap();
        // Simulating a project close (touching history, clearing session) must
        // leave recovery data in place; there is no implicit cleanup path.
        workbench.touch_recent("prj-c1").await.unwrap();
        workbench.remove_recent("prj-c1").await.unwrap();
        assert_eq!(workbench.recovery_buffers("prj-c1").await.unwrap().len(), 1);
        // Only an explicit removal cascades (the destructive project delete).
        workbench.remove_project("prj-c1").await.unwrap();
        assert!(workbench.project("prj-c1").await.unwrap().is_none());
        assert!(
            workbench
                .recovery_buffers("prj-c1")
                .await
                .unwrap()
                .is_empty()
        );
    });
}

#[test]
fn workspace_preferences_round_trip_and_refuse_non_objects() {
    testing_block_on(async {
        let (_database, _store, workbench) = open_store("preferences").await;
        assert!(
            workbench
                .workspace_preferences("studio-local")
                .await
                .unwrap()
                .is_none()
        );
        let preferences =
            serde_json::json!({ "explorer.sort": "name", "search.caseSensitive": false });
        workbench
            .save_workspace_preferences("studio-local", &preferences)
            .await
            .unwrap();
        assert_eq!(
            workbench
                .workspace_preferences("studio-local")
                .await
                .unwrap(),
            Some(preferences)
        );
        assert!(
            workbench
                .save_workspace_preferences(
                    "studio-local",
                    &serde_json::json!(["not", "an", "object"])
                )
                .await
                .is_err()
        );
        // Unknown workspaces are refused by the foreign key.
        assert!(
            workbench
                .save_workspace_preferences("ghost", &serde_json::json!({}))
                .await
                .is_err()
        );
    });
}

#[test]
fn rfc3339_timestamps_are_utc_and_well_formed() {
    let epoch = rfc3339_utc(std::time::SystemTime::UNIX_EPOCH);
    assert_eq!(epoch, "1970-01-01T00:00:00Z");
    // 2026-11-30T00:00:00Z = 1_795_996_800 seconds after the epoch.
    let instant = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_795_996_800);
    assert_eq!(rfc3339_utc(instant), "2026-11-30T00:00:00Z");
}
