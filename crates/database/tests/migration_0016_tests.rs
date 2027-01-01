use macrovix_database::{
    Store,
    execution::{NewExecutionRun, RecoveryWitnessToken},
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
    let dir = std::env::temp_dir().join(format!("macrovix_db_0016_{label}_{nanos}"));
    std::fs::create_dir_all(&dir).expect("create temp db dir");
    dir.join("test.sqlite")
}

async fn seed_execution_run(store: &Store, execution_id: &str, recovery_required: bool) -> i64 {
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
            Scope::ExecuteMock,
            std::time::SystemTime::now() + Duration::from_secs(600),
        )
        .await
        .expect("seed grant");
    store
        .create_execution_run(&NewExecutionRun {
            execution_id,
            workspace_id: "ws_1",
            project_id: "prj_1",
            actor: "op@local",
            runtime: "mock",
            session_id: "sess_exec",
            generation: 1,
            grant_id,
            grant_scope: "execute_mock",
            context_id: "ctx_exec",
            created_at: 1000,
        })
        .await
        .expect("seed execution run");
    store
        .record_dispatch_intent(execution_id, 1, 1005)
        .await
        .expect("persist dispatch intent");
    // Simulate either the interrupted-run state produced by the in-session
    // UNKNOWN path / startup reconciliation (recovery_required) or a terminal
    // failed run that needs no recovery.
    let interruption_sql = if recovery_required {
        "UPDATE execution_runs
         SET lifecycle = 'unknown', rpc_outcome = 'UNKNOWN', recovery_required = 1,
             terminal_outcome = 'INTERRUPTED_UNKNOWN', updated_at = 1010
         WHERE execution_id = ?"
    } else {
        "UPDATE execution_runs
         SET lifecycle = 'failed', rpc_outcome = 'FAILED', recovery_required = 0,
             updated_at = 1010
         WHERE execution_id = ?"
    };
    sqlx::query(interruption_sql)
        .bind(execution_id)
        .execute(store.pool_handle())
        .await
        .expect("mark interrupted");
    grant_id
}

#[tokio::test]
async fn migration_0016_unproven_witness_blocks_resolution_until_quiescence_finalized() {
    let store = Store::open(&temp_db_path("gating"))
        .await
        .expect("connect and migrate through 0016");
    seed_execution_run(&store, "exec_0016_1", true).await;

    let witness_id = store
        .record_execution_process_witness("exec_0016_1", 4242, 99999, 1006)
        .await
        .expect("insert witness");

    let token = RecoveryWitnessToken::from_root_exit_witness(
        "exec_0016_1",
        "job_object_quiescence_witness",
        4242,
        99999,
        Some(1),
    )
    .expect("construct quiescence token");

    let err = store
        .resolve_execution_recovery("ws_1", "op@local", &token, 1007)
        .await
        .expect_err("must reject recovery before quiescence is finalized");
    assert!(
        err.to_string().contains("verified Job Object quiescence"),
        "unexpected error: {err}"
    );

    store
        .finalize_execution_process_witness(witness_id, 1008, Some(1), true, Some(0))
        .await
        .expect("finalize witness with proven quiescence");

    store
        .resolve_execution_recovery("ws_1", "op@local", &token, 1009)
        .await
        .expect("resolution after finalized quiescence witness");

    let duplicate = RecoveryWitnessToken::from_root_exit_witness(
        "exec_0016_1",
        "job_object_quiescence_witness",
        4242,
        99999,
        Some(1),
    )
    .expect("construct duplicate token");
    let dup_err = store
        .resolve_execution_recovery("ws_1", "op@local", &duplicate, 1010)
        .await
        .expect_err("resolution must be single-shot per execution");
    assert!(
        dup_err.to_string().contains("already resolved"),
        "unexpected error: {dup_err}"
    );

    let (rr,): (i64,) = sqlx::query_as(
        "SELECT recovery_required FROM execution_runs WHERE execution_id = 'exec_0016_1'",
    )
    .fetch_one(store.pool_handle())
    .await
    .unwrap();
    assert_eq!(
        rr, 1,
        "terminal run rows are immutable; the resolution row is the recovery record"
    );
    let unresolved = store
        .unresolved_recovery_runs("ws_1")
        .await
        .expect("read unresolved runs");
    assert!(
        unresolved.is_empty(),
        "resolution must clear the unresolved recovery gate"
    );

    let resolution = store
        .get_execution_recovery_resolution("exec_0016_1")
        .await
        .expect("read resolution")
        .expect("resolution row persisted");
    assert_eq!(resolution.evidence_kind, "job_object_quiescence_witness");
    assert_eq!(resolution.actor, "op@local");
}

