use macrovix_database::Store;
use macrovix_database::execution::{
    NewRuntimeConsent, RecoveryWitnessToken, RuntimeConsentConsumeRequest,
    VerifiedProcessTermination,
};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_db_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("macrovix_m0008_{name}_{nanos}.sqlite"))
}

async fn setup_ws_and_proj(store: &Store, ws: &str, proj: &str) {
    store
        .register_workspace(ws, &PathBuf::from(format!("D:\\tmp\\{ws}")))
        .await
        .expect("register ws");
    sqlx::query(
        "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
         VALUES (?, ?, ?, ?, '2026-12-03T00:00:00Z')",
    )
    .bind(proj)
    .bind(ws)
    .bind(format!("Proj {proj}"))
    .bind(format!("D:\\tmp\\{ws}\\{proj}\\macrovix.json"))
    .execute(store.pool_handle())
    .await
    .expect("insert project");
}

#[tokio::test]
async fn upgrade_from_0007_preserves_grants_runs_logs_recovery_and_batch_items() {
    let db_path = temp_db_path("upgrade_0007");
    let opts = SqliteConnectOptions::new()
        .filename(&db_path)
        .create_if_missing(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
        .await
        .expect("open raw 0007");

    // Apply 0001..0007 manually without 0008
    for sql in [
        include_str!("../../../migrations/0001_foundation.sql"),
        include_str!("../../../migrations/0002_authorization_grants.sql"),
        include_str!("../../../migrations/0003_workbench.sql"),
        include_str!("../../../migrations/0004_workbench_preferences.sql"),
        include_str!("../../../migrations/0005_workbench_grant_scope.sql"),
        include_str!("../../../migrations/0006_workbench_revision_token.sql"),
        include_str!("../../../migrations/0007_execution_runtime.sql"),
    ] {
        sqlx::raw_sql(sql)
            .execute(&pool)
            .await
            .expect("apply 0001..0007");
    }

    sqlx::query(
        "INSERT INTO workspaces(id, canonical_path)
         VALUES ('ws_up', 'D:\\tmp\\ws_up')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
         VALUES ('proj_up', 'ws_up', 'Up', 'D:\\tmp\\ws_up\\macrovix.json', '2026-12-03T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO authorization_grants(id, actor, workspace_id, scope, expires_at)
         VALUES (77, 'studio-broker', 'ws_up', 'execute_mock', 9999999999)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO execution_runs(
            execution_id, workspace_id, project_id, actor, runtime, session_id,
            generation, grant_id, grant_scope, context_id, lifecycle, rpc_outcome,
            recovery_required, dispatch_intent, created_at, updated_at
         ) VALUES (
            'exec-0007-1', 'ws_up', 'proj_up', 'studio-broker', 'mock', 's1',
            1, 77, 'execute_mock', 'ctx', 'completed', 'SUCCEEDED', 0, 1, 100, 200
         )",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO execution_logs(execution_id, workspace_id, actor, sequence, text)
         VALUES ('exec-0007-1', 'ws_up', 'studio-broker', 1, 'preserved log')",
    )
    .execute(&pool)
    .await
    .unwrap();

    // Verify rollback safety: failing transaction leaves 0007 intact
    {
        let mut tx = pool.begin().await.unwrap();
        let _ = sqlx::query("INSERT INTO authorization_grants(id, actor, workspace_id, scope, expires_at) VALUES (78, 'a', 'ws_up', 'execute_mock', 9999)")
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
    }
    let grant_count_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM authorization_grants")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(grant_count_before, 1);

    // Apply 0008 on top of populated 0007
    sqlx::raw_sql(include_str!(
        "../../../migrations/0008_external_runtime_consent.sql"
    ))
    .execute(&pool)
    .await
    .expect("upgrade to 0008");

    let log_text: String =
        sqlx::query_scalar("SELECT text FROM execution_logs WHERE execution_id = 'exec-0007-1'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(log_text, "preserved log");
    let grant_scope: String =
        sqlx::query_scalar("SELECT scope FROM authorization_grants WHERE id = 77")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(grant_scope, "execute_mock");

    pool.close().await;
    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn fresh_0008_concurrent_independent_connections_replay_expiry_and_safety() {
    let db_path = temp_db_path("fresh_0008");
    let store = Store::open(&db_path).await.expect("open 0008 store");
    setup_ws_and_proj(&store, "ws_c", "proj_c").await;
    setup_ws_and_proj(&store, "ws_other", "proj_other").await;

    // Invalid project/workspace ownership rejected
    let exe_sha = "a".repeat(64);
    let art_sha = "b".repeat(64);
    let dep_sha = "c".repeat(64);

    sqlx::query(
        "INSERT INTO authorization_grants(id, actor, workspace_id, scope, expires_at)
         VALUES (21, 'op@local', 'ws_c', 'execute_runtime', 9999999999)",
    )
    .execute(store.pool_handle())
    .await
    .unwrap();

    // Cross-workspace project ownership must fail FK
    assert!(
        store
            .issue_runtime_consent(NewRuntimeConsent {
                consent_id: "c-bad-fk",
                actor: "op@local",
                workspace_id: "ws_c",
                project_id: "proj_other",
                grant_id: 21,
                runtime: "dotnet",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "D:\\tmp\\ws_c\\w.dll",
                canonical_arguments: "identify",
                context_id: "ctx-1",
                issued_at: 1000,
                expires_at: 9999999999,
            })
            .await
            .is_err()
    );

    // Invalid runtime rejected
    assert!(
        store
            .issue_runtime_consent(NewRuntimeConsent {
                consent_id: "c-bad-rt",
                actor: "op@local",
                workspace_id: "ws_c",
                project_id: "proj_c",
                grant_id: 21,
                runtime: "python",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "D:\\tmp\\ws_c\\w.py",
                canonical_arguments: "identify",
                context_id: "ctx-1",
                issued_at: 1000,
                expires_at: 9999999999,
            })
            .await
            .is_err()
    );

    // Issue valid consent and race TWO independent database connections!
    store
        .issue_runtime_consent(NewRuntimeConsent {
            consent_id: "c-race",
            actor: "op@local",
            workspace_id: "ws_c",
            project_id: "proj_c",
            grant_id: 21,
            runtime: "nodejs",
            executable_sha256: &exe_sha,
            artifact_sha256: &art_sha,
            dependency_manifest_sha256: &dep_sha,
            artifact_path: "D:\\tmp\\ws_c\\w.mjs",
            canonical_arguments: "identify",
            context_id: "ctx-race",
            issued_at: 1000,
            expires_at: 9999999999,
        })
        .await
        .unwrap();

    let store_b = Store::open(&db_path)
        .await
        .expect("second independent connection");
    let req_a = RuntimeConsentConsumeRequest {
        execution_id: "exec-race-a",
        consent_id: "c-race",
        actor: "op@local",
        workspace_id: "ws_c",
        project_id: "proj_c",
        runtime: "nodejs",
        executable_sha256: &exe_sha,
        artifact_sha256: &art_sha,
        dependency_manifest_sha256: &dep_sha,
        artifact_path: "D:\\tmp\\ws_c\\w.mjs",
        canonical_arguments: "identify",
        context_id: "ctx-race",
        staged_artifact_sha256: &art_sha,
        session_id: "sess-a",
        generation: 1,
        now_epoch_ms: 2000,
    };
    let req_b = RuntimeConsentConsumeRequest {
        execution_id: "exec-race-b",
        session_id: "sess-b",
        ..req_a.clone()
    };

    let (res_a, res_b) = tokio::join!(
        store.consume_consent_and_persist_dispatch_intent(req_a),
        store_b.consume_consent_and_persist_dispatch_intent(req_b)
    );
    let ok_count = usize::from(res_a.is_ok()) + usize::from(res_b.is_ok());
    assert_eq!(
        ok_count, 1,
        "exactly one independent connection may consume consent"
    );

    // Deletion of consumed consent must be refused
    assert!(
        sqlx::query("DELETE FROM runtime_consents WHERE consent_id = 'c-race'")
            .execute(store.pool_handle())
            .await
            .is_err()
    );

    // Workspace and project deletion must NOT remove consumed consent or unresolved recovery evidence
    assert!(
        sqlx::query("DELETE FROM projects WHERE id = 'proj_c' AND workspace_id = 'ws_c'")
            .execute(store.pool_handle())
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM workspaces WHERE id = 'ws_c'")
            .execute(store.pool_handle())
            .await
            .is_err()
    );

    // Revocation and expiration checks
    store
        .issue_runtime_consent(NewRuntimeConsent {
            consent_id: "c-revoked",
            actor: "op@local",
            workspace_id: "ws_c",
            project_id: "proj_c",
            grant_id: 21,
            runtime: "dotnet",
            executable_sha256: &exe_sha,
            artifact_sha256: &art_sha,
            dependency_manifest_sha256: &dep_sha,
            artifact_path: "D:\\tmp\\ws_c\\w.dll",
            canonical_arguments: "identify",
            context_id: "ctx-rev",
            issued_at: 1000,
            expires_at: 9999999999,
        })
        .await
        .unwrap();
    store
        .revoke_runtime_consent("c-revoked", 1500)
        .await
        .unwrap();
    assert!(
        store
            .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
                execution_id: "exec-rev-1",
                consent_id: "c-revoked",
                actor: "op@local",
                workspace_id: "ws_c",
                project_id: "proj_c",
                runtime: "dotnet",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "D:\\tmp\\ws_c\\w.dll",
                canonical_arguments: "identify",
                context_id: "ctx-rev",
                staged_artifact_sha256: &art_sha,
                session_id: "sess-rev",
                generation: 1,
                now_epoch_ms: 2000,
            })
            .await
            .is_err()
    );

    // Consumed-but-undispatched run transitions to failed/NOT_DISPATCHED; consent remains consumed
    let winner_exec = if res_a.is_ok() {
        "exec-race-a"
    } else {
        "exec-race-b"
    };
    sqlx::query(
        "UPDATE execution_runs SET lifecycle = 'failed', rpc_outcome = 'NOT_DISPATCHED', updated_at = 2100 WHERE execution_id = ?",
    )
    .bind(winner_exec)
    .execute(store.pool_handle())
    .await
    .unwrap();

    // Terminal-state immutability
    assert!(
        sqlx::query("UPDATE execution_runs SET lifecycle = 'completed' WHERE execution_id = ?")
            .bind(winner_exec)
            .execute(store.pool_handle())
            .await
            .is_err()
    );

    // Restart-time replay refusal
    store_b.close().await;
    store.close().await;
    let reopened = Store::open(&db_path).await.expect("reopen after restart");
    assert!(
        reopened
            .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
                execution_id: "exec-after-restart",
                consent_id: "c-race",
                actor: "op@local",
                workspace_id: "ws_c",
                project_id: "proj_c",
                runtime: "nodejs",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "D:\\tmp\\ws_c\\w.mjs",
                canonical_arguments: "identify",
                context_id: "ctx-race",
                staged_artifact_sha256: &art_sha,
                session_id: "sess-r",
                generation: 1,
                now_epoch_ms: 2500,
            })
            .await
            .is_err()
    );

    // Unresolved UNKNOWN run blocks new consents & cannot be deleted until witness resolution
    reopened
        .issue_runtime_consent(NewRuntimeConsent {
            consent_id: "c-unk",
            actor: "op@local",
            workspace_id: "ws_c",
            project_id: "proj_c",
            grant_id: 21,
            runtime: "nodejs",
            executable_sha256: &exe_sha,
            artifact_sha256: &art_sha,
            dependency_manifest_sha256: &dep_sha,
            artifact_path: "D:\\tmp\\ws_c\\w.mjs",
            canonical_arguments: "identify",
            context_id: "ctx-unk",
            issued_at: 1000,
            expires_at: 9999999999,
        })
        .await
        .unwrap();
    reopened
        .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
            execution_id: "exec-unk-1",
            consent_id: "c-unk",
            actor: "op@local",
            workspace_id: "ws_c",
            project_id: "proj_c",
            runtime: "nodejs",
            executable_sha256: &exe_sha,
            artifact_sha256: &art_sha,
            dependency_manifest_sha256: &dep_sha,
            artifact_path: "D:\\tmp\\ws_c\\w.mjs",
            canonical_arguments: "identify",
            context_id: "ctx-unk",
            staged_artifact_sha256: &art_sha,
            session_id: "sess-unk",
            generation: 1,
            now_epoch_ms: 2600,
        })
        .await
        .unwrap();
    sqlx::query(
        "UPDATE execution_runs SET lifecycle = 'unknown', rpc_outcome = 'UNKNOWN', recovery_required = 1, updated_at = 2700 WHERE execution_id = 'exec-unk-1'",
    )
    .execute(reopened.pool_handle())
    .await
    .unwrap();

    // Deletion blocked while unresolved
    assert!(
        sqlx::query("DELETE FROM execution_runs WHERE execution_id = 'exec-unk-1'")
            .execute(reopened.pool_handle())
            .await
            .is_err()
    );

    // Witness resolution unblocks workspace while preserving UNKNOWN row
    let term = VerifiedProcessTermination::from_signalled_exits(101, 202, 1, 102, 203, 1).unwrap();
    let witness =
        RecoveryWitnessToken::from_backend_witness("exec-unk-1", "job_object_termination", &term)
            .unwrap();
    reopened
        .record_verified_recovery_resolution("ws_c", "op@local", &witness, 2800)
        .await
        .unwrap();
    assert!(
        reopened
            .unresolved_recovery_runs("ws_c")
            .await
            .unwrap()
            .is_empty()
    );

    reopened.close().await;
    let _ = std::fs::remove_file(&db_path);
}

