use macrovix_database::Store;
use macrovix_database::execution::{RecoveryWitnessToken, VerifiedProcessTermination};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const PROPOSED_0008_SQL: &str = r#"
-- Proposed 0008_external_runtime_consent.sql (TEST-ONLY QUALIFICATION; NOT IN migrations/)
-- Preserves all existing authorization_grants and execution_runs rows while adding
-- durable artifact-bound consent and execute_runtime / dotnet / nodejs support.

CREATE TABLE authorization_grants_0008 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK (scope IN ('connect_read_only', 'workbench_write', 'execute_mock', 'execute_runtime')),
    expires_at INTEGER NOT NULL CHECK (expires_at > 0),
    revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at > 0)
) STRICT;

INSERT INTO authorization_grants_0008(id, actor, workspace_id, scope, expires_at, revoked_at)
    SELECT id, actor, workspace_id, scope, expires_at, revoked_at FROM authorization_grants;

DROP TABLE authorization_grants;
ALTER TABLE authorization_grants_0008 RENAME TO authorization_grants;

CREATE INDEX authorization_grants_lookup
    ON authorization_grants(actor, workspace_id, scope);

CREATE TABLE runtime_consents (
    consent_id TEXT PRIMARY KEY NOT NULL CHECK (length(consent_id) BETWEEN 1 AND 128),
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
    project_id TEXT NOT NULL CHECK (length(project_id) BETWEEN 1 AND 64),
    grant_id INTEGER NOT NULL REFERENCES authorization_grants(id) ON DELETE RESTRICT,
    runtime TEXT NOT NULL CHECK (runtime IN ('dotnet', 'nodejs')),
    executable_sha256 TEXT NOT NULL CHECK (length(executable_sha256) = 64),
    artifact_path TEXT NOT NULL CHECK (length(artifact_path) > 0),
    approved_artifact_sha256 TEXT NOT NULL CHECK (length(approved_artifact_sha256) = 64),
    arguments_summary TEXT NOT NULL,
    context_id TEXT NOT NULL CHECK (length(context_id) > 0),
    issued_at INTEGER NOT NULL CHECK (issued_at > 0),
    expires_at INTEGER NOT NULL CHECK (expires_at > issued_at),
    revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at > 0),
    consumed_at INTEGER CHECK (consumed_at IS NULL OR consumed_at > 0),
    consumed_execution_id TEXT CHECK (consumed_execution_id IS NULL OR length(consumed_execution_id) BETWEEN 1 AND 128),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id) ON DELETE RESTRICT
) STRICT;

CREATE INDEX runtime_consents_lookup_idx
    ON runtime_consents(workspace_id, project_id, actor, runtime);

CREATE TRIGGER runtime_consents_single_use_immutable
BEFORE UPDATE ON runtime_consents
WHEN OLD.consumed_at IS NOT NULL OR OLD.revoked_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'runtime consent is single-use and immutable after consumption or revocation');
END;
"#;

fn temp_db_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("macrovix_prop0008_{name}_{nanos}.sqlite"))
}

