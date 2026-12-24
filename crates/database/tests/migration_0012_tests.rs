//! Qualification tests for `0012_build_recovery_resolutions.sql` and atomic
//! evidence-backed build recovery persistence.

use macrovix_database::Store;
use macrovix_database::execution::VerifiedBuildRecoveryEvidence;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_db_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("macrovix_0012_{name}_{nanos}.sqlite"))
}

async fn seed_workspace_and_build(
    store: &Store,
    build_id: &str,
    lifecycle: &str,
    recovery_req: i64,
) {
    store
        .ensure_workspace("ws_12", &PathBuf::from("D:\\tmp\\ws_12"))
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
         VALUES ('proj_12', 'ws_12', 'Proj 12', 'macrovix.json', '2026-12-13T00:00:00Z')
         ON CONFLICT(id, workspace_id) DO NOTHING",
    )
    .execute(store.pool_handle())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO authorization_grants(id, actor, workspace_id, scope, expires_at)
         VALUES (12, 'op@local', 'ws_12', 'build_workspace', 9999999999)
         ON CONFLICT(id) DO NOTHING",
    )
    .execute(store.pool_handle())
    .await
    .unwrap();
    let cid = format!("bcons_{build_id}");
    sqlx::query(
        "INSERT INTO build_consents(consent_id, actor, workspace_id, project_id, grant_id, assembly_name, target_framework, source_revision, csproj_sha256, dotnet_sha256, issued_at, expires_at, consumed_at, consumed_build_id)
         VALUES (?, 'op@local', 'ws_12', 'proj_12', 12, 'App', 'net10.0', 'rev', 'cs', 'dn', 1000, 9999999999, 1000, ?)",
    )
    .bind(&cid)
    .bind(build_id)
    .execute(store.pool_handle())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO build_runs(build_id, actor, workspace_id, project_id, grant_id, consent_id, assembly_name, target_framework, source_revision, csproj_sha256, staging_dir_name, lifecycle, recovery_required, created_at, updated_at)
         VALUES (?, 'op@local', 'ws_12', 'proj_12', 12, ?, 'App', 'net10.0', 'rev', 'cs', 'csb_stg_test', ?, ?, 1000, 1000)",
    )
    .bind(build_id)
    .bind(&cid)
    .bind(lifecycle)
    .bind(recovery_req)
    .execute(store.pool_handle())
    .await
    .unwrap();
}

#[test]
fn fresh_0012_enforces_verified_recovery_evidence_immutability_and_fail_closed_state() {
    let db_path = temp_db_path("fresh");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let store = Store::open(&db_path).await.unwrap();
        seed_workspace_and_build(&store, "b_unk_1", "unknown", 1).await;

        // Evidence invariants reject unverified / incomplete witnesses
        assert!(
            VerifiedBuildRecoveryEvidence::from_job_object_witness(
                "res_bad".into(),
                "b_unk_1".into(),
                "ws_12".into(),
                "proj_12".into(),
                "bcons_b_unk_1".into(),
                1234,
                5678,
                1,
                true,
                2000,
            )
            .is_err()
        );
        assert!(
            VerifiedBuildRecoveryEvidence::from_pre_spawn_absence(
                "res_bad2".into(),
                "b_unk_1".into(),
                "ws_12".into(),
                "proj_12".into(),
                "bcons_b_unk_1".into(),
                2000,
                false,
            )
            .is_err()
        );

        let valid_ev = VerifiedBuildRecoveryEvidence::from_job_object_witness(
            "res_1".into(),
            "b_unk_1".into(),
            "ws_12".into(),
            "proj_12".into(),
            "bcons_b_unk_1".into(),
            4242,
            999000,
            0,
            true,
            2000,
        )
        .unwrap();

        // Wrong actor / wrong build / wrong workspace rejected without clearing recovery_required
        assert!(
            store
                .record_build_recovery_resolution(&valid_ev, "other@local", 2100)
                .await
                .is_err()
        );
        let wrong_ws_ev = VerifiedBuildRecoveryEvidence::from_job_object_witness(
            "res_wrong_ws".into(),
            "b_unk_1".into(),
            "ws_other".into(),
            "proj_12".into(),
            "bcons_b_unk_1".into(),
            4242,
            999000,
            0,
            true,
            2000,
        )
        .unwrap();
        assert!(
            store
                .record_build_recovery_resolution(&wrong_ws_ev, "op@local", 2100)
                .await
                .is_err()
        );
        assert_eq!(
            store
                .unresolved_build_recovery_runs("ws_12")
                .await
                .unwrap()
                .len(),
            1
        );

        // Valid atomic resolution succeeds, clears recovery_required, and preserves historical 'unknown'
        store
            .record_build_recovery_resolution(&valid_ev, "op@local", 2100)
            .await
            .unwrap();
        let after = store.get_build_run("b_unk_1").await.unwrap().unwrap();
        assert_eq!(after.lifecycle, "unknown");
        assert!(!after.recovery_required);
        assert!(
            store
                .unresolved_build_recovery_runs("ws_12")
                .await
                .unwrap()
                .is_empty()
        );

        // Duplicate resolution rejected
        let dup_ev = VerifiedBuildRecoveryEvidence::from_job_object_witness(
            "res_dup".into(),
            "b_unk_1".into(),
            "ws_12".into(),
            "proj_12".into(),
            "bcons_b_unk_1".into(),
            4242,
            999000,
            0,
            true,
            2200,
        )
        .unwrap();
        assert!(
            store
                .record_build_recovery_resolution(&dup_ev, "op@local", 2200)
                .await
                .is_err()
        );

        // Append-only triggers block UPDATE and DELETE on build_recovery_resolutions
        assert!(
            sqlx::query("UPDATE build_recovery_resolutions SET evidence_kind = 'tampered'")
                .execute(store.pool_handle())
                .await
                .is_err()
        );
        assert!(
            sqlx::query("DELETE FROM build_recovery_resolutions WHERE resolution_id = 'res_1'")
                .execute(store.pool_handle())
                .await
                .is_err()
        );

        // Inconsistent state: lifecycle='unknown' with recovery_required=0 and NO resolution row fails closed
        seed_workspace_and_build(&store, "b_inconsistent", "unknown", 0).await;
        let unresolved = store.unresolved_build_recovery_runs("ws_12").await.unwrap();
        assert_eq!(unresolved.len(), 1);
        assert_eq!(unresolved[0].build_id, "b_inconsistent");

        store.close().await;
    });
    let _ = std::fs::remove_file(&db_path);
}
