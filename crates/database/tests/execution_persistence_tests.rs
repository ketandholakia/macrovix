use macrovix_database::Store;
use macrovix_database::execution::{
    BatchItemPersistence, MAX_DB_HISTORY_RUNS, MAX_DB_LOG_LINES, NewExecutionRun,
};
use macrovix_security::Scope;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

fn temp_db_path(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    path.push(format!("macrovix_db_test_{name}_{nanos}.sqlite"));
    path
}

async fn setup_workspace_and_project(store: &Store, ws: &str, proj: &str) {
    store
        .register_workspace(ws, &PathBuf::from(format!("D:\\tmp\\{ws}")))
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
         VALUES (?, ?, ?, ?, '2026-12-02T00:00:00Z')",
    )
    .bind(proj)
    .bind(ws)
    .bind(format!("Proj {proj}"))
    .bind(format!("D:\\tmp\\{ws}\\{proj}\\macrovix.json"))
    .execute(store.pool_handle())
    .await
    .unwrap();
}

#[tokio::test]
async fn fresh_migration_0007_and_grant_scopes_work_without_activating_external_or_native() {
    let db_path = temp_db_path("fresh_0007");
    let store = Store::open(&db_path).await.unwrap();
    setup_workspace_and_project(&store, "ws_1", "proj_1").await;

    let future = SystemTime::now() + Duration::from_secs(600);
    let grant_id = store
        .issue_grant("studio-broker", "ws_1", Scope::ExecuteMock, future)
        .await
        .unwrap();
    assert!(grant_id > 0);

    let active = store
        .active_grant_with_id(
            "studio-broker",
            "ws_1",
            Scope::ExecuteMock,
            SystemTime::now(),
        )
        .await
        .unwrap();
    assert!(active.is_some());

    // execute_runtime and execute_native must remain rejected at SQLite CHECK level
    for disallowed in ["execute_runtime", "execute_native"] {
        let res = sqlx::query(
            "INSERT INTO authorization_grants(actor, workspace_id, scope, expires_at)
             VALUES ('studio-broker', 'ws_1', ?, ?)",
        )
        .bind(disallowed)
        .bind(9_999_999_999_999i64)
        .execute(store.pool_handle())
        .await;
        assert!(res.is_err(), "{disallowed} must not be active in 0007");
    }

    store.close().await;
    let _ = std::fs::remove_file(db_path);
}

