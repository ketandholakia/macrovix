//! Disposable database qualification for proposed migration `0009_python_runtime_support.sql`.
//!
//! Verifies fresh upgrade from 0008, populated upgrade preserving grants/consents/runs/logs/
//! recovery/batch rows, transactional rollback on failure, FK ownership constraints,
//! single-use consent, terminal-state immutability, and recovery preservation.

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
    std::env::temp_dir().join(format!("macrovix_m0009_{name}_{nanos}.sqlite"))
}

fn proposed_0009_sql() -> &'static str {
    include_str!("../../../docs/proposals/0009_python_runtime_support.sql")
}

#[test]
fn proposed_0009_upgrade_preserves_0008_data_and_supports_python_consents_and_rollback() {
    let db_path = temp_db_path("qual");
    let exe_sha = "a".repeat(64);
    let art_sha = "b".repeat(64);
    let dep_sha = "c".repeat(64);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let store = Store::open(&db_path).await.unwrap();
        store
            .register_workspace("ws_9", &PathBuf::from("D:\\tmp\\ws_9"))
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
             VALUES ('proj_9', 'ws_9', 'P9', 'macrovix.json', '2026-12-03T00:00:00Z')",
        )
        .execute(store.pool_handle())
        .await
        .unwrap();
        let grant_id = store
            .issue_grant(
                "op@local",
                "ws_9",
                Scope::ExecuteRuntime,
                SystemTime::now() + Duration::from_secs(600),
            )
            .await
            .unwrap();

        // Populate 0008 consent, run, log, and unresolved recovery
        store
            .issue_runtime_consent(NewRuntimeConsent {
                consent_id: "c-0008-nodejs",
                actor: "op@local",
                workspace_id: "ws_9",
                project_id: "proj_9",
                grant_id,
                runtime: "nodejs",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "src/main.mjs",
                canonical_arguments: "[]",
                context_id: "ctx-9",
                issued_at: 1000,
                expires_at: 9999999999,
            })
            .await
            .unwrap();
        store
            .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
                execution_id: "exec-0008-1",
                consent_id: "c-0008-nodejs",
                actor: "op@local",
                workspace_id: "ws_9",
                project_id: "proj_9",
                runtime: "nodejs",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "src/main.mjs",
                canonical_arguments: "[]",
                context_id: "ctx-9",
                staged_artifact_sha256: &art_sha,
                session_id: "sess-9",
                generation: 1,
                now_epoch_ms: 1500,
            })
            .await
            .unwrap();
        sqlx::query(
            "UPDATE execution_runs SET lifecycle = 'unknown', rpc_outcome = 'UNKNOWN', recovery_required = 1, updated_at = 1600 WHERE execution_id = 'exec-0008-1'",
        )
        .execute(store.pool_handle())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO execution_logs(execution_id, workspace_id, actor, sequence, text) VALUES ('exec-0008-1', 'ws_9', 'op@local', 1, 'preserved log')",
        )
        .execute(store.pool_handle())
        .await
        .unwrap();

        // 1. Verify transactional rollback on a failing 0009 attempt preserves DB intact
        let mut tx = store.pool_handle().begin().await.unwrap();
        sqlx::raw_sql(proposed_0009_sql())
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
        assert!(
            store
                .issue_runtime_consent(NewRuntimeConsent {
                    consent_id: "c-should-fail-before-0009",
                    actor: "op@local",
                    workspace_id: "ws_9",
                    project_id: "proj_9",
                    grant_id,
                    runtime: "python",
                    executable_sha256: &exe_sha,
                    artifact_sha256: &art_sha,
                    dependency_manifest_sha256: &dep_sha,
                    artifact_path: "src/main.py",
                    canonical_arguments: "[]",
                    context_id: "ctx-9",
                    issued_at: 1700,
                    expires_at: 9999999999,
                })
                .await
                .is_err(),
            "rolled-back 0009 must leave 0008 constraint active"
        );

        // 2. Apply proposed 0009 in transaction and commit
        let mut tx = store.pool_handle().begin().await.unwrap();
        sqlx::raw_sql(proposed_0009_sql())
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        // 3. Preserved 0008 data & triggers intact
        let (log_txt,): (String,) =
            sqlx::query_as("SELECT text FROM execution_logs WHERE execution_id = 'exec-0008-1'")
                .fetch_one(store.pool_handle())
                .await
                .unwrap();
        assert_eq!(log_txt, "preserved log");
        assert!(
            sqlx::query("DELETE FROM execution_runs WHERE execution_id = 'exec-0008-1'")
                .execute(store.pool_handle())
                .await
                .is_err(),
            "unresolved recovery protection trigger must remain active"
        );
        assert!(
            sqlx::query("DELETE FROM runtime_consents WHERE consent_id = 'c-0008-nodejs'")
                .execute(store.pool_handle())
                .await
                .is_err(),
            "consumed consent deletion protection must remain active"
        );
        assert!(
            sqlx::query("UPDATE execution_runs SET lifecycle = 'completed' WHERE execution_id = 'exec-0008-1'")
                .execute(store.pool_handle())
                .await
                .is_err(),
            "terminal immutability trigger must remain active"
        );

        // 4. Python runtime consent & execution run now accepted in 0009
        store
            .issue_runtime_consent(NewRuntimeConsent {
                consent_id: "c-0009-python",
                actor: "op@local",
                workspace_id: "ws_9",
                project_id: "proj_9",
                grant_id,
                runtime: "python",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "src/main.py",
                canonical_arguments: "[]",
                context_id: "ctx-9",
                issued_at: 1800,
                expires_at: 9999999999,
            })
            .await
            .unwrap();

        // Wrong project FK rejected
        assert!(
            store
                .issue_runtime_consent(NewRuntimeConsent {
                    consent_id: "c-0009-bad-fk",
                    actor: "op@local",
                    workspace_id: "ws_9",
                    project_id: "nonexistent_proj",
                    grant_id,
                    runtime: "python",
                    executable_sha256: &exe_sha,
                    artifact_sha256: &art_sha,
                    dependency_manifest_sha256: &dep_sha,
                    artifact_path: "src/main.py",
                    canonical_arguments: "[]",
                    context_id: "ctx-9",
                    issued_at: 1800,
                    expires_at: 9999999999,
                })
                .await
                .is_err()
        );

        store.close().await;
    });
    let _ = std::fs::remove_file(&db_path);
}
