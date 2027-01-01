use macrovix_database::Store;
use macrovix_database::execution::{
    BatchItemPersistence, ExternalBatchItemInit, ExternalBatchItemUpdate, NewRuntimeConsent,
    RecoveryWitnessToken, RuntimeConsentConsumeRequest, VerifiedBatchRecoveryEvidence,
};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_db_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("macrovix_m0014_{name}_{nanos}.sqlite"))
}

#[tokio::test]
async fn upgrade_from_0013_preserves_batch_history_and_reconciles_external_batches() {
    let db_path = temp_db_path("upgrade_0014");
    let opts = SqliteConnectOptions::new()
        .filename(&db_path)
        .create_if_missing(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
        .await
        .expect("open 0013 db");

    for sql in [
        include_str!("../../../migrations/0001_foundation.sql"),
        include_str!("../../../migrations/0002_authorization_grants.sql"),
        include_str!("../../../migrations/0003_workbench.sql"),
        include_str!("../../../migrations/0004_workbench_preferences.sql"),
        include_str!("../../../migrations/0005_workbench_grant_scope.sql"),
        include_str!("../../../migrations/0006_workbench_revision_token.sql"),
        include_str!("../../../migrations/0007_execution_runtime.sql"),
        include_str!("../../../migrations/0008_external_runtime_consent.sql"),
        include_str!("../../../migrations/0009_python_runtime_support.sql"),
        include_str!("../../../migrations/0010_stage_f_authorization.sql"),
        include_str!("../../../migrations/0011_authorization_grants_lookup_index.sql"),
        include_str!("../../../migrations/0012_build_recovery_resolutions.sql"),
        include_str!("../../../migrations/0013_build_watchdog_quiescence.sql"),
    ] {
        sqlx::raw_sql(sql)
            .execute(&pool)
            .await
            .expect("apply 0001..0013");
    }

    sqlx::query(
        "INSERT INTO workspaces(id, canonical_path)
         VALUES ('ws_b14', 'D:\\tmp\\ws_b14')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
         VALUES ('proj_b14', 'ws_b14', 'Batch Proj', 'D:\\tmp\\ws_b14\\macrovix.json', '2026-12-27T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO batch_runs(
            batch_id, workspace_id, project_id, actor, runtime,
            collision_policy, item_count, completed_count, failed_count, created_at
         ) VALUES ('b_old_mock', 'ws_b14', 'proj_b14', 'studio-broker', 'mock', 'fail', 1, 1, 0, 100)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO batch_items(
            batch_id, item_id, execution_id, item_order, source_path, output_path,
            collision_policy, lifecycle, rpc_outcome, partial_completion, recovery_required, detail
         ) VALUES ('b_old_mock', 'item_1', NULL, 0, 'src/a.vba', 'out/a.json', 'fail', 'completed', 'SUCCEEDED', 0, 0, 'ok')",
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::raw_sql(include_str!(
        "../../../migrations/0014_external_batch_persistence.sql"
    ))
    .execute(&pool)
    .await
    .expect("upgrade to 0014");

    let (preserved_rt, preserved_lc): (String, String) =
        sqlx::query_as("SELECT runtime, lifecycle FROM batch_runs WHERE batch_id = 'b_old_mock'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(preserved_rt, "mock");
    assert_eq!(preserved_lc, "completed");

    let item_rt: String = sqlx::query_scalar(
        "SELECT runtime FROM batch_items WHERE batch_id = 'b_old_mock' AND item_id = 'item_1'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(item_rt, "mock");
    pool.close().await;

    let fresh_path = temp_db_path("fresh_0014");
    let store = Store::open(&fresh_path)
        .await
        .expect("open fresh 0014 store");
    store
        .register_workspace("ws_b14", &PathBuf::from("D:\\tmp\\ws_b14"))
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
         VALUES ('proj_b14', 'ws_b14', 'Batch Proj', 'D:\\tmp\\ws_b14\\macrovix.json', '2026-12-27T00:00:00Z')",
    )
    .execute(store.pool_handle())
    .await
    .unwrap();

    // Verify mock persist_batch_run stays compatible with 0014 schema.
    store
        .persist_batch_run(
            "b_new_mock",
            "ws_b14",
            "proj_b14",
            "studio-broker",
            "mock",
            "skip",
            1,
            0,
            200,
            &[BatchItemPersistence {
                item_id: "m1",
                execution_id: None,
                item_order: 0,
                source_path: "src/m.vba",
                output_path: "out/m.json",
                collision_policy: "skip",
                lifecycle: "completed",
                rpc_outcome: "SUCCEEDED",
                partial_completion: false,
                recovery_required: false,
                detail: "mock ok",
            }],
        )
        .await
        .expect("mock batch_run remains compatible");

    // Issue execute_runtime grant and single-use consent for item 1, create external batch, simulate interruption.
    sqlx::query(
        "INSERT INTO authorization_grants(id, actor, workspace_id, scope, expires_at)
         VALUES (91, 'studio-broker', 'ws_b14', 'execute_runtime', 9999999999999)",
    )
    .execute(store.pool_handle())
    .await
    .unwrap();
    let sha = "a".repeat(64);
    store
        .issue_runtime_consent(NewRuntimeConsent {
            consent_id: "consent_ext_1",
            actor: "studio-broker",
            workspace_id: "ws_b14",
            project_id: "proj_b14",
            grant_id: 91,
            runtime: "nodejs",
            executable_sha256: &sha,
            artifact_sha256: &sha,
            dependency_manifest_sha256: &sha,
            artifact_path: "src/a.mjs",
            canonical_arguments: "[]",
            context_id: "prof_batch",
            issued_at: 300,
            expires_at: 9999999999999,
        })
        .await
        .unwrap();

    store
        .create_external_batch_run(
            "b_ext_1",
            "ws_b14",
            "proj_b14",
            "studio-broker",
            "mixed",
            "stop",
            2,
            350,
            &[
                ExternalBatchItemInit {
                    item_id: "i1",
                    runtime: "nodejs",
                    item_order: 0,
                    source_path: "src/a.mjs",
                    output_path: "out/a.json",
                },
                ExternalBatchItemInit {
                    item_id: "i2",
                    runtime: "dotnet",
                    item_order: 1,
                    source_path: "bin/w.dll",
                    output_path: "out/b.json",
                },
            ],
        )
        .await
        .expect("create external batch run");

    store
        .mark_external_batch_item_running("b_ext_1", "i1")
        .await
        .unwrap();
    store
        .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
            execution_id: "exec_ext_1",
            consent_id: "consent_ext_1",
            actor: "studio-broker",
            workspace_id: "ws_b14",
            project_id: "proj_b14",
            runtime: "nodejs",
            executable_sha256: &sha,
            artifact_sha256: &sha,
            dependency_manifest_sha256: &sha,
            artifact_path: "src/a.mjs",
            canonical_arguments: "[]",
            context_id: "prof_batch",
            staged_artifact_sha256: &sha,
            session_id: "batch_b_ext_1",
            generation: 1,
            now_epoch_ms: 360,
        })
        .await
        .unwrap();
    store
        .update_external_batch_item(ExternalBatchItemUpdate {
            batch_id: "b_ext_1",
            item_id: "i1",
            execution_id: Some("exec_ext_1"),
            consent_id: Some("consent_ext_1"),
            lifecycle: "running",
            rpc_outcome: "NOT_DISPATCHED",
            partial_completion: false,
            recovery_required: false,
            detail: "dispatched",
        })
        .await
        .unwrap();

    let count = store
        .reconcile_interrupted_runs_on_startup(500)
        .await
        .unwrap();
    assert!(count >= 3);

    let batch = store
        .get_batch_run("b_ext_1", "ws_b14", "studio-broker")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(batch.lifecycle, "unknown");
    assert!(batch.halted_on_unknown);
    assert!(batch.recovery_required);

    let items = store.list_batch_items("b_ext_1").await.unwrap();
    assert_eq!(items[0].lifecycle, "unknown");
    assert!(items[0].recovery_required);
    assert_eq!(items[0].execution_id.as_deref(), Some("exec_ext_1"));
    assert_eq!(items[0].consent_id.as_deref(), Some("consent_ext_1"));
    assert_eq!(items[1].lifecycle, "cancelled");
    assert_eq!(items[1].rpc_outcome, "NOT_DISPATCHED");

    // Unresolved batch recovery cannot be deleted and blocks new batches.
    assert!(
        sqlx::query("DELETE FROM batch_runs WHERE batch_id = 'b_ext_1'")
            .execute(store.pool_handle())
            .await
            .is_err()
    );
    assert!(
        store
            .create_external_batch_run(
                "b_blocked",
                "ws_b14",
                "proj_b14",
                "studio-broker",
                "nodejs",
                "fail",
                1,
                510,
                &[],
            )
            .await
            .is_err()
    );

    // Cannot clear batch recovery before linked execution recovery is resolved.
    let batch_ev = VerifiedBatchRecoveryEvidence::from_reconciled_batch(
        "b_ext_1".to_string(),
        "ws_b14".to_string(),
        520,
        true,
    )
    .unwrap();
    assert!(
        store
            .resolve_external_batch_recovery("b_ext_1", "ws_b14", "studio-broker", &batch_ev, 525,)
            .await
            .is_err()
    );

    let termination =
        macrovix_database::execution::VerifiedProcessTermination::from_signalled_exits(
            1001, 2002, 1, 1002, 2003, 1,
        )
        .unwrap();
    let token = RecoveryWitnessToken::from_backend_witness(
        "exec_ext_1",
        "job_object_quiescence",
        &termination,
    )
    .unwrap();
    store
        .record_verified_recovery_resolution("ws_b14", "studio-broker", &token, 535)
        .await
        .unwrap();

    store
        .resolve_external_batch_recovery("b_ext_1", "ws_b14", "studio-broker", &batch_ev, 540)
        .await
        .expect("resolved execution recovery unlocks batch recovery clearance");

    assert!(
        store
            .unresolved_batch_recovery_runs("ws_b14")
            .await
            .unwrap()
            .is_empty()
    );

    drop(store);
    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(&fresh_path);
}
