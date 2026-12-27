use macrovix_database::{
    Store,
    execution::{VerifiedDebugRecoveryEvidence, now_unix_ms},
    sqlx,
};
use macrovix_security::Scope;
use std::path::PathBuf;
use std::time::Duration;

fn temp_db_path(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("macrovix_db_0015_{label}_{nanos}"));
    std::fs::create_dir_all(&dir).expect("create temp db dir");
    dir.join("test.sqlite")
}

async fn seed_debug_session(store: &Store, session_id: &str, recovery_required: bool) -> i64 {
    store
        .ensure_workspace("ws_1", &PathBuf::from("D:\\tmp\\ws_1"))
        .await
        .expect("ensure workspace");
    sqlx::query(
        "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
         VALUES ('prj_1', 'ws_1', 'Proj 1', 'macrovix.json', '2026-12-27T00:00:00Z')
         ON CONFLICT(id, workspace_id) DO NOTHING",
    )
    .execute(store.pool_handle())
    .await
    .expect("seed project");
    let grant_id = store
        .issue_grant(
            "op@local",
            "ws_1",
            Scope::DebugExternal,
            std::time::SystemTime::now() + Duration::from_secs(600),
        )
        .await
        .expect("seed grant");
    sqlx::query(
        "INSERT INTO external_debug_sessions(session_id, actor, workspace_id, project_id, grant_id, adapter, adapter_sha256, artifact_path, artifact_sha256, source_revision, generation, lifecycle, recovery_required, created_at, updated_at)
         VALUES (?, 'op@local', 'ws_1', 'prj_1', ?, 'netcoredbg', 'a', 'bin/App.dll', 'b', 'rev', 1, 'unknown', ?, 1000, 1000)",
    )
    .bind(session_id)
    .bind(grant_id)
    .bind(i64::from(recovery_required))
    .execute(store.pool_handle())
    .await
    .expect("seed external_debug_sessions");
    grant_id
}

#[tokio::test]
async fn migration_0015_witness_without_quiescence_blocks_resolution_until_proven() {
    let store = Store::open(&temp_db_path("gating"))
        .await
        .expect("connect and migrate through 0015");
    seed_debug_session(&store, "dbg_0015_1", true).await;

    let seeded = store
        .get_external_debug_session("dbg_0015_1")
        .await
        .expect("read seeded session")
        .expect("session must exist");
    assert!(seeded.recovery_required, "seeded session requires recovery");

    store
        .record_debug_process_witness("dbg_0015_1", 4242, 99999, "cnt_dbg_1", 5555, 88888, 1001)
        .await
        .expect("insert witness");

    let evidence = VerifiedDebugRecoveryEvidence::from_job_object_quiescence(
        "dres_1".to_string(),
        "dbg_0015_1".to_string(),
        "ws_1".to_string(),
        "prj_1".to_string(),
        0,
        true,
        1003,
    )
    .expect("construct quiescence evidence");

    let err = store
        .resolve_external_debug_recovery(&evidence, "op@local", 1004)
        .await
        .expect_err("must reject recovery before quiescence is proven");
    assert!(
        err.to_string().contains("verified Job Object quiescence"),
        "unexpected error: {err}"
    );

    store
        .record_live_debug_job_object_quiescence(
            "dbg_0015_1",
            "cnt_dbg_1",
            7777,
            12345,
            5555,
            88888,
            4242,
            99999,
            1005,
        )
        .await
        .expect("record live quiescence");

    store
        .resolve_external_debug_recovery(&evidence, "op@local", 1006)
        .await
        .expect("resolution after verified quiescence");

    let duplicate = VerifiedDebugRecoveryEvidence::from_job_object_quiescence(
        "dres_2".to_string(),
        "dbg_0015_1".to_string(),
        "ws_1".to_string(),
        "prj_1".to_string(),
        0,
        true,
        1007,
    )
    .expect("construct duplicate evidence");
    let dup_err = store
        .resolve_external_debug_recovery(&duplicate, "op@local", 1008)
        .await
        .expect_err("resolution must be single-shot per session");
    assert!(
        dup_err.to_string().contains("already resolved"),
        "unexpected error: {dup_err}"
    );

    let (rr,): (i64,) = sqlx::query_as(
        "SELECT recovery_required FROM external_debug_sessions WHERE session_id = 'dbg_0015_1'",
    )
    .fetch_one(store.pool_handle())
    .await
    .unwrap();
    assert_eq!(rr, 0, "recovery_required must be cleared after resolution");
}

