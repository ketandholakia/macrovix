use macrovix_database::{Store, execution::VerifiedBuildRecoveryEvidence, sqlx};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_db_path(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("macrovix_db_0013_{label}_{nanos}"));
    std::fs::create_dir_all(&dir).expect("create temp db dir");
    dir.join("test.sqlite")
}

async fn seed_build_run(store: &Store, build_id: &str, stg_name: &str) {
    store
        .ensure_workspace("ws_1", &PathBuf::from("D:\\tmp\\ws_1"))
        .await
        .expect("ensure workspace");
    sqlx::query(
        "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
         VALUES ('prj_1', 'ws_1', 'Proj 1', 'macrovix.json', '2026-12-15T00:00:00Z')
         ON CONFLICT(id, workspace_id) DO NOTHING",
    )
    .execute(store.pool_handle())
    .await
    .expect("seed project");
    sqlx::query(
        "INSERT INTO authorization_grants(id, actor, workspace_id, scope, expires_at)
         VALUES (13, 'op', 'ws_1', 'build_workspace', 9999999999)
         ON CONFLICT(id) DO NOTHING",
    )
    .execute(store.pool_handle())
    .await
    .expect("seed grant");
    let cid = format!("cs_{build_id}");
    sqlx::query(
        "INSERT INTO build_consents(consent_id, actor, workspace_id, project_id, grant_id, assembly_name, target_framework, source_revision, csproj_sha256, dotnet_sha256, issued_at, expires_at, consumed_at, consumed_build_id)
         VALUES (?, 'op', 'ws_1', 'prj_1', 13, 'MacroVix.Test', 'net10.0', 'rev_1', 'csproj_hash', 'dotnet_hash', 1000, 9999999999, 1000, ?)",
    )
    .bind(&cid)
    .bind(build_id)
    .execute(store.pool_handle())
    .await
    .expect("seed consent");
    sqlx::query(
        "INSERT INTO build_runs(build_id, actor, workspace_id, project_id, grant_id, consent_id, assembly_name, target_framework, source_revision, csproj_sha256, staging_dir_name, lifecycle, recovery_required, created_at, updated_at)
         VALUES (?, 'op', 'ws_1', 'prj_1', 13, ?, 'MacroVix.Test', 'net10.0', 'rev_1', 'csproj_hash', ?, 'running', 0, 1000, 1000)",
    )
    .bind(build_id)
    .bind(&cid)
    .bind(stg_name)
    .execute(store.pool_handle())
    .await
    .expect("seed build_runs");
}

#[tokio::test]
async fn migration_0013_enforces_append_only_quiescence_and_blocks_root_only_recovery() {
    let store = Store::open(&temp_db_path("append_only"))
        .await
        .expect("connect and migrate through 0013");

    seed_build_run(&store, "bld_0013_1", "csb_stg_1").await;

    // Legacy or unverified witness without containment_instance_id / quiescence row.
    store
        .record_build_process_witness("bld_0013_1", "compile", 4242, 99999, 1001)
        .await
        .expect("insert witness");
    store
        .reconcile_interrupted_runs_on_startup(1002)
        .await
        .expect("reconcile");

    // Must fail closed at DB transaction boundary if build_watchdog_quiescence does not
    // prove quiescence for every witness.
    let weak_evidence = VerifiedBuildRecoveryEvidence::from_job_object_witness(
        "res_1".to_string(),
        "bld_0013_1".to_string(),
        "ws_1".to_string(),
        "prj_1".to_string(),
        "cs_bld_0013_1".to_string(),
        4242,
        99999,
        0,
        true,
        1003,
    )
    .expect("construct witness evidence");

    let err = store
        .record_build_recovery_resolution(&weak_evidence, "op", 1004)
        .await
        .expect_err("must reject recovery without build_watchdog_quiescence");
    assert!(
        err.to_string().contains("verified watchdog quiescence"),
        "unexpected error: {err}"
    );
}

#[tokio::test]
async fn migration_0013_allows_recovery_after_verified_watchdog_quiescence_and_is_immutable() {
    let db_path = temp_db_path("verified");
    let store = Store::open(&db_path)
        .await
        .expect("connect and migrate through 0013");

    seed_build_run(&store, "bld_0013_2", "csb_stg_2").await;

    store
        .record_build_process_witness_with_containment(
            "bld_0013_2",
            "compile",
            4242,
            99999,
            Some("cnt_compile_1"),
            Some(5555),
            Some(88888),
            1001,
        )
        .await
        .expect("insert containment-bound witness");

    store
        .record_live_job_object_quiescence(
            "bld_0013_2",
            "compile",
            "cnt_compile_1",
            1111,
            77777,
            5555,
            88888,
            4242,
            99999,
            1002,
        )
        .await
        .expect("record live_job_object quiescence");

    let rows = store
        .list_build_watchdog_quiescence("bld_0013_2")
        .await
        .expect("list quiescence");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].quiescence_proven);
    assert_eq!(rows[0].active_processes, 0);

    store
        .reconcile_interrupted_runs_on_startup(1003)
        .await
        .expect("reconcile");

    // Pre-spawn absence must be rejected when a worker witness exists.
    let pre_spawn = VerifiedBuildRecoveryEvidence::from_pre_spawn_absence(
        "res_pre".to_string(),
        "bld_0013_2".to_string(),
        "ws_1".to_string(),
        "prj_1".to_string(),
        "cs_bld_0013_2".to_string(),
        1003,
        true,
    )
    .expect("construct pre_spawn");
    let pre_err = store
        .record_build_recovery_resolution(&pre_spawn, "op", 1004)
        .await
        .expect_err("pre_spawn must fail when witnesses exist");
    assert!(pre_err.to_string().contains("worker witnesses exist"));

    // Verified watchdog quiescence succeeds.
    let evidence = VerifiedBuildRecoveryEvidence::from_watchdog_quiescence(
        "res_ok".to_string(),
        "bld_0013_2".to_string(),
        "ws_1".to_string(),
        "prj_1".to_string(),
        "cs_bld_0013_2".to_string(),
        4242,
        99999,
        &rows,
        1006,
    )
    .expect("construct watchdog quiescence evidence");

    store
        .record_build_recovery_resolution(&evidence, "op", 1007)
        .await
        .expect("recovery resolution succeeds with verified quiescence");

    // Append-only triggers block UPDATE and DELETE on build_watchdog_quiescence.
    let upd_err = sqlx::query("UPDATE build_watchdog_quiescence SET active_processes = 1")
        .execute(store.pool_handle())
        .await
        .expect_err("UPDATE must abort");
    assert!(upd_err.to_string().contains("append-only"));

    let del_err = sqlx::query("DELETE FROM build_watchdog_quiescence")
        .execute(store.pool_handle())
        .await
        .expect_err("DELETE must abort");
    assert!(del_err.to_string().contains("cannot be deleted"));
}
