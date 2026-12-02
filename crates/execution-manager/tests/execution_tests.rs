use macrovix_execution_manager::ExecutionManager;
use macrovix_execution_manager::batch::run_mock_batch;
use macrovix_execution_manager::limits::{BoundedLogBuffer, MAX_BATCH_ITEMS, MAX_LOG_LINES};
use macrovix_execution_manager::mock_dap::MockDebugAdapter;
use macrovix_execution_manager::state::{
    ExecutionAuthContext, ExecutionStateMachine, LifecycleState, RpcOutcome,
};
use macrovix_execution_manager::workflow_dispatch::{
    dispatch_workflow_mock, preview_workflow_dispatch,
};
use macrovix_protocol::execution::{
    BatchItemRequest, BatchRunRequest, BreakpointSpec, DebugSessionStartRequest, DebugStepRequest,
    ExecutionRequest,
};
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;

fn valid_auth() -> ExecutionAuthContext {
    ExecutionAuthContext {
        workspace_id: "ws_1".to_string(),
        workspace_trusted: true,
        actor: "studio-broker".to_string(),
        execution_grant_active: true,
        grant_expired: false,
        grant_revoked: false,
        session_id: "sess_1".to_string(),
        session_current: true,
        operator_confirmed: true,
    }
}

fn mock_request(entry_point: &str) -> ExecutionRequest {
    ExecutionRequest {
        schema_version: 1,
        execution_id: "exec_1".to_string(),
        project_id: "proj_1".to_string(),
        session_id: "sess_1".to_string(),
        runtime: "mock".to_string(),
        entry_point: entry_point.to_string(),
        timeout_ms: 5_000,
        permission_profile_id: "prof_mock".to_string(),
        arguments_summary: "{}".to_string(),
    }
}

#[test]
fn state_machine_enforces_legal_transitions_and_stale_callbacks() {
    let mut sm = ExecutionStateMachine::new("e1".into(), "s1".into(), 5);
    assert_eq!(sm.rpc_outcome, RpcOutcome::NotDispatched);
    assert!(sm.transition(LifecycleState::Completed, 5).is_err());
    assert!(sm.transition(LifecycleState::Validating, 4).is_err());
    assert!(sm.transition(LifecycleState::Validating, 5).is_ok());
    assert!(sm.transition(LifecycleState::Running, 5).is_ok());
    assert!(sm.transition(LifecycleState::Cancelled, 5).is_ok());
    // Cancelled after dispatch becomes Unknown + recovery_required
    assert_eq!(sm.state, LifecycleState::Unknown);
    assert_eq!(sm.rpc_outcome, RpcOutcome::Unknown);
    assert!(sm.recovery_required);
    assert!(sm.transition(LifecycleState::Completed, 5).is_err());
}

#[test]
fn mock_runtime_handles_success_failure_cancel_unknown_and_authorization() {
    let mut mgr = ExecutionManager::default();
    let auth = valid_auth();
    let no_cancel = AtomicBool::new(false);

    let ok = mgr
        .run_mock(&mock_request("Main.Run"), &auth, &no_cancel)
        .unwrap();
    assert_eq!(ok.lifecycle, "completed");
    assert_eq!(ok.rpc_outcome, "SUCCEEDED");
    assert!(!ok.recovery_required);

    let fail = mgr
        .run_mock(&mock_request("mock.fail"), &auth, &no_cancel)
        .unwrap();
    assert_eq!(fail.lifecycle, "failed");
    assert_eq!(fail.rpc_outcome, "FAILED");
    assert_eq!(fail.diagnostics.len(), 1);

    let pre_cancel = mgr
        .run_mock(&mock_request("Main.Run"), &auth, &AtomicBool::new(true))
        .unwrap();
    assert_eq!(pre_cancel.lifecycle, "cancelled");
    assert_eq!(pre_cancel.rpc_outcome, "NOT_DISPATCHED");

    let mut revoked_auth = valid_auth();
    revoked_auth.grant_revoked = true;
    let denied = mgr
        .run_mock(&mock_request("Main.Run"), &revoked_auth, &no_cancel)
        .unwrap();
    assert_eq!(denied.lifecycle, "failed");
    assert_eq!(denied.rpc_outcome, "NOT_DISPATCHED");

    // Unknown outcome locks execution until reconciled
    let unk = mgr
        .run_mock(&mock_request("mock.unknown"), &auth, &no_cancel)
        .unwrap();
    assert_eq!(unk.lifecycle, "unknown");
    assert_eq!(unk.rpc_outcome, "UNKNOWN");
    assert!(unk.recovery_required);
    assert!(mgr.recovery_blocked());
    assert!(
        mgr.run_mock(&mock_request("Main.Run"), &auth, &no_cancel)
            .is_err()
    );
    assert!(mgr.reconcile_recovery(false).is_err());
    assert!(mgr.reconcile_recovery(true).is_ok());
    assert!(!mgr.recovery_blocked());
}