#[tokio::test]
async fn proposed_0008_preserves_grants_enforces_concurrent_single_use_restart_replay_and_unknown_recovery()
 {
    let db_path = temp_db_path("durable_consent");
    let store = Store::open(&db_path).await.expect("open store");
    let pool = store.pool_handle();

    store
        .register_workspace("ws_ext", &PathBuf::from(r"D:\tmp\ws_ext"))
        .await
        .expect("register ws");
    sqlx::query(
        "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
         VALUES ('proj_ext', 'ws_ext', 'Proj Ext', 'D:\\tmp\\ws_ext\\macrovix.json', '2026-12-03T00:00:00Z')",
    )
    .execute(pool)
    .await
    .expect("insert project");

    // Pre-existing 0007 grant preserved across proposed 0008 upgrade
    sqlx::query(
        "INSERT INTO authorization_grants(id, actor, workspace_id, scope, expires_at)
         VALUES (10, 'operator@local', 'ws_ext', 'execute_mock', 9999999999)",
    )
    .execute(pool)
    .await
    .expect("insert existing grant");

    for stmt in PROPOSED_0008_SQL.split(";\n\n") {
        let trimmed = stmt.trim();
        if !trimmed.is_empty() {
            sqlx::query(trimmed)
                .execute(pool)
                .await
                .expect("apply proposed 0008");
        }
    }

    let preserved_scope: String =
        sqlx::query_scalar("SELECT scope FROM authorization_grants WHERE id = 10")
            .fetch_one(pool)
            .await
            .expect("preserved grant");
    assert_eq!(preserved_scope, "execute_mock");

    // Insert execute_runtime grant + runtime_consent
    sqlx::query(
        "INSERT INTO authorization_grants(id, actor, workspace_id, scope, expires_at)
         VALUES (11, 'operator@local', 'ws_ext', 'execute_runtime', 9999999999)",
    )
    .execute(pool)
    .await
    .expect("insert runtime grant");

    let exe_sha = "a".repeat(64);
    let art_sha = "b".repeat(64);
    sqlx::query(
        "INSERT INTO runtime_consents(
            consent_id, actor, workspace_id, project_id, grant_id, runtime,
            executable_sha256, artifact_path, approved_artifact_sha256,
            arguments_summary, context_id, issued_at, expires_at
         ) VALUES (
            'consent-atomic-1', 'operator@local', 'ws_ext', 'proj_ext', 11, 'nodejs',
            ?, 'D:\\tmp\\ws_ext\\worker.mjs', ?, '--mode=identify', 'ctx-1', 1000, 9999999999
         )",
    )
    .bind(&exe_sha)
    .bind(&art_sha)
    .execute(pool)
    .await
    .expect("insert consent");

    // Concurrent single-use consumption: two callers race; exactly 1 wins!
    let consume = |exec_id: &'static str| {
        let art_sha_owned = art_sha.clone();
        async move {
            let res = sqlx::query(
                "UPDATE runtime_consents
                 SET consumed_at = 2000, consumed_execution_id = ?
                 WHERE consent_id = 'consent-atomic-1'
                   AND actor = 'operator@local'
                   AND workspace_id = 'ws_ext'
                   AND project_id = 'proj_ext'
                   AND runtime = 'nodejs'
                   AND approved_artifact_sha256 = ?
                   AND arguments_summary = '--mode=identify'
                   AND context_id = 'ctx-1'
                   AND revoked_at IS NULL
                   AND consumed_at IS NULL
                   AND expires_at > 2000",
            )
            .bind(exec_id)
            .bind(&art_sha_owned)
            .execute(pool)
            .await
            .expect("update");
            res.rows_affected()
        }
    };

    let (a, b) = tokio::join!(consume("exec-race-1"), consume("exec-race-2"));
    assert_eq!(a + b, 1, "exactly one concurrent consumer may succeed");

    // Durable intent before dispatch -> UNKNOWN outcome when interrupted
    sqlx::query(
        "INSERT INTO execution_runs(
            execution_id, workspace_id, project_id, actor, runtime, session_id,
            generation, grant_id, grant_scope, context_id, lifecycle, rpc_outcome,
            recovery_required, dispatch_intent, created_at, updated_at
         ) VALUES (
            'exec-unknown-1', 'ws_ext', 'proj_ext', 'operator@local', 'mock', 'sess-1',
            1, 10, 'execute_mock', 'ctx-1', 'unknown', 'UNKNOWN', 1, 1, 2000, 2001
         )",
    )
    .execute(pool)
    .await
    .expect("insert unknown run");

    drop(store);

    // Restart-time replay prevention: reopen Store on same DB
    let reopened = Store::open(&db_path).await.expect("reopen store");
    let pool2 = reopened.pool_handle();

    let replay_rows = sqlx::query(
        "UPDATE runtime_consents
         SET consumed_at = 3000, consumed_execution_id = 'exec-replay-after-restart'
         WHERE consent_id = 'consent-atomic-1'
           AND revoked_at IS NULL
           AND consumed_at IS NULL",
    )
    .execute(pool2)
    .await
    .expect("replay check")
    .rows_affected();
    assert_eq!(replay_rows, 0, "restart replay must be refused");

    // Unresolved recovery blocks until VerifiedProcessTermination -> RecoveryWitnessToken
    assert_eq!(
        reopened
            .unresolved_recovery_runs("ws_ext")
            .await
            .expect("unresolved")
            .len(),
        1
    );

    let term = VerifiedProcessTermination::from_signalled_exits(4242, 1337, 1, 4243, 1338, 1)
        .expect("verified termination");
    let witness = RecoveryWitnessToken::from_backend_witness(
        "exec-unknown-1",
        "job_object_termination",
        &term,
    )
    .expect("witness");
    reopened
        .record_verified_recovery_resolution("ws_ext", "operator@local", &witness, 3005)
        .await
        .expect("resolve recovery");
    assert!(
        reopened
            .unresolved_recovery_runs("ws_ext")
            .await
            .expect("resolved")
            .is_empty()
    );

    // Preservation of UNKNOWN on execution_runs even after resolution
    let (lifecycle, rpc_outcome, rec_req): (String, String, i64) = sqlx::query_as(
        "SELECT lifecycle, rpc_outcome, recovery_required FROM execution_runs WHERE execution_id = 'exec-unknown-1'",
    )
    .fetch_one(pool2)
    .await
    .expect("fetch unknown run");
    assert_eq!(lifecycle, "unknown");
    assert_eq!(rpc_outcome, "UNKNOWN");
    assert_eq!(rec_req, 1);

    drop(reopened);
    let _ = std::fs::remove_file(&db_path);
}