#[tokio::test]
async fn upgrade_from_0006_preserves_existing_grants_and_workspaces() {
    let db_path = temp_db_path("upgrade_0006");
    let options = SqliteConnectOptions::new()
        .filename(&db_path)
        .create_if_missing(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();

    // Apply migrations 0001..0006 manually via sqlx_migrations-like raw execution
    let mut pre_migrator = sqlx::migrate!("../../migrations");
    pre_migrator.migrations.to_mut().retain(|m| m.version <= 6);
    pre_migrator.run(&pool).await.unwrap();

    sqlx::query("INSERT INTO workspaces(id, canonical_path) VALUES ('ws_old', 'D:\\old')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO authorization_grants(actor, workspace_id, scope, expires_at)
         VALUES ('studio-broker', 'ws_old', 'workbench_write', 9999999999999)",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;

    // Now open with full Store (runs 0007)
    let store = Store::open(&db_path).await.unwrap();
    assert!(store.workspace_known("ws_old").await.unwrap());
    let preserved = store
        .active_grant(
            "studio-broker",
            "ws_old",
            Scope::WorkbenchWrite,
            SystemTime::now(),
        )
        .await
        .unwrap();
    assert!(preserved.is_some());

    store.close().await;
    let _ = std::fs::remove_file(db_path);
}

#[tokio::test]
async fn execution_runs_enforce_fk_state_immutability_logs_retention_and_recovery() {
    let db_path = temp_db_path("runs_and_recovery");
    let store = Store::open(&db_path).await.unwrap();
    setup_workspace_and_project(&store, "ws_1", "proj_1").await;
    setup_workspace_and_project(&store, "ws_2", "proj_2").await;

    let future = SystemTime::now() + Duration::from_secs(600);
    let grant_id = store
        .issue_grant("studio-broker", "ws_1", Scope::ExecuteMock, future)
        .await
        .unwrap();

    // Invalid project/workspace relationship rejected
    assert!(
        store
            .create_execution_run(&NewExecutionRun {
                execution_id: "exec_bad_fk",
                workspace_id: "ws_1",
                project_id: "proj_2",
                actor: "studio-broker",
                runtime: "mock",
                session_id: "sess_1",
                generation: 1,
                grant_id,
                grant_scope: "execute_mock",
                context_id: "ctx_1",
                created_at: 100,
            })
            .await
            .is_err()
    );

    // Create valid run and duplicate execution_id rejected
    let run = NewExecutionRun {
        execution_id: "exec_1",
        workspace_id: "ws_1",
        project_id: "proj_1",
        actor: "studio-broker",
        runtime: "mock",
        session_id: "sess_1",
        generation: 1,
        grant_id,
        grant_scope: "execute_mock",
        context_id: "ctx_1",
        created_at: 100,
    };
    store.create_execution_run(&run).await.unwrap();
    assert!(store.create_execution_run(&run).await.is_err());

    // Impossible (lifecycle, rpc_outcome) rejected at DB level
    assert!(
        sqlx::query(
            "UPDATE execution_runs SET lifecycle = 'completed', rpc_outcome = 'NOT_DISPATCHED'
             WHERE execution_id = 'exec_1'",
        )
        .execute(store.pool_handle())
        .await
        .is_err()
    );

    // Record dispatch intent then finalize with secret-containing logs & truncation
    store
        .record_dispatch_intent("exec_1", 1, 105)
        .await
        .unwrap();
    let mut raw_logs = vec!["Connecting with token=secret_xyz".to_string()];
    for i in 0..MAX_DB_LOG_LINES + 5 {
        raw_logs.push(format!("line {i}"));
    }
    store
        .finalize_execution_run_with_logs(
            "exec_1",
            "ws_1",
            "studio-broker",
            1,
            "completed",
            "SUCCEEDED",
            false,
            "SUCCEEDED",
            "",
            "",
            &raw_logs,
            110,
        )
        .await
        .unwrap();

    // Terminal state immutability trigger prevents later overwrite
    assert!(
        sqlx::query("UPDATE execution_runs SET lifecycle = 'failed' WHERE execution_id = 'exec_1'")
            .execute(store.pool_handle())
            .await
            .is_err()
    );

    let logs = store
        .list_execution_logs("exec_1", "ws_1", "studio-broker")
        .await
        .unwrap();
    assert_eq!(logs.len(), MAX_DB_LOG_LINES);
    assert_eq!(logs[0].1, "Connecting with token=[REDACTED]");
    // Actor/workspace isolation
    assert!(
        store
            .list_execution_logs("exec_1", "ws_2", "studio-broker")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .list_execution_logs("exec_1", "ws_1", "other-actor")
            .await
            .unwrap()
            .is_empty()
    );

    // Create an UNKNOWN / interrupted run and verify restart reconciliation & eviction protection
    store
        .create_execution_run(&NewExecutionRun {
            execution_id: "exec_interrupted",
            workspace_id: "ws_1",
            project_id: "proj_1",
            actor: "studio-broker",
            runtime: "mock",
            session_id: "sess_1",
            generation: 1,
            grant_id,
            grant_scope: "execute_mock",
            context_id: "ctx_2",
            created_at: 200,
        })
        .await
        .unwrap();
    store
        .record_dispatch_intent("exec_interrupted", 1, 205)
        .await
        .unwrap();

    let reconciled = store
        .reconcile_interrupted_runs_on_startup(210)
        .await
        .unwrap();
    assert_eq!(reconciled, 1);

    let unresolved = store.unresolved_recovery_runs("ws_1").await.unwrap();
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].execution_id, "exec_interrupted");
    assert_eq!(unresolved[0].rpc_outcome, "UNKNOWN");

    // Unresolved recovery record cannot be deleted directly
    assert!(
        sqlx::query("DELETE FROM execution_runs WHERE execution_id = 'exec_interrupted'")
            .execute(store.pool_handle())
            .await
            .is_err()
    );

    // Push > 128 ordinary runs; unresolved recovery record must NEVER be evicted
    for i in 0..(MAX_DB_HISTORY_RUNS + 4) {
        let id = format!("hist_{i}");
        store
            .create_execution_run(&NewExecutionRun {
                execution_id: &id,
                workspace_id: "ws_1",
                project_id: "proj_1",
                actor: "studio-broker",
                runtime: "mock",
                session_id: "sess_1",
                generation: 1,
                grant_id,
                grant_scope: "execute_mock",
                context_id: "ctx_h",
                created_at: 300 + i,
            })
            .await
            .unwrap();
        store.record_dispatch_intent(&id, 1, 300 + i).await.unwrap();
        store
            .finalize_execution_run_with_logs(
                &id,
                "ws_1",
                "studio-broker",
                1,
                "completed",
                "SUCCEEDED",
                false,
                "SUCCEEDED",
                "",
                "",
                &[],
                300 + i,
            )
            .await
            .unwrap();
    }
    assert_eq!(
        store.unresolved_recovery_runs("ws_1").await.unwrap().len(),
        1
    );

    // Record auditable recovery resolution (with digest evidence, not a bare bool)
    store
        .record_recovery_resolution(
            "exec_interrupted",
            "ws_1",
            "studio-broker",
            "mock-evidence-v1",
            &"a".repeat(64),
            999,
        )
        .await
        .unwrap();
    assert!(
        store
            .unresolved_recovery_runs("ws_1")
            .await
            .unwrap()
            .is_empty()
    );

    // Batch run & per-item persistence (referencing a retained recent execution_id)
    let retained_exec_id = format!("hist_{}", MAX_DB_HISTORY_RUNS + 3);
    store
        .persist_batch_run(
            "batch_1",
            "ws_1",
            "proj_1",
            "studio-broker",
            "mock",
            "fail",
            1,
            1,
            1000,
            &[
                BatchItemPersistence {
                    item_id: "i1",
                    execution_id: Some(&retained_exec_id),
                    item_order: 0,
                    source_path: "src/a.bas",
                    output_path: "dist/a.out",
                    collision_policy: "fail",
                    lifecycle: "completed",
                    rpc_outcome: "SUCCEEDED",
                    partial_completion: false,
                    recovery_required: false,
                    detail: "ok",
                },
                BatchItemPersistence {
                    item_id: "i2",
                    execution_id: None,
                    item_order: 1,
                    source_path: "src/b.bas",
                    output_path: "dist/b.out",
                    collision_policy: "fail",
                    lifecycle: "collisionRefused",
                    rpc_outcome: "NOT_DISPATCHED",
                    partial_completion: true,
                    recovery_required: false,
                    detail: "collision",
                },
            ],
        )
        .await
        .unwrap();

    store.close().await;
    let _ = std::fs::remove_file(db_path);
}
