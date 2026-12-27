//! Production qualification for registered `0010_stage_f_authorization.sql`.
//! Verifies fresh 0010, populated 0009->0010 upgrade under `PRAGMA foreign_keys = ON`,
//! `PRAGMA foreign_key_check`, `PRAGMA integrity_check`, transactional rollback,
//! and build_consents/build_runs immutability & recovery protection.

use macrovix_database::Store;
use macrovix_database::execution::VerifiedDebugRecoveryEvidence;
use macrovix_security::Scope;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_db_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("macrovix_0010_{name}_{nanos}.sqlite"))
}

#[test]
fn fresh_0010_passes_fk_integrity_and_build_consent_immutability() {
    let db_path = temp_db_path("fresh");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let store = Store::open(&db_path).await.unwrap();
        let (fk_on,): (i64,) = sqlx::query_as("PRAGMA foreign_keys")
            .fetch_one(store.pool_handle())
            .await
            .unwrap();
        assert_eq!(fk_on, 1);

        let fk_violations: Vec<(String, i64, String, i64)> =
            sqlx::query_as("PRAGMA foreign_key_check")
                .fetch_all(store.pool_handle())
                .await
                .unwrap();
        assert!(fk_violations.is_empty());

        let (integrity,): (String,) = sqlx::query_as("PRAGMA integrity_check")
            .fetch_one(store.pool_handle())
            .await
            .unwrap();
        assert_eq!(integrity, "ok");

        store
            .register_workspace("ws_10f", &PathBuf::from("D:\\tmp\\ws_10f"))
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
             VALUES ('p_10f', 'ws_10f', 'P10F', 'macrovix.json', '2026-12-03T00:00:00Z')",
        )
        .execute(store.pool_handle())
        .await
        .unwrap();
        let grant_id = store
            .issue_grant(
                "op@local",
                "ws_10f",
                Scope::BuildWorkspace,
                SystemTime::now() + Duration::from_secs(600),
            )
            .await
            .unwrap();

        sqlx::query(
            "INSERT INTO build_consents(consent_id, actor, workspace_id, project_id, grant_id, assembly_name, target_framework, source_revision, csproj_sha256, dotnet_sha256, issued_at, expires_at, consumed_at, consumed_build_id)
             VALUES ('bc-1', 'op@local', 'ws_10f', 'p_10f', ?, 'App', 'net10.0', 'rev', 'cs', 'dn', 1000, 9999999999, 1500, 'b-1')",
        )
        .bind(grant_id)
        .execute(store.pool_handle())
        .await
        .unwrap();

        // Consumed build consent cannot be deleted or reconsumed
        assert!(
            sqlx::query("DELETE FROM build_consents WHERE consent_id = 'bc-1'")
                .execute(store.pool_handle())
                .await
                .is_err()
        );
        assert!(
            sqlx::query("UPDATE build_consents SET consumed_build_id = 'b-2' WHERE consent_id = 'bc-1'")
                .execute(store.pool_handle())
                .await
                .is_err()
        );

        // Unresolved build recovery cannot be deleted
        sqlx::query(
            "INSERT INTO build_runs(build_id, actor, workspace_id, project_id, grant_id, consent_id, assembly_name, target_framework, source_revision, csproj_sha256, lifecycle, recovery_required, created_at, updated_at)
             VALUES ('b-1', 'op@local', 'ws_10f', 'p_10f', ?, 'bc-1', 'App', 'net10.0', 'rev', 'cs', 'unknown', 1, 1500, 1600)",
        )
        .bind(grant_id)
        .execute(store.pool_handle())
        .await
        .unwrap();
        assert!(
            sqlx::query("DELETE FROM build_runs WHERE build_id = 'b-1'")
                .execute(store.pool_handle())
                .await
                .is_err()
        );

        store.close().await;
    });
    let _ = std::fs::remove_file(&db_path);
}