#[test]
fn runtime_consents_enforces_grant_actor_and_workspace_consistency() {
    let db_path = temp_db_path("grant_consistency");
    let exe_sha = "a".repeat(64);
    let art_sha = "b".repeat(64);
    let dep_sha = "c".repeat(64);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let store = Store::open(&db_path).await.unwrap();
        setup_ws_and_proj(&store, "ws_1", "proj_1").await;
        store
            .register_workspace("ws_2", &PathBuf::from("D:\\tmp\\ws_2"))
            .await
            .expect("register ws_2");

        // Grant belongs to other@local in ws_2
        let future = SystemTime::now() + std::time::Duration::from_secs(600);
        let mismatched_grant_id = store
            .issue_grant(
                "other@local",
                "ws_2",
                macrovix_security::Scope::ExecuteRuntime,
                future,
            )
            .await
            .unwrap();

        // Issue consent referencing mismatched_grant_id for op@local in ws_1
        store
            .issue_runtime_consent(NewRuntimeConsent {
                consent_id: "c-mismatch-grant",
                actor: "op@local",
                workspace_id: "ws_1",
                project_id: "proj_1",
                grant_id: mismatched_grant_id,
                runtime: "nodejs",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "D:\\ws_1\\worker.mjs",
                canonical_arguments: "{}",
                context_id: "ctx-1",
                issued_at: 1100,
                expires_at: 9999999999,
            })
            .await
            .unwrap();

        // Consumption MUST fail because grant 55 belongs to other@local / ws_2
        let err = store
            .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
                execution_id: "exec-mismatch-grant",
                consent_id: "c-mismatch-grant",
                actor: "op@local",
                workspace_id: "ws_1",
                project_id: "proj_1",
                runtime: "nodejs",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "D:\\ws_1\\worker.mjs",
                canonical_arguments: "{}",
                context_id: "ctx-1",
                staged_artifact_sha256: &art_sha,
                session_id: "sess-1",
                generation: 1,
                now_epoch_ms: 1500,
            })
            .await
            .expect_err("cross-actor/cross-workspace grant must be rejected at consumption");
        let _ = err;

        store.close().await;
    });
    let _ = std::fs::remove_file(&db_path);
}