#[tokio::test]
async fn migration_0015_witness_quiescence_tables_are_append_only_and_fk_restricted() {
    let store = Store::open(&temp_db_path("immutable"))
        .await
        .expect("connect and migrate through 0015");
    seed_debug_session(&store, "dbg_0015_2", true).await;

    store
        .record_debug_process_witness("dbg_0015_2", 4242, 99999, "cnt_dbg_2", 5555, 88888, 1001)
        .await
        .expect("insert witness");
    store
        .record_live_debug_job_object_quiescence(
            "dbg_0015_2",
            "cnt_dbg_2",
            7777,
            12345,
            5555,
            88888,
            4242,
            99999,
            1002,
        )
        .await
        .expect("record live quiescence");

    for statement in [
        "UPDATE debug_watchdog_quiescence SET observed_at = 999",
        "DELETE FROM debug_watchdog_quiescence",
    ] {
        let err = sqlx::query(statement)
            .execute(store.pool_handle())
            .await
            .expect_err("append-only quiescence evidence must abort mutation");
        assert!(
            err.to_string().contains("append-only")
                || err.to_string().contains("cannot be deleted"),
            "unexpected error for `{statement}`: {err}"
        );
    }

    // Witness rows bind to their session: deleting the session must be restricted.
    let del_err =
        sqlx::query("DELETE FROM external_debug_sessions WHERE session_id = 'dbg_0015_2'")
            .execute(store.pool_handle())
            .await
            .expect_err("deleting a session with process witnesses must be restricted");
    assert!(
        del_err.to_string().contains("FOREIGN KEY"),
        "unexpected error: {del_err}"
    );

    // Witness identity binding: zero root_pid / watchdog binding must be refused.
    let zero_pid_err = store
        .record_debug_process_witness("dbg_0015_2", 0, 99999, "cnt_zero", 5555, 88888, 1003)
        .await
        .expect_err("zero root_pid witness must be refused");
    assert!(
        zero_pid_err.to_string().contains("non-zero"),
        "unexpected error: {zero_pid_err}"
    );
    let no_binding_err = store
        .record_debug_process_witness("dbg_0015_2", 4242, 99999, "", 0, 0, 1004)
        .await
        .expect_err("witness without watchdog binding must be refused");
    assert!(
        no_binding_err.to_string().contains("watchdog binding"),
        "unexpected error: {no_binding_err}"
    );

    let fk_violations: Vec<(String, i64, String, i64)> = sqlx::query_as("PRAGMA foreign_key_check")
        .fetch_all(store.pool_handle())
        .await
        .unwrap();
    assert!(fk_violations.is_empty());
}

#[tokio::test]
async fn migration_0015_os_exit_evidence_requires_witness_absence_and_watchdog_evidence_resolves() {
    let store = Store::open(&temp_db_path("kinds"))
        .await
        .expect("connect and migrate through 0015");
    seed_debug_session(&store, "dbg_0015_3", true).await;
    seed_debug_session(&store, "dbg_0015_4", true).await;

    store
        .record_debug_process_witness("dbg_0015_3", 4242, 99999, "cnt_dbg_3", 5555, 88888, 1001)
        .await
        .expect("insert witness");

    // os_exit evidence must not bypass durable quiescence when witnesses exist.
    let os_exit = VerifiedDebugRecoveryEvidence::from_confirmed_exit_or_absence(
        "dres_3".to_string(),
        "dbg_0015_3".to_string(),
        "ws_1".to_string(),
        "prj_1".to_string(),
        1002,
        true,
    )
    .expect("construct os-exit evidence");
    let err = store
        .resolve_external_debug_recovery(&os_exit, "op@local", 1003)
        .await
        .expect_err("os-exit evidence must fail closed with witnesses present");
    assert!(
        err.to_string().contains("witnesses exist"),
        "unexpected error: {err}"
    );

    // Durable watchdog quiescence evidence resolves a witnessed cross-restart session.
    store
        .record_live_debug_job_object_quiescence(
            "dbg_0015_3",
            "cnt_dbg_3",
            7777,
            12345,
            5555,
            88888,
            4242,
            99999,
            1004,
        )
        .await
        .expect("record live quiescence");
    let witnesses = store
        .list_debug_process_witnesses("dbg_0015_3")
        .await
        .expect("list witnesses");
    let quiescence = store
        .list_debug_watchdog_quiescence("dbg_0015_3")
        .await
        .expect("list quiescence");
    let last = witnesses.last().expect("witness present");
    let durable = VerifiedDebugRecoveryEvidence::from_watchdog_quiescence(
        "dres_4".to_string(),
        "dbg_0015_3".to_string(),
        "ws_1".to_string(),
        "prj_1".to_string(),
        last.root_pid,
        last.creation_time_100ns,
        &quiescence,
        1005,
    )
    .expect("construct durable evidence");
    store
        .resolve_external_debug_recovery(&durable, "op@local", 1006)
        .await
        .expect("durable watchdog quiescence resolution");
    let resolution = store
        .get_debug_recovery_resolution("dbg_0015_3")
        .await
        .expect("read resolution")
        .expect("resolution row persisted");
    assert_eq!(
        resolution.containment_mechanism, "windows_job_object_watchdog",
        "durable evidence must record the watchdog mechanism"
    );

    // Witness-less session may resolve via OS-exit evidence (spawn crashed before witness).
    let absence = VerifiedDebugRecoveryEvidence::from_confirmed_exit_or_absence(
        "dres_5".to_string(),
        "dbg_0015_4".to_string(),
        "ws_1".to_string(),
        "prj_1".to_string(),
        now_unix_ms(),
        true,
    )
    .expect("construct absence evidence");
    store
        .resolve_external_debug_recovery(&absence, "op@local", 1008)
        .await
        .expect("witness-less session resolves via confirmed exit/absence");

    let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM debug_recovery_resolutions")
        .fetch_one(store.pool_handle())
        .await
        .unwrap();
    assert_eq!(count, 2, "both resolutions must be durably recorded");
}
