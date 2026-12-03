//! Disposable database qualification for proposed migration `0010_stage_f_authorization.sql`.
//! Does NOT register `0010` in `migrations/`.

use macrovix_database::Store;
use macrovix_database::execution::{NewRuntimeConsent, RuntimeConsentConsumeRequest};
use macrovix_security::Scope;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_db_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("macrovix_m0010_{name}_{nanos}.sqlite"))
}

fn proposed_0010_sql() -> &'static str {
    include_str!("../../../docs/proposals/0010_stage_f_authorization.sql")
}

#[test]
fn proposed_0010_upgrade_preserves_0009_data_and_supports_build_and_debug_tables() {
    let db_path = temp_db_path("qual");
    let exe_sha = "1".repeat(64);
    let art_sha = "2".repeat(64);
    let dep_sha = "3".repeat(64);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let store = Store::open(&db_path).await.unwrap();
        store
            .register_workspace("ws_10", &PathBuf::from("D:\\tmp\\ws_10"))
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
             VALUES ('proj_10', 'ws_10', 'P10', 'macrovix.json', '2026-12-03T00:00:00Z')",
        )
        .execute(store.pool_handle())
        .await
        .unwrap();
        let grant_id = store
            .issue_grant(
                "op@local",
                "ws_10",
                Scope::ExecuteRuntime,
                SystemTime::now() + Duration::from_secs(600),
            )
            .await
            .unwrap();

        // Populate 0009 consent & run
        store
            .issue_runtime_consent(NewRuntimeConsent {
                consent_id: "c-0009-py",
                actor: "op@local",
                workspace_id: "ws_10",
                project_id: "proj_10",
                grant_id,
                runtime: "python",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "src/main.py",
                canonical_arguments: "[]",
                context_id: "ctx-10",
                issued_at: 1000,
                expires_at: 9999999999,
            })
            .await
            .unwrap();
        store
            .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
                execution_id: "exec-0009-1",
                consent_id: "c-0009-py",
                actor: "op@local",
                workspace_id: "ws_10",
                project_id: "proj_10",
                runtime: "python",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "src/main.py",
                canonical_arguments: "[]",
                context_id: "ctx-10",
                staged_artifact_sha256: &art_sha,
                session_id: "sess-10",
                generation: 1,
                now_epoch_ms: 1500,
            })
            .await
            .unwrap();

        // 1. Transactional rollback leaves 0009 constraint active
        sqlx::query("PRAGMA foreign_keys = OFF")
            .execute(store.pool_handle())
            .await
            .unwrap();
        let mut rb_tx = store.pool_handle().begin().await.unwrap();
        sqlx::raw_sql(proposed_0010_sql())
            .execute(&mut *rb_tx)
            .await
            .unwrap();
        rb_tx.rollback().await.unwrap();
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(store.pool_handle())
            .await
            .unwrap();
        assert!(
            sqlx::query(
                "INSERT INTO authorization_grants(actor, workspace_id, scope, expires_at)
                 VALUES ('op@local', 'ws_10', 'build_workspace', 9999999999)",
            )
            .execute(store.pool_handle())
            .await
            .is_err(),
            "rolled-back 0010 must leave 0009 scope constraint active"
        );

        // 2. Apply proposed 0010 & commit
        sqlx::query("PRAGMA foreign_keys = OFF")
            .execute(store.pool_handle())
            .await
            .unwrap();
        let mut tx = store.pool_handle().begin().await.unwrap();
        sqlx::raw_sql(proposed_0010_sql())
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(store.pool_handle())
            .await
            .unwrap();

        // 3. Preserved 0009 data intact
        let (cnt,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM execution_runs WHERE execution_id = 'exec-0009-1'")
                .fetch_one(store.pool_handle())
                .await
                .unwrap();
        assert_eq!(cnt, 1);

        // 4. build_workspace & debug_external grants + tables work and enforce FK
        sqlx::query(
            "INSERT INTO authorization_grants(id, actor, workspace_id, scope, expires_at)
             VALUES (100, 'op@local', 'ws_10', 'build_workspace', 9999999999)",
        )
        .execute(store.pool_handle())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO authorization_grants(id, actor, workspace_id, scope, expires_at)
             VALUES (101, 'op@local', 'ws_10', 'debug_external', 9999999999)",
        )
        .execute(store.pool_handle())
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO build_runs(build_id, actor, workspace_id, project_id, grant_id, assembly_name, target_framework, source_revision, csproj_sha256, lifecycle, created_at, updated_at)
             VALUES ('b-1', 'op@local', 'ws_10', 'proj_10', 100, 'App', 'net10.0', 'rev1', 'cs1', 'completed', 1000, 2000)",
        )
        .execute(store.pool_handle())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO external_debug_sessions(session_id, actor, workspace_id, project_id, grant_id, adapter, adapter_sha256, artifact_path, artifact_sha256, source_revision, lifecycle, created_at, updated_at)
             VALUES ('dbg-1', 'op@local', 'ws_10', 'proj_10', 101, 'netcoredbg', 'sha', 'bin/App.dll', 'asha', 'rev1', 'terminated', 1000, 2000)",
        )
        .execute(store.pool_handle())
        .await
        .unwrap();

        // Wrong project FK rejected
        assert!(
            sqlx::query(
                "INSERT INTO build_runs(build_id, actor, workspace_id, project_id, grant_id, assembly_name, target_framework, source_revision, csproj_sha256, lifecycle, created_at, updated_at)
                 VALUES ('b-bad', 'op@local', 'ws_10', 'bad_proj', 100, 'App', 'net10.0', 'rev1', 'cs1', 'completed', 1000, 2000)",
            )
            .execute(store.pool_handle())
            .await
            .is_err()
        );

        store.close().await;
    });
    let _ = std::fs::remove_file(&db_path);
}