#[tokio::test]
async fn migration_0016_os_exit_evidence_rules_and_digest_binding() {
    let store = Store::open(&temp_db_path("kinds"))
        .await
        .expect("connect and migrate through 0016");
    seed_execution_run(&store, "exec_0016_2", true).await;
    seed_execution_run(&store, "exec_0016_3", true).await;
    seed_execution_run(&store, "exec_0016_4", true).await;

    // exec_0016_2: fully proven witness -> os-exit kind must be refused.
    let proven_id = store
        .record_execution_process_witness("exec_0016_2", 4242, 99999, 1001)
        .await
        .expect("insert proven witness");
    store
        .finalize_execution_process_witness(proven_id, 1002, Some(0), true, Some(0))
        .await
        .expect("finalize proven witness");
    let wrong_kind = RecoveryWitnessToken::from_root_exit_witness(
        "exec_0016_2",
        "os_kernel_process_exit_verified",
        4242,
        99999,
        None,
    )
    .expect("construct wrong-kind token");
    let err = store
        .resolve_execution_recovery("ws_1", "op@local", &wrong_kind, 1003)
        .await
        .expect_err("os-exit evidence must be refused when every witness is proven");
    assert!(
        err.to_string().contains("quiescence evidence kind"),
        "unexpected error: {err}"
    );

    // exec_0016_3: unfinalized witness (crash window) -> os-exit kind resolves,
    // but only when the token digest is bound to the persisted identity.
    store
        .record_execution_process_witness("exec_0016_3", 4343, 88888, 1004)
        .await
        .expect("insert unfinalized witness");
    let forged = RecoveryWitnessToken::from_root_exit_witness(
        "exec_0016_3",
        "os_kernel_process_exit_verified",
        7777,
        88888,
        None,
    )
    .expect("construct forged-identity token");
    let forge_err = store
        .resolve_execution_recovery("ws_1", "op@local", &forged, 1005)
        .await
        .expect_err("digest must be bound to the durable witness identity");
    assert!(
        forge_err.to_string().contains("digest does not match"),
        "unexpected error: {forge_err}"
    );

    let os_exit = RecoveryWitnessToken::from_root_exit_witness(
        "exec_0016_3",
        "os_kernel_process_exit_verified",
        4343,
        88888,
        None,
    )
    .expect("construct os-exit token");
    store
        .resolve_execution_recovery("ws_1", "op@local", &os_exit, 1006)
        .await
        .expect("crash-window witness resolves via os-exit evidence");

    // exec_0016_4: no witness at all -> fail closed (crash before witness
    // persistence is not resolvable without process evidence).
    let witnessless = RecoveryWitnessToken::from_root_exit_witness(
        "exec_0016_4",
        "os_kernel_process_exit_verified",
        4242,
        99999,
        None,
    )
    .expect("construct witness-less token");
    let empty_err = store
        .resolve_execution_recovery("ws_1", "op@local", &witnessless, 1007)
        .await
        .expect_err("resolution without any witness must be refused");
    assert!(
        empty_err
            .to_string()
            .contains("without a durable execution process witness"),
        "unexpected error: {empty_err}"
    );

    // Unsupported evidence kind is refused outright by the resolver.
    let unsupported = RecoveryWitnessToken::from_root_exit_witness(
        "exec_0016_4",
        "unverified-claim",
        4242,
        99999,
        Some(0),
    )
    .expect("token minting validates identity, not the kind vocabulary");
    let kind_err = store
        .resolve_execution_recovery("ws_1", "op@local", &unsupported, 1008)
        .await
        .expect_err("unsupported evidence kind must be refused");
    assert!(
        kind_err
            .to_string()
            .contains("unsupported execution recovery evidence kind"),
        "unexpected error: {kind_err}"
    );

    // STILL_ACTIVE exit codes never mint a resolution token.
    let still_active = RecoveryWitnessToken::from_root_exit_witness(
        "exec_0016_4",
        "job_object_quiescence_witness",
        4242,
        99999,
        Some(259),
    );
    assert!(
        still_active.is_err(),
        "STILL_ACTIVE must refuse token minting"
    );

    let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM execution_recovery_resolutions")
        .fetch_one(store.pool_handle())
        .await
        .unwrap();
    assert_eq!(count, 1, "only the bound os-exit resolution was recorded");
}