#[test]
fn upgrade_0009_to_0010_inside_transaction_with_fk_on_preserves_data_and_rollback() {
    let db_path = temp_db_path("upgrade");
    let exe_sha = "a".repeat(64);
    let art_sha = "b".repeat(64);
    let dep_sha = "c".repeat(64);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let opts = SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .unwrap();

        // Apply 0001..0009 manually
        let mig_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("migrations");
        let mut migs: Vec<PathBuf> = std::fs::read_dir(&mig_dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|s| s.ends_with(".sql") && s < "0010")
            })
            .collect();
        migs.sort();
        assert_eq!(migs.len(), 9);
        for p in migs {
            let sql = std::fs::read_to_string(&p).unwrap();
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                .execute(&pool)
                .await
                .unwrap();
        }

        sqlx::query("INSERT INTO workspaces(id, canonical_path) VALUES ('ws_u10', 'D:\\u10')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc) VALUES ('p_u10', 'ws_u10', 'PU10', 'macrovix.json', '2026-12-03T00:00:00Z')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO authorization_grants(id, actor, workspace_id, scope, expires_at) VALUES (10, 'op@local', 'ws_u10', 'execute_runtime', 9999999999)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO runtime_consents(consent_id, actor, workspace_id, project_id, grant_id, runtime, executable_sha256, artifact_sha256, dependency_manifest_sha256, artifact_path, canonical_arguments, context_id, issued_at, expires_at, consumed_at, consumed_execution_id)
             VALUES ('rc-1', 'op@local', 'ws_u10', 'p_u10', 10, 'python', ?, ?, ?, 'src/main.py', '[]', 'ctx', 1000, 9999999999, 1200, 'exec-1')",
        )
        .bind(&exe_sha)
        .bind(&art_sha)
        .bind(&dep_sha)
        .execute(&pool)
        .await
        .unwrap();

        // Rollback test inside transaction with foreign_keys = ON
        let mut rb_tx = pool.begin().await.unwrap();
        sqlx::raw_sql(include_str!("../../../migrations/0010_stage_f_authorization.sql"))
            .execute(&mut *rb_tx)
            .await
            .unwrap();
        rb_tx.rollback().await.unwrap();
        assert!(
            sqlx::query("INSERT INTO authorization_grants(actor, workspace_id, scope, expires_at) VALUES ('op@local', 'ws_u10', 'build_workspace', 9999999999)")
                .execute(&pool)
                .await
                .is_err()
        );

        // Commit 0010 inside transaction with foreign_keys = ON
        let mut tx = pool.begin().await.unwrap();
        sqlx::raw_sql(include_str!("../../../migrations/0010_stage_f_authorization.sql"))
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let (rc_cnt,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM runtime_consents WHERE consent_id = 'rc-1'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(rc_cnt, 1);

        let fk_violations: Vec<(String, i64, String, i64)> =
            sqlx::query_as("PRAGMA foreign_key_check")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert!(fk_violations.is_empty());

        pool.close().await;
    });
    let _ = std::fs::remove_file(&db_path);
}

#[test]
fn external_debug_sessions_reconcile_on_startup_and_require_verified_recovery() {
    let db_path = temp_db_path("debug_recovery");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let store = Store::open(&db_path).await.unwrap();
        store
            .register_workspace("ws_dbg", &PathBuf::from("D:\\tmp\\ws_dbg"))
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
             VALUES ('p_dbg', 'ws_dbg', 'PDbg', 'macrovix.json', '2026-12-27T00:00:00Z')",
        )
        .execute(store.pool_handle())
        .await
        .unwrap();
        let grant_id = store
            .issue_grant(
                "op@local",
                "ws_dbg",
                Scope::DebugExternal,
                SystemTime::now() + Duration::from_secs(600),
            )
            .await
            .unwrap();

        sqlx::query(
            "INSERT INTO external_debug_sessions(session_id, actor, workspace_id, project_id, grant_id, adapter, adapter_sha256, artifact_path, artifact_sha256, source_revision, generation, lifecycle, recovery_required, created_at, updated_at)
             VALUES ('dbg-1', 'op@local', 'ws_dbg', 'p_dbg', ?, 'netcoredbg', ?, 'bin/App.dll', 'art', 'rev', 2, 'paused', 0, 1000, 1100)",
        )
        .bind(grant_id)
        .bind("a".repeat(64))
        .execute(store.pool_handle())
        .await
        .unwrap();

        assert_eq!(
            store
                .reconcile_interrupted_runs_on_startup(2000)
                .await
                .unwrap(),
            1
        );
        let unresolved = store
            .unresolved_debug_recovery_sessions("ws_dbg")
            .await
            .unwrap();
        assert_eq!(unresolved.len(), 1);
        assert_eq!(unresolved[0].lifecycle, "unknown");
        assert!(unresolved[0].recovery_required);

        // Quiescence evidence construction fails closed when active_processes != 0
        assert!(
            VerifiedDebugRecoveryEvidence::from_job_object_quiescence(
                "dres-1".into(),
                "dbg-1".into(),
                "ws_dbg".into(),
                "p_dbg".into(),
                1,
                true,
                2100,
            )
            .is_err()
        );

        let evidence = VerifiedDebugRecoveryEvidence::from_job_object_quiescence(
            "dres-2".into(),
            "dbg-1".into(),
            "ws_dbg".into(),
            "p_dbg".into(),
            0,
            true,
            2100,
        )
        .unwrap();
        // Wrong actor refused
        assert!(
            store
                .resolve_external_debug_recovery(&evidence, "other@local", 2200)
                .await
                .is_err()
        );
        store
            .resolve_external_debug_recovery(&evidence, "op@local", 2200)
            .await
            .unwrap();

        assert!(
            store
                .unresolved_debug_recovery_sessions("ws_dbg")
                .await
                .unwrap()
                .is_empty()
        );
        let rec = store
            .get_external_debug_session("dbg-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rec.lifecycle, "unknown");
        assert!(!rec.recovery_required);

        store.close().await;
    });
    let _ = std::fs::remove_file(&db_path);
}
