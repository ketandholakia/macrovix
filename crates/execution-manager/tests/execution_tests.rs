use macrovix_execution_manager::ExecutionManager;
use macrovix_execution_manager::batch::run_mock_batch;
use macrovix_execution_manager::limits::{
    BoundedLogBuffer, MAX_BATCH_ITEMS, MAX_BATCH_OUTPUT_BYTES, MAX_BREAKPOINTS,
    MAX_CONCURRENT_EXECUTIONS, MAX_DEBUG_SESSIONS, MAX_DIAGNOSTIC_EVENTS, MAX_HISTORY_RUNS,
    MAX_LOG_BYTES, MAX_LOG_LINES, MAX_PARAMETER_BYTES, MAX_PENDING_QUEUE, MAX_STACK_FRAMES,
    push_bounded_diagnostic,
};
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

fn mock_request(id: &str, entry_point: &str) -> ExecutionRequest {
    ExecutionRequest {
        schema_version: 1,
        execution_id: id.to_string(),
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
fn state_machine_enforces_legal_transitions_terminal_immutability_and_stale_callbacks() {
    let mut sm = ExecutionStateMachine::new("e1".into(), "s1".into(), 5);
    assert_eq!(sm.rpc_outcome, RpcOutcome::NotDispatched);
    assert!(sm.transition(LifecycleState::Completed, 5).is_err());
    assert!(sm.transition(LifecycleState::Running, 5).is_err());
    assert!(sm.transition(LifecycleState::Validating, 4).is_err());
    assert!(sm.transition(LifecycleState::Validating, 5).is_ok());
    assert!(sm.transition(LifecycleState::AwaitingApproval, 5).is_ok());
    assert!(sm.transition(LifecycleState::Running, 5).is_ok());
    assert!(sm.transition(LifecycleState::Cancelled, 5).is_ok());
    // Cancelled after dispatch becomes Unknown + recovery_required and is immutable
    assert_eq!(sm.state, LifecycleState::Unknown);
    assert_eq!(sm.rpc_outcome, RpcOutcome::Unknown);
    assert!(sm.recovery_required);
    assert!(sm.transition(LifecycleState::Completed, 5).is_err());
    assert!(sm.transition(LifecycleState::Failed, 5).is_err());

    // Pre-dispatch cancel -> Cancelled + NotDispatched, also immutable
    let mut pre = ExecutionStateMachine::new("e2".into(), "s1".into(), 2);
    assert!(pre.transition(LifecycleState::Cancelled, 2).is_ok());
    assert_eq!(pre.state, LifecycleState::Cancelled);
    assert_eq!(pre.rpc_outcome, RpcOutcome::NotDispatched);
    assert!(!pre.recovery_required);
    assert!(pre.transition(LifecycleState::Validating, 2).is_err());

    // Normal completion -> Completed + Succeeded, immutable
    let mut done = ExecutionStateMachine::new("e3".into(), "s1".into(), 3);
    assert!(done.transition(LifecycleState::Validating, 3).is_ok());
    assert!(done.transition(LifecycleState::Running, 3).is_ok());
    assert!(done.transition(LifecycleState::Completed, 3).is_ok());
    assert_eq!(done.rpc_outcome, RpcOutcome::Succeeded);
    assert!(done.transition(LifecycleState::Failed, 3).is_err());
}

#[test]
fn mock_runtime_handles_outcomes_duplicates_expiry_revocation_timeout_and_recovery() {
    let mut mgr = ExecutionManager::default();
    let auth = valid_auth();
    let no_cancel = AtomicBool::new(false);

    let ok = mgr
        .run_mock(&mock_request("exec_ok", "Main.Run"), &auth, &no_cancel)
        .unwrap();
    assert_eq!(ok.lifecycle, "completed");
    assert_eq!(ok.rpc_outcome, "SUCCEEDED");
    assert!(!ok.recovery_required);

    // Duplicate execution_id refused (prevents unsafe replay)
    assert!(
        mgr.run_mock(&mock_request("exec_ok", "Main.Run"), &auth, &no_cancel)
            .is_err()
    );

    let fail = mgr
        .run_mock(&mock_request("exec_fail", "mock.fail"), &auth, &no_cancel)
        .unwrap();
    assert_eq!(fail.lifecycle, "failed");
    assert_eq!(fail.rpc_outcome, "FAILED");
    assert_eq!(fail.diagnostics.len(), 1);

    let pre_cancel = mgr
        .run_mock(
            &mock_request("exec_pre_cancel", "Main.Run"),
            &auth,
            &AtomicBool::new(true),
        )
        .unwrap();
    assert_eq!(pre_cancel.lifecycle, "cancelled");
    assert_eq!(pre_cancel.rpc_outcome, "NOT_DISPATCHED");

    // Authorization expiry, revocation, stale session, and untrusted mutation check
    let mut revoked_auth = valid_auth();
    revoked_auth.grant_revoked = true;
    let denied = mgr
        .run_mock(
            &mock_request("exec_revoked", "Main.Run"),
            &revoked_auth,
            &no_cancel,
        )
        .unwrap();
    assert_eq!(denied.lifecycle, "failed");
    assert_eq!(denied.rpc_outcome, "NOT_DISPATCHED");

    let mut expired_auth = valid_auth();
    expired_auth.grant_expired = true;
    let expired = mgr
        .run_mock(
            &mock_request("exec_expired", "Main.Run"),
            &expired_auth,
            &no_cancel,
        )
        .unwrap();
    assert_eq!(expired.lifecycle, "failed");
    assert_eq!(expired.rpc_outcome, "NOT_DISPATCHED");

    let mut stale_auth = valid_auth();
    stale_auth.session_current = false;
    let stale = mgr
        .run_mock(
            &mock_request("exec_stale", "Main.Run"),
            &stale_auth,
            &no_cancel,
        )
        .unwrap();
    assert_eq!(stale.rpc_outcome, "NOT_DISPATCHED");

    let mut untrusted = valid_auth();
    untrusted.workspace_trusted = false;
    assert!(untrusted.verify_for_run(true).is_err());

    // Timeout and cancel-during-execution produce UNKNOWN + recovery_blocked
    let timed_out = mgr
        .run_mock(
            &mock_request("exec_timeout", "mock.timeout"),
            &auth,
            &no_cancel,
        )
        .unwrap();
    assert_eq!(timed_out.lifecycle, "unknown");
    assert_eq!(timed_out.rpc_outcome, "UNKNOWN");
    assert!(timed_out.recovery_required);
    assert!(mgr.recovery_blocked());
    assert!(
        mgr.run_mock(&mock_request("exec_blocked", "Main.Run"), &auth, &no_cancel)
            .is_err()
    );
    assert!(
        mgr.reconcile_recovery_with_evidence("", &"a".repeat(64))
            .is_err()
    );
    assert!(
        mgr.reconcile_recovery_with_evidence("mock-evidence-v1", "short")
            .is_err()
    );
    assert!(
        mgr.reconcile_recovery_with_evidence("mock-evidence-v1", &"a".repeat(64))
            .is_ok()
    );
    assert!(!mgr.recovery_blocked());

    let cancel_during = mgr
        .run_mock(
            &mock_request("exec_cancel_during", "mock.cancelDuring"),
            &auth,
            &no_cancel,
        )
        .unwrap();
    assert_eq!(cancel_during.lifecycle, "unknown");
    assert_eq!(cancel_during.rpc_outcome, "UNKNOWN");
    assert!(cancel_during.recovery_required);
    assert!(
        mgr.reconcile_recovery_with_evidence("mock-evidence-v1", &"b".repeat(64))
            .is_ok()
    );
}

#[test]
fn concurrency_queue_saturation_and_history_retention() {
    let mut mgr = ExecutionManager::default();
    for i in 0..MAX_CONCURRENT_EXECUTIONS {
        assert!(mgr.acquire_slot().is_ok(), "slot {i}");
    }
    assert!(mgr.acquire_slot().is_err());
    mgr.release_slot();
    assert!(mgr.acquire_slot().is_ok());
    mgr.release_slot();
    mgr.release_slot();

    for i in 0..MAX_PENDING_QUEUE {
        assert!(mgr.enqueue(&format!("q_{i}")).is_ok());
    }
    assert!(mgr.enqueue("q_overflow").is_err());
    assert!(mgr.enqueue("q_0").is_err());
    assert_eq!(mgr.pending_count(), MAX_PENDING_QUEUE);
    assert_eq!(mgr.dequeue().as_deref(), Some("q_0"));

    let auth = valid_auth();
    let no_cancel = AtomicBool::new(false);
    for i in 0..(MAX_HISTORY_RUNS + 4) {
        let res = mgr
            .run_mock(
                &mock_request(&format!("hist_{i}"), "Main.Run"),
                &auth,
                &no_cancel,
            )
            .unwrap();
        assert_eq!(res.rpc_outcome, "SUCCEEDED");
    }
    assert_eq!(mgr.history().len(), MAX_HISTORY_RUNS);
    assert_eq!(mgr.history().front().unwrap().execution_id, "hist_4");

    // Actual multi-threaded concurrency safety test
    let shared = std::sync::Arc::new(std::sync::Mutex::new(ExecutionManager::default()));
    let mut handles = Vec::new();
    for t in 0..4 {
        let cloned = std::sync::Arc::clone(&shared);
        handles.push(std::thread::spawn(move || {
            let mut guard = cloned.lock().unwrap();
            let res = guard
                .run_mock(
                    &mock_request(&format!("thread_{t}"), "Main.Run"),
                    &valid_auth(),
                    &AtomicBool::new(false),
                )
                .unwrap();
            assert_eq!(res.rpc_outcome, "SUCCEEDED");
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(shared.lock().unwrap().history().len(), 4);
}

#[test]
fn log_buffer_redacts_secrets_and_enforces_line_byte_and_parameter_limits() {
    let mut buf = BoundedLogBuffer::default();
    buf.push("Connecting with token=super_secret_123");
    buf.push("Auth Bearer secret_jwt_token_here");
    buf.push("Field password=hunter2");
    assert_eq!(buf.lines()[0].text, "Connecting with token=[REDACTED]");
    assert_eq!(buf.lines()[1].text, "Auth Bearer [REDACTED]");
    assert_eq!(buf.lines()[2].text, "Field password=[REDACTED]");
    for i in 0..MAX_LOG_LINES + 10 {
        buf.push(&format!("line {i}"));
    }
    assert!(buf.truncated());
    assert_eq!(buf.lines().len(), MAX_LOG_LINES);

    let mut byte_buf = BoundedLogBuffer::default();
    let chunk = "x".repeat(1000);
    for _ in 0..600 {
        byte_buf.push(&chunk);
    }
    assert!(byte_buf.truncated());
    assert!(byte_buf.total_bytes() <= MAX_LOG_BYTES);

    let mut diags = Vec::new();
    for i in 0..(MAX_DIAGNOSTIC_EVENTS + 5) {
        push_bounded_diagnostic(&mut diags, "info", "test", &format!("d{i}"), "src/A.bas", 1);
    }
    assert_eq!(diags.len(), MAX_DIAGNOSTIC_EVENTS);

    let mut mgr = ExecutionManager::default();
    let mut oversized = mock_request("exec_big_params", "Main.Run");
    oversized.arguments_summary = "a".repeat(MAX_PARAMETER_BYTES + 1);
    let denied = mgr
        .run_mock(&oversized, &valid_auth(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(denied.rpc_outcome, "NOT_DISPATCHED");
    assert_eq!(denied.error_code, "EXEC_VALIDATION_FAILED");
}

#[test]
fn mock_dap_lifecycle_breakpoints_stepping_navigation_limits_and_vba_unsupported() {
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
    assert_eq!(started.frames[0].source_path, "src/Main.bas");
    assert_eq!(started.frames[0].line, 10);
    assert!(!started.variables.is_empty());

    // Pause when already paused is an invalid state transition
    assert!(
        dap.step(&DebugStepRequest {
            session_id: "dbg_1".into(),
            action: "pause".into(),
            frame_id: 1,
        })
        .is_err()
    );

    // Dynamic breakpoint update + continue hits updated breakpoint
    let updated = dap
        .set_breakpoints(
            "dbg_1",
            vec![BreakpointSpec {
                id: "bp2".into(),
                source_path: "src/Module2.bas".into(),
                line: 42,
                verified: true,
            }],
        )
        .unwrap();
    assert_eq!(updated.variables[1].value_preview, "1");

    let cont = dap
        .step(&DebugStepRequest {
            session_id: "dbg_1".into(),
            action: "continue".into(),
            frame_id: 1,
        })
        .unwrap();
    assert_eq!(cont.state, "paused");
    assert_eq!(cont.frames[0].source_path, "src/Module2.bas");
    assert_eq!(cont.frames[0].line, 42);

    // Clearing breakpoints and continuing enters running; stepping while running is refused until pause
    dap.set_breakpoints("dbg_1", vec![]).unwrap();
    let running = dap
        .step(&DebugStepRequest {
            session_id: "dbg_1".into(),
            action: "continue".into(),
            frame_id: 1,
        })
        .unwrap();
    assert_eq!(running.state, "running");
    assert!(
        dap.step(&DebugStepRequest {
            session_id: "dbg_1".into(),
            action: "stepOver".into(),
            frame_id: 1,
        })
        .is_err()
    );
    let paused = dap
        .step(&DebugStepRequest {
            session_id: "dbg_1".into(),
            action: "pause".into(),
            frame_id: 1,
        })
        .unwrap();
    assert_eq!(paused.state, "paused");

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
    assert_eq!(into.frames[0].source_path, "src/Helpers.bas");

    let over = dap
        .step(&DebugStepRequest {
            session_id: "dbg_1".into(),
            action: "stepOver".into(),
            frame_id: into.frames[0].id,
        })
        .unwrap();
    assert_eq!(over.frames[0].line, into.frames[0].line + 1);

    let out = dap
        .step(&DebugStepRequest {
            session_id: "dbg_1".into(),
            action: "stepOut".into(),
            frame_id: over.frames[0].id,
        })
        .unwrap();
    assert_eq!(out.frames.len(), 1);

    // Stack depth capped at MAX_STACK_FRAMES
    for _ in 0..(MAX_STACK_FRAMES + 5) {
        let s = dap
            .step(&DebugStepRequest {
                session_id: "dbg_1".into(),
                action: "stepInto".into(),
                frame_id: 0,
            })
            .unwrap();
        assert!(s.frames.len() <= MAX_STACK_FRAMES);
    }

    // Breakpoint limit (>128) and concurrent debug session limit (4)
    let too_many_bps: Vec<_> = (0..=MAX_BREAKPOINTS)
        .map(|i| BreakpointSpec {
            id: format!("bp_{i}"),
            source_path: "src/Main.bas".into(),
            line: (i + 1) as u32,
            verified: true,
        })
        .collect();
    assert!(dap.set_breakpoints("dbg_1", too_many_bps).is_err());

    for idx in 2..=MAX_DEBUG_SESSIONS {
        assert!(
            dap.start(&DebugSessionStartRequest {
                session_id: format!("dbg_{idx}"),
                project_id: "proj_1".into(),
                runtime: "mock".into(),
                entry_point: "Main.Run".into(),
                breakpoints: vec![],
            })
            .is_ok()
        );
    }
    assert!(
        dap.start(&DebugSessionStartRequest {
            session_id: "dbg_overflow".into(),
            project_id: "proj_1".into(),
            runtime: "mock".into(),
            entry_point: "Main.Run".into(),
            breakpoints: vec![],
        })
        .is_err()
    );

    let term = dap
        .step(&DebugStepRequest {
            session_id: "dbg_1".into(),
            action: "terminate".into(),
            frame_id: 0,
        })
        .unwrap();
    assert_eq!(term.state, "terminated");
    // Post-termination step rejected
    assert!(
        dap.step(&DebugStepRequest {
            session_id: "dbg_1".into(),
            action: "stepOver".into(),
            frame_id: 0,
        })
        .is_err()
    );
}

#[test]
fn workflow_dispatch_and_batch_enforce_policies_cancellation_unknown_and_limits() {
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

    let cancelled_wf = dispatch_workflow_mock(&wf_json, &auth, &AtomicBool::new(true)).unwrap();
    assert_eq!(cancelled_wf.status, "cancelled");
    assert_eq!(cancelled_wf.rpc_outcome, "NOT_DISPATCHED");

    let script_wf = json!({
        "schemaVersion": 1,
        "id": "wf_script",
        "nodes": [
            { "id": "n1", "type": "trigger", "config": {} },
            { "id": "n2", "type": "script", "config": { "code": "x" } }
        ],
        "edges": [{ "from": "n1", "fromPort": "out", "to": "n2", "toPort": "in" }]
    })
    .to_string();
    let unsupported_wf =
        dispatch_workflow_mock(&script_wf, &auth, &AtomicBool::new(false)).unwrap();
    assert_eq!(unsupported_wf.status, "unsupported");
    assert_eq!(unsupported_wf.rpc_outcome, "NOT_DISPATCHED");

    // Batch collision policies: fail, skip, overwriteWithApproval (with/without confirmation)
    let existing = BTreeSet::from(["dist/a.out".to_string()]);
    let items_two = vec![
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
    ];

    let batch_fail = run_mock_batch(
        &BatchRunRequest {
            batch_id: "b1".into(),
            project_id: "p1".into(),
            runtime: "mock".into(),
            collision_policy: "fail".into(),
            items: items_two.clone(),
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

    let batch_skip = run_mock_batch(
        &BatchRunRequest {
            batch_id: "b_skip".into(),
            project_id: "p1".into(),
            runtime: "mock".into(),
            collision_policy: "skip".into(),
            items: items_two.clone(),
        },
        &existing,
        &auth,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(batch_skip.results[0].outcome, "skipped");
    assert_eq!(batch_skip.results[1].outcome, "completed");

    let mut no_confirm = valid_auth();
    no_confirm.operator_confirmed = false;
    let batch_overwrite_denied = run_mock_batch(
        &BatchRunRequest {
            batch_id: "b_ow_no".into(),
            project_id: "p1".into(),
            runtime: "mock".into(),
            collision_policy: "overwriteWithApproval".into(),
            items: items_two.clone(),
        },
        &existing,
        &no_confirm,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(
        batch_overwrite_denied.results[0].outcome,
        "collisionRefused"
    );

    let batch_overwrite_ok = run_mock_batch(
        &BatchRunRequest {
            batch_id: "b_ow_ok".into(),
            project_id: "p1".into(),
            runtime: "mock".into(),
            collision_policy: "overwriteWithApproval".into(),
            items: items_two,
        },
        &existing,
        &auth,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(batch_overwrite_ok.completed_count, 2);

    // Duplicate batch item_id refused
    assert!(
        run_mock_batch(
            &BatchRunRequest {
                batch_id: "b_dup".into(),
                project_id: "p1".into(),
                runtime: "mock".into(),
                collision_policy: "skip".into(),
                items: vec![
                    BatchItemRequest {
                        item_id: "dup".into(),
                        source_path: "src/a.bas".into(),
                        output_path: "dist/1.out".into(),
                    },
                    BatchItemRequest {
                        item_id: "dup".into(),
                        source_path: "src/b.bas".into(),
                        output_path: "dist/2.out".into(),
                    },
                ],
            },
            &existing,
            &auth,
            &AtomicBool::new(false),
        )
        .is_err()
    );

    // Unknown item halts batch without auto-retry
    let batch_unk = run_mock_batch(
        &BatchRunRequest {
            batch_id: "b_unk".into(),
            project_id: "p1".into(),
            runtime: "mock".into(),
            collision_policy: "skip".into(),
            items: vec![
                BatchItemRequest {
                    item_id: "u1".into(),
                    source_path: "src/unknown.bas".into(),
                    output_path: "dist/u1.out".into(),
                },
                BatchItemRequest {
                    item_id: "u2".into(),
                    source_path: "src/after.bas".into(),
                    output_path: "dist/u2.out".into(),
                },
            ],
        },
        &existing,
        &auth,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(batch_unk.results.len(), 1);
    assert_eq!(batch_unk.results[0].outcome, "unknown");

    // Cancellation marks remaining items cancelled
    let batch_cancel = run_mock_batch(
        &BatchRunRequest {
            batch_id: "b_cancel".into(),
            project_id: "p1".into(),
            runtime: "mock".into(),
            collision_policy: "skip".into(),
            items: vec![BatchItemRequest {
                item_id: "c1".into(),
                source_path: "src/a.bas".into(),
                output_path: "dist/c1.out".into(),
            }],
        },
        &existing,
        &auth,
        &AtomicBool::new(true),
    )
    .unwrap();
    assert_eq!(batch_cancel.results[0].outcome, "cancelled");

    // Aggregate output byte limit enforced
    let huge_path = "x".repeat(MAX_BATCH_OUTPUT_BYTES);
    let batch_bytes = run_mock_batch(
        &BatchRunRequest {
            batch_id: "b_bytes".into(),
            project_id: "p1".into(),
            runtime: "mock".into(),
            collision_policy: "skip".into(),
            items: vec![BatchItemRequest {
                item_id: "big".into(),
                source_path: "src/a.bas".into(),
                output_path: huge_path,
            }],
        },
        &existing,
        &auth,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(batch_bytes.results[0].outcome, "failed");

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

#[cfg(windows)]
#[test]
fn synthetic_job_object_containment_and_descendant_quiescence() {
    use macrovix_execution_manager::containment_proto::run_synthetic_contained;
    use macrovix_execution_manager::external_worker::is_process_alive;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    let cmd = Path::new(r"C:\Windows\System32\cmd.exe");
    let ok = run_synthetic_contained(
        cmd,
        r#"cmd.exe /C echo synthetic-contained-ok"#,
        Duration::from_secs(5),
        4096,
        4,
        128 * 1024 * 1024,
    )
    .unwrap();
    assert!(!ok.timed_out);
    assert_eq!(ok.exit_code, 0);
    assert!(ok.stdout_bounded.contains("synthetic-contained-ok"));
    assert_eq!(ok.remaining_active_processes, 0);
    assert!(ok.root_pid > 0 && ok.creation_time_100ns > 0);

    // Deterministic non-network parent+descendant helper inside Job Object containment
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().unwrap().parent().unwrap();
    let helper_exe = repo_root.join(r"target\debug\examples\containment_probe_helper.exe");
    assert!(
        helper_exe.is_file(),
        "Build containment_probe_helper first: cargo build -p macrovix-execution-manager --example containment_probe_helper"
    );

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let ready_file = std::env::temp_dir().join(format!("mvx_job_probe_{nanos}.json"));
    let _ = std::fs::remove_file(&ready_file);
    let _ = std::fs::remove_file(format!("{}.child", ready_file.display()));

    let probe_cmd = format!("\"{}\" \"{}\"", helper_exe.display(), ready_file.display());
    let killed = run_synthetic_contained(
        &helper_exe,
        &probe_cmd,
        Duration::from_millis(600),
        4096,
        8,
        128 * 1024 * 1024,
    )
    .unwrap();
    assert!(
        killed.timed_out,
        "expected Job Object timeout on probe helper"
    );
    assert_eq!(killed.remaining_active_processes, 0);
    assert!(killed.total_processes_spawned >= 2);
    if let Ok(raw) = std::fs::read_to_string(&ready_file)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
        && let (Some(ppid), Some(cpid)) = (val["parentPid"].as_u64(), val["childPid"].as_u64())
    {
        assert!(
            !is_process_alive(ppid as u32),
            "parent PID must not survive"
        );
        assert!(
            !is_process_alive(cpid as u32),
            "descendant PID must not survive"
        );
    }
    let _ = std::fs::remove_file(&ready_file);
    let _ = std::fs::remove_file(format!("{}.child", ready_file.display()));
}