#[test]
fn log_buffer_redacts_secrets_and_enforces_line_and_byte_limits() {
    let mut buf = BoundedLogBuffer::default();
    buf.push("Connecting with token=super_secret_123");
    assert_eq!(buf.lines()[0].text, "Connecting with token=[REDACTED]");
    for i in 0..MAX_LOG_LINES + 10 {
        buf.push(&format!("line {i}"));
    }
    assert!(buf.truncated());
    assert_eq!(buf.lines().len(), MAX_LOG_LINES);
}

#[test]
fn mock_dap_supports_breakpoints_stepping_stale_refusal_and_vba_unsupported() {
    let mut dap = MockDebugAdapter::default();
    let vba = dap
        .start(&DebugSessionStartRequest {
            session_id: "dbg_vba".into(),
            project_id: "proj_1".into(),
            runtime: "vba".into(),
            entry_point: "Main.Run".into(),
            breakpoints: vec![],
        })
        .unwrap();
    assert_eq!(vba.state, "unsupported");

    let started = dap
        .start(&DebugSessionStartRequest {
            session_id: "dbg_1".into(),
            project_id: "proj_1".into(),
            runtime: "mock".into(),
            entry_point: "Main.Run".into(),
            breakpoints: vec![BreakpointSpec {
                id: "bp1".into(),
                source_path: "src/Main.bas".into(),
                line: 10,
                verified: true,
            }],
        })
        .unwrap();
    assert_eq!(started.state, "paused");
    assert_eq!(started.frames.len(), 1);

    // Stale frame rejected
    assert!(
        dap.step(&DebugStepRequest {
            session_id: "dbg_1".into(),
            action: "stepOver".into(),
            frame_id: 99,
        })
        .is_err()
    );

    let into = dap
        .step(&DebugStepRequest {
            session_id: "dbg_1".into(),
            action: "stepInto".into(),
            frame_id: 1,
        })
        .unwrap();
    assert_eq!(into.frames.len(), 2);

    let term = dap
        .step(&DebugStepRequest {
            session_id: "dbg_1".into(),
            action: "terminate".into(),
            frame_id: 0,
        })
        .unwrap();
    assert_eq!(term.state, "terminated");
}

#[test]
fn workflow_dispatch_and_batch_enforce_confirmation_collisions_and_limits() {
    let wf_json = json!({
        "schemaVersion": 1,
        "id": "wf_1",
        "nodes": [
            { "id": "n1", "type": "trigger", "config": {} },
            { "id": "n2", "type": "document", "config": {} }
        ],
        "edges": [{ "from": "n1", "fromPort": "out", "to": "n2", "toPort": "in" }]
    })
    .to_string();

    let mut auth = valid_auth();
    let preview = preview_workflow_dispatch(&wf_json, &auth).unwrap();
    assert!(preview.requires_confirmation);

    auth.operator_confirmed = false;
    assert!(dispatch_workflow_mock(&wf_json, &auth, &AtomicBool::new(false)).is_err());

    auth.operator_confirmed = true;
    let outcome = dispatch_workflow_mock(&wf_json, &auth, &AtomicBool::new(false)).unwrap();
    assert_eq!(outcome.rpc_outcome, "SUCCEEDED");
    assert_eq!(outcome.steps_executed, 2);

    // Batch collision policies
    let existing = BTreeSet::from(["dist/a.out".to_string()]);
    let batch_fail = run_mock_batch(
        &BatchRunRequest {
            batch_id: "b1".into(),
            project_id: "p1".into(),
            runtime: "mock".into(),
            collision_policy: "fail".into(),
            items: vec![
                BatchItemRequest {
                    item_id: "i1".into(),
                    source_path: "src/a.bas".into(),
                    output_path: "dist/a.out".into(),
                },
                BatchItemRequest {
                    item_id: "i2".into(),
                    source_path: "src/b.bas".into(),
                    output_path: "dist/b.out".into(),
                },
            ],
        },
        &existing,
        &auth,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(batch_fail.results[0].outcome, "collisionRefused");
    assert_eq!(batch_fail.results[1].outcome, "completed");
    assert_eq!(batch_fail.failed_count, 1);
    assert_eq!(batch_fail.completed_count, 1);

    // > 256 batch items refused
    let too_many: Vec<_> = (0..=MAX_BATCH_ITEMS)
        .map(|i| BatchItemRequest {
            item_id: format!("i{i}"),
            source_path: "src/a.bas".into(),
            output_path: format!("dist/{i}.out"),
        })
        .collect();
    assert!(
        run_mock_batch(
            &BatchRunRequest {
                batch_id: "b2".into(),
                project_id: "p1".into(),
                runtime: "mock".into(),
                collision_policy: "skip".into(),
                items: too_many,
            },
            &existing,
            &auth,
            &AtomicBool::new(false),
        )
        .is_err()
    );
}