#[tokio::test]
async fn migration_0016_witness_rows_are_fk_restricted_and_resolver_fails_closed() {
    let store = Store::open(&temp_db_path("discipline"))
        .await
        .expect("connect and migrate through 0016");
    seed_execution_run(&store, "exec_0016_5", true).await;

    store
        .record_execution_process_witness("exec_0016_5", 4242, 99999, 1001)
        .await
        .expect("insert witness");

    // Witness identity binding: zero root_pid / creation time must be refused.
    let zero_pid_err = store
        .record_execution_process_witness("exec_0016_5", 0, 99999, 1002)
        .await
        .expect_err("zero root_pid witness must be refused");
    assert!(
        zero_pid_err.to_string().contains("non-zero"),
        "unexpected error: {zero_pid_err}"
    );
    let zero_ctime_err = store
        .record_execution_process_witness("exec_0016_5", 4242, 0, 1003)
        .await
        .expect_err("zero creation time witness must be refused");
    assert!(
        zero_ctime_err.to_string().contains("non-zero"),
        "unexpected error: {zero_ctime_err}"
    );

    // Witness rows bind to their run: deleting the run must be restricted.
    // The unresolved-recovery delete guard fires first for recovery runs, so the
    // FK restriction is exercised on a run that does not require recovery.
    seed_execution_run(&store, "exec_0016_6", false).await;
    store
        .record_execution_process_witness("exec_0016_6", 4343, 88888, 1004)
        .await
        .expect("insert witness on non-recovery run");
    let del_err = sqlx::query("DELETE FROM execution_runs WHERE execution_id = 'exec_0016_6'")
        .execute(store.pool_handle())
        .await
        .expect_err("deleting a run with process witnesses must be restricted");
    assert!(
        del_err.to_string().contains("FOREIGN KEY"),
        "unexpected error: {del_err}"
    );

    // Resolver refuses runs that do not require recovery.
    let not_required_token = RecoveryWitnessToken::from_root_exit_witness(
        "exec_0016_6",
        "job_object_quiescence_witness",
        4242,
        99999,
        Some(0),
    )
    .expect("construct token");
    let not_required_err = store
        .resolve_execution_recovery("ws_1", "op@local", &not_required_token, 1004)
        .await
        .expect_err("run without recovery_required must be refused");
    assert!(
        not_required_err
            .to_string()
            .contains("does not require recovery"),
        "unexpected error: {not_required_err}"
    );

    // Resolver refuses workspace mismatch and invalid actors.
    let token = RecoveryWitnessToken::from_root_exit_witness(
        "exec_0016_5",
        "job_object_quiescence_witness",
        4242,
        99999,
        Some(0),
    )
    .expect("construct token");
    let workspace_err = store
        .resolve_execution_recovery("ws_other", "op@local", &token, 1005)
        .await
        .expect_err("workspace mismatch must be refused");
    assert!(
        workspace_err.to_string().contains("workspace mismatch"),
        "unexpected error: {workspace_err}"
    );
    let actor_err = store
        .resolve_execution_recovery("ws_1", "", &token, 1006)
        .await
        .expect_err("empty actor must be refused");
    assert!(
        actor_err.to_string().contains("resolving actor"),
        "unexpected error: {actor_err}"
    );

    let fk_violations: Vec<(String, i64, String, i64)> = sqlx::query_as("PRAGMA foreign_key_check")
        .fetch_all(store.pool_handle())
        .await
        .unwrap();
    assert!(fk_violations.is_empty());
}
