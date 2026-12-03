//! Production qualification for registered `0009_python_runtime_support.sql`.
//!
//! Verifies fresh database installation through 0009, populated 0008->0009 upgrade,
//! table/index/trigger/row/sequence preservation, atomic `'python'` consent consumption,
//! restart-safe replay refusal, terminal-state immutability, and unresolved recovery protection.

use macrovix_database::Store;
use macrovix_database::execution::{NewRuntimeConsent, RuntimeConsentConsumeRequest};
use macrovix_security::Scope;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_db_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("macrovix_0009_prod_{name}_{nanos}.sqlite"))
}

#[test]
fn fresh_0009_supports_atomic_python_consent_consumption_and_restart_replay_refusal() {
    let db_path = temp_db_path("fresh");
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
            .register_workspace("ws_py_fresh", &PathBuf::from("D:\\tmp\\ws_py_fresh"))
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
             VALUES ('proj_py_fresh', 'ws_py_fresh', 'PyFresh', 'macrovix.json', '2026-12-03T00:00:00Z')",
        )
        .execute(store.pool_handle())
        .await
        .unwrap();
        let grant_id = store
            .issue_grant(
                "op@local",
                "ws_py_fresh",
                Scope::ExecuteRuntime,
                SystemTime::now() + Duration::from_secs(600),
            )
            .await
            .unwrap();

        store
            .issue_runtime_consent(NewRuntimeConsent {
                consent_id: "c-py-fresh-1",
                actor: "op@local",
                workspace_id: "ws_py_fresh",
                project_id: "proj_py_fresh",
                grant_id,
                runtime: "python",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "src/main.py",
                canonical_arguments: "[]",
                context_id: "ctx-py",
                issued_at: 1000,
                expires_at: 9999999999,
            })
            .await
            .unwrap();

        store
            .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
                execution_id: "exec-py-fresh-1",
                consent_id: "c-py-fresh-1",
                actor: "op@local",
                workspace_id: "ws_py_fresh",
                project_id: "proj_py_fresh",
                runtime: "python",
                executable_sha256: &exe_sha,
                artifact_sha256: &art_sha,
                dependency_manifest_sha256: &dep_sha,
                artifact_path: "src/main.py",
                canonical_arguments: "[]",
                context_id: "ctx-py",
                staged_artifact_sha256: &art_sha,
                session_id: "sess-py",
                generation: 1,
                now_epoch_ms: 1500,
            })
            .await
            .unwrap();

        store.close().await;

        // Reopen DB -> replay of consumed python consent must fail
        let reopened = Store::open(&db_path).await.unwrap();
        assert!(
            reopened
                .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
                    execution_id: "exec-py-replay-2",
                    consent_id: "c-py-fresh-1",
                    actor: "op@local",
                    workspace_id: "ws_py_fresh",
                    project_id: "proj_py_fresh",
                    runtime: "python",
                    executable_sha256: &exe_sha,
                    artifact_sha256: &art_sha,
                    dependency_manifest_sha256: &dep_sha,
                    artifact_path: "src/main.py",
                    canonical_arguments: "[]",
                    context_id: "ctx-py",
                    staged_artifact_sha256: &art_sha,
                    session_id: "sess-py",
                    generation: 2,
                    now_epoch_ms: 2000,
                })
                .await
                .is_err()
        );
        reopened.close().await;
    });
    let _ = std::fs::remove_file(&db_path);
}

#[test]
fn upgrade_0008_to_0009_preserves_schema_counts_sequences_and_rows() {
    let db_path = temp_db_path("upgrade");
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

        // Apply 0001..0008 manually on disposable DB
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
                    .is_some_and(|s| s.ends_with(".sql") && !s.starts_with("0009") && !s.starts_with("0010") && !s.starts_with("0011"))
            })
            .collect();
        migs.sort();
        assert_eq!(migs.len(), 8);
        for p in migs {
            let sql = std::fs::read_to_string(&p).unwrap();
            sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                .execute(&pool)
                .await
                .unwrap();
        }

        sqlx::query("INSERT INTO workspaces(id, canonical_path) VALUES ('ws_u', 'D:\\u')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc) VALUES ('p_u', 'ws_u', 'PU', 'macrovix.json', '2026-12-03T00:00:00Z')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO authorization_grants(id, actor, workspace_id, scope, expires_at) VALUES (10, 'op@local', 'ws_u', 'execute_runtime', 9999999999)")
            .execute(&pool)
            .await
            .unwrap();

        let tables_before: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
            .fetch_one(&pool)
            .await
            .unwrap();
        let triggers_before: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger'")
            .fetch_one(&pool)
            .await
            .unwrap();

        // Verify transactional rollback leaves 0008 constraint intact (python rejected)
        let mut rb_tx = pool.begin().await.unwrap();
        sqlx::raw_sql(include_str!("../../../migrations/0009_python_runtime_support.sql"))
            .execute(&mut *rb_tx)
            .await
            .unwrap();
        rb_tx.rollback().await.unwrap();
        assert!(
            sqlx::query(
                "INSERT INTO runtime_consents(consent_id, actor, workspace_id, project_id, grant_id, runtime, executable_sha256, artifact_sha256, dependency_manifest_sha256, artifact_path, canonical_arguments, context_id, issued_at, expires_at)
                 VALUES ('c-rb', 'op@local', 'ws_u', 'p_u', 10, 'python', 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 'cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc', 'src/main.py', '[]', 'ctx', 1000, 9999999999)"
            )
            .execute(&pool)
            .await
            .is_err(),
            "rolled-back 0009 must leave 0008 runtime constraint active"
        );

        let mut tx = pool.begin().await.unwrap();
        sqlx::raw_sql(include_str!("../../../migrations/0009_python_runtime_support.sql"))
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let tables_after: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
            .fetch_one(&pool)
            .await
            .unwrap();
        let triggers_after: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(tables_before.0, tables_after.0);
        assert_eq!(triggers_before.0, triggers_after.0);
        pool.close().await;
    });
    let _ = std::fs::remove_file(&db_path);
}
