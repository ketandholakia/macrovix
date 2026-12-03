use macrovix_execution_manager::external_batch::{
    BrokerCollisionPolicy, ExternalBatchItemOutcome, ExternalBatchItemSpec, ExternalBatchPreview,
    ExternalBatchRuntime, ExternalBatchService, MAX_EXTERNAL_BATCH_CONCURRENCY,
};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};

fn sample_preview(batch_id: &str) -> ExternalBatchPreview {
    ExternalBatchPreview {
        preview_id: format!("bp_{batch_id}"),
        batch_id: batch_id.to_string(),
        actor: "op@local".to_string(),
        workspace_id: "ws_batch".to_string(),
        project_id: "proj_batch".to_string(),
        max_concurrency: MAX_EXTERNAL_BATCH_CONCURRENCY,
        items: vec![
            ExternalBatchItemSpec {
                item_id: "i_node".to_string(),
                runtime: ExternalBatchRuntime::NodeJs,
                entry_point: "src/a.mjs".to_string(),
                artifact_sha256: "a".repeat(64),
                dependency_manifest_sha256: "b".repeat(64),
                consent_id: "c_node".to_string(),
                broker_output_path: "out/a.json".to_string(),
            },
            ExternalBatchItemSpec {
                item_id: "i_dotnet".to_string(),
                runtime: ExternalBatchRuntime::PrebuiltDotNet,
                entry_point: "bin/Worker.dll".to_string(),
                artifact_sha256: "c".repeat(64),
                dependency_manifest_sha256: "d".repeat(64),
                consent_id: "c_dotnet".to_string(),
                broker_output_path: "out/b.json".to_string(),
            },
            ExternalBatchItemSpec {
                item_id: "i_python".to_string(),
                runtime: ExternalBatchRuntime::Python,
                entry_point: "src/c.py".to_string(),
                artifact_sha256: "e".repeat(64),
                dependency_manifest_sha256: "f".repeat(64),
                consent_id: "c_python".to_string(),
                broker_output_path: "out/c.json".to_string(),
            },
        ],
    }
}

#[test]
fn external_batch_mixed_runtime_consent_collision_unknown_halt_and_zero_spawn_denials() {
    assert!(!ExternalBatchService::is_production_enabled());
    let mut svc = ExternalBatchService::default();
    let cancel = AtomicBool::new(false);
    let empty = BTreeSet::new();

    // 1. Unconfirmed & excessive concurrency refused with 0 spawns
    let prev = sample_preview("b1");
    assert!(
        svc.execute_batch(
            &prev,
            "op@local",
            "ws_batch",
            false,
            BrokerCollisionPolicy::Fail,
            &empty,
            &cancel,
            |_| unreachable!()
        )
        .is_err()
    );
    let mut bad_conc = prev.clone();
    bad_conc.max_concurrency = 3;
    assert!(
        svc.execute_batch(
            &bad_conc,
            "op@local",
            "ws_batch",
            true,
            BrokerCollisionPolicy::Fail,
            &empty,
            &cancel,
            |_| unreachable!()
        )
        .is_err()
    );
    assert_eq!(svc.spawn_attempts.load(Ordering::Acquire), 0);

    // 2. Mixed-runtime batch with collision skip on i_dotnet
    let mut existing = BTreeSet::new();
    existing.insert("out/b.json".to_string());
    let res = svc
        .execute_batch(
            &prev,
            "op@local",
            "ws_batch",
            true,
            BrokerCollisionPolicy::Skip,
            &existing,
            &cancel,
            |item| ExternalBatchItemOutcome {
                item_id: item.item_id.clone(),
                lifecycle: "completed".to_string(),
                rpc_outcome: "SUCCEEDED".to_string(),
                recovery_required: false,
                message: "ok".to_string(),
            },
        )
        .unwrap();
    assert_eq!(res.outcomes.len(), 3);
    assert_eq!(res.outcomes[0].lifecycle, "completed");
    assert_eq!(res.outcomes[1].lifecycle, "skipped");
    assert_eq!(res.outcomes[2].lifecycle, "completed");
    assert_eq!(svc.spawn_attempts.load(Ordering::Acquire), 2);

    // 3. Replay of consumed consent refused
    assert!(
        svc.execute_batch(
            &prev,
            "op@local",
            "ws_batch",
            true,
            BrokerCollisionPolicy::Fail,
            &empty,
            &cancel,
            |_| unreachable!()
        )
        .is_err()
    );

    // 4. UNKNOWN halts remaining items & blocks subsequent batches
    let mut prev2 = sample_preview("b2");
    for item in &mut prev2.items {
        item.consent_id = format!("{}_2", item.consent_id);
    }
    let res2 = svc
        .execute_batch(
            &prev2,
            "op@local",
            "ws_batch",
            true,
            BrokerCollisionPolicy::Fail,
            &empty,
            &cancel,
            |item| {
                if item.item_id == "i_dotnet" {
                    ExternalBatchItemOutcome {
                        item_id: item.item_id.clone(),
                        lifecycle: "unknown".to_string(),
                        rpc_outcome: "UNKNOWN".to_string(),
                        recovery_required: true,
                        message: "timeout".to_string(),
                    }
                } else {
                    ExternalBatchItemOutcome {
                        item_id: item.item_id.clone(),
                        lifecycle: "completed".to_string(),
                        rpc_outcome: "SUCCEEDED".to_string(),
                        recovery_required: false,
                        message: "ok".to_string(),
                    }
                }
            },
        )
        .unwrap();
    assert!(res2.halted_on_unknown);
    assert!(res2.recovery_blocked);
    assert_eq!(res2.outcomes[2].rpc_outcome, "NOT_DISPATCHED");

    let mut prev3 = sample_preview("b3");
    for item in &mut prev3.items {
        item.consent_id = format!("{}_3", item.consent_id);
    }
    assert!(
        svc.execute_batch(
            &prev3,
            "op@local",
            "ws_batch",
            true,
            BrokerCollisionPolicy::Fail,
            &empty,
            &cancel,
            |_| unreachable!()
        )
        .is_err()
    );
}
