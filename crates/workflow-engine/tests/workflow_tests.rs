use macrovix_protocol::visual::RecordingProvenance;
use macrovix_workflow_engine::{
    MAX_INTERPRETER_STEPS, MAX_LOOP_ITERATIONS, MAX_NODES, MAX_WORKFLOW_BYTES, RecordedActionInput,
    SimulationContext, normalize_recorded_actions, simulate_workflow, validate_workflow_json,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

fn valid_workflow_json() -> String {
    json!({
        "schemaVersion": 1,
        "id": "wf_1",
        "name": "Sample",
        "variables": [{ "name": "count", "type": "number", "defaultValue": 3 }],
        "nodes": [
            { "id": "n1", "type": "trigger", "label": "Start", "position": { "x": 10, "y": 10 }, "config": {} },
            { "id": "n2", "type": "document", "label": "Doc", "position": { "x": 110, "y": 10 }, "config": {} },
            { "id": "n3", "type": "loop", "label": "Loop", "position": { "x": 210, "y": 10 }, "config": { "maxIterations": 3 } }
        ],
        "edges": [
            { "id": "e1", "from": "n1", "fromPort": "out", "to": "n2", "toPort": "in" },
            { "id": "e2", "from": "n2", "fromPort": "out", "to": "n3", "toPort": "in" }
        ]
    })
    .to_string()
}

#[test]
fn validates_and_simulates_deterministic_workflow() {
    let (doc, val) = validate_workflow_json(&valid_workflow_json());
    assert!(val.valid, "{:?}", val.diagnostics);
    let doc = doc.unwrap();
    let sim = simulate_workflow(
        &doc,
        &SimulationContext::default(),
        MAX_INTERPRETER_STEPS,
        &AtomicBool::new(false),
    );
    assert_eq!(sim.status, "completed".to_string());
    assert_eq!(sim.steps_executed, 5); // 1 trigger + 1 document + 3 loop iterations
    assert_eq!(sim.traces.len(), 5);
}

#[test]
fn rejects_cycles_and_out_of_range_loops_and_oversized_workflows() {
    let cyclic = json!({
        "schemaVersion": 1,
        "id": "wf_cycle",
        "nodes": [
            { "id": "a", "type": "document", "config": {} },
            { "id": "b", "type": "shape", "config": {} }
        ],
        "edges": [
            { "from": "a", "fromPort": "out", "to": "b", "toPort": "in" },
            { "from": "b", "fromPort": "out", "to": "a", "toPort": "in" }
        ]
    })
    .to_string();
    let (_, res) = validate_workflow_json(&cyclic);
    assert!(!res.valid);
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "WF_CYCLE_DETECTED")
    );

    let bad_loop = json!({
        "schemaVersion": 1,
        "id": "wf_loop",
        "nodes": [{ "id": "l", "type": "loop", "config": { "maxIterations": MAX_LOOP_ITERATIONS + 1 } }],
        "edges": []
    })
    .to_string();
    let (_, res_loop) = validate_workflow_json(&bad_loop);
    assert!(!res_loop.valid);
    assert!(
        res_loop
            .diagnostics
            .iter()
            .any(|d| d.code == "WF_INVALID_LOOP_BOUND")
    );

    let huge = " ".repeat(MAX_WORKFLOW_BYTES + 1);
    let (_, res_huge) = validate_workflow_json(&huge);
    assert!(!res_huge.valid);
    assert!(
        res_huge
            .diagnostics
            .iter()
            .any(|d| d.code == "WF_SIZE_LIMIT")
    );

    let too_many_nodes: Vec<Value> = (0..=MAX_NODES)
        .map(|i| json!({ "id": format!("n{i}"), "type": "document", "config": {} }))
        .collect();
    let (_, res_nodes) = validate_workflow_json(
        &json!({ "schemaVersion": 1, "id": "wf_many", "nodes": too_many_nodes, "edges": [] })
            .to_string(),
    );
    assert!(!res_nodes.valid);
    assert!(
        res_nodes
            .diagnostics
            .iter()
            .any(|d| d.code == "WF_NODE_LIMIT")
    );
}

#[test]
fn enforces_step_limit_cancellation_script_refusal_and_no_retry() {
    let (doc, _) = validate_workflow_json(&valid_workflow_json());
    let doc = doc.unwrap();

    // Cooperative cancellation
    let cancelled = simulate_workflow(
        &doc,
        &SimulationContext::default(),
        100,
        &AtomicBool::new(true),
    );
    assert_eq!(cancelled.status, "cancelled".to_string());
    assert_eq!(cancelled.steps_executed, 0);

    // Step limit
    let capped = simulate_workflow(
        &doc,
        &SimulationContext::default(),
        2,
        &AtomicBool::new(false),
    );
    assert_eq!(capped.status, "stepLimitReached".to_string());
    assert_eq!(capped.steps_executed, 2);

    // No retry on simulated failure
    let ctx_fail = SimulationContext {
        mock_fail_node_id: Some("n2".to_string()),
        ..SimulationContext::default()
    };
    let failed = simulate_workflow(&doc, &ctx_fail, 100, &AtomicBool::new(false));
    assert_eq!(failed.status, "failed".to_string());
    assert_eq!(failed.steps_executed, 2);

    // Script node disabled offline
    let (script_doc, _) = validate_workflow_json(
        &json!({
            "schemaVersion": 1,
            "id": "wf_script",
            "nodes": [{ "id": "s1", "type": "script", "config": { "code": "MsgBox 1" } }],
            "edges": []
        })
        .to_string(),
    );
    let sim_script = simulate_workflow(
        &script_doc.unwrap(),
        &SimulationContext::default(),
        10,
        &AtomicBool::new(false),
    );
    assert_eq!(sim_script.status, "unsupported".to_string());
}

#[test]
fn normalizes_typed_recorded_actions_and_reports_unsupported() {
    let actions = vec![
        RecordedActionInput {
            id: "a1".to_string(),
            action_type: "document.inspectActive".to_string(),
            target_kind: "document".to_string(),
            parameters: BTreeMap::new(),
            provenance: RecordingProvenance::Mock,
        },
        RecordedActionInput {
            id: "a2".to_string(),
            action_type: "mouse.rawClick".to_string(),
            target_kind: "screen".to_string(),
            parameters: BTreeMap::new(),
            provenance: RecordingProvenance::Mock,
        },
    ];
    let (wf, records) = normalize_recorded_actions("wf_rec", "Recorded", &actions);
    assert_eq!(wf.nodes.len(), 2); // trigger + 1 supported action
    assert_eq!(wf.edges.len(), 1);
    assert_eq!(records[0].status, "supported".to_string());
    assert_eq!(records[1].status, "unsupported".to_string());
}

#[test]
fn validates_draft_compatibility_ports_duplicates_and_variable_memory_limits() {
    // Draft v1 without optional label, position, variables, edge id
    let draft = json!({
        "schemaVersion": 1,
        "id": "wf_draft",
        "nodes": [
            { "id": "n1", "type": "trigger", "config": {} },
            { "id": "n2", "type": "document", "config": {} }
        ],
        "edges": [
            { "from": "n1", "fromPort": "out", "to": "n2", "toPort": "in" }
        ]
    })
    .to_string();
    let (_, res_draft) = validate_workflow_json(&draft);
    assert!(res_draft.valid, "{:?}", res_draft.diagnostics);

    // Duplicate node & edge IDs, missing endpoint, incompatible port
    let bad = json!({
        "schemaVersion": 1,
        "id": "wf_bad",
        "nodes": [
            { "id": "n1", "type": "document", "config": {} },
            { "id": "n1", "type": "shape", "config": {} }
        ],
        "edges": [
            { "id": "e1", "from": "n1", "fromPort": "document", "to": "missing", "toPort": "in" },
            { "id": "e1", "from": "n1", "fromPort": "document", "to": "n1", "toPort": "in" }
        ]
    })
    .to_string();
    let (_, res_bad) = validate_workflow_json(&bad);
    assert!(!res_bad.valid);
    assert!(
        res_bad
            .diagnostics
            .iter()
            .any(|d| d.code == "WF_DUPLICATE_NODE_ID")
    );
    assert!(
        res_bad
            .diagnostics
            .iter()
            .any(|d| d.code == "WF_DUPLICATE_EDGE_ID")
    );
    assert!(
        res_bad
            .diagnostics
            .iter()
            .any(|d| d.code == "WF_DANGLING_EDGE")
    );

    // Variable memory limit > 65,536 bytes
    let big_val = "x".repeat(70_000);
    let (_, res_mem) = validate_workflow_json(
        &json!({
            "schemaVersion": 1,
            "id": "wf_varmem",
            "variables": [{ "name": "big", "type": "string", "defaultValue": big_val }],
            "nodes": [],
            "edges": []
        })
        .to_string(),
    );
    assert!(!res_mem.valid);
    assert!(
        res_mem
            .diagnostics
            .iter()
            .any(|d| d.code == "WF_VARIABLE_MEMORY_LIMIT")
    );
}

#[test]
fn truncates_traces_beyond_500_and_supports_concurrent_simulations() {
    let (doc, res) = validate_workflow_json(
        &json!({
            "schemaVersion": 1,
            "id": "wf_trunc",
            "nodes": [{ "id": "l1", "type": "loop", "config": { "maxIterations": 600 } }],
            "edges": []
        })
        .to_string(),
    );
    assert!(res.valid);
    let doc = doc.unwrap();
    let sim = simulate_workflow(
        &doc,
        &SimulationContext::default(),
        MAX_INTERPRETER_STEPS,
        &AtomicBool::new(false),
    );
    assert_eq!(sim.status, "completed");
    assert_eq!(sim.steps_executed, 600);
    assert_eq!(sim.traces.len(), 500);
    assert!(sim.truncated);

    // Concurrent simulation threads with independent cancellation
    let handles: Vec<_> = (0..4)
        .map(|i| {
            let d = doc.clone();
            std::thread::spawn(move || {
                let cancel = AtomicBool::new(i == 0);
                simulate_workflow(&d, &SimulationContext::default(), 100, &cancel)
            })
        })
        .collect();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(results[0].status, "cancelled");
    assert_eq!(results[1].status, "stepLimitReached");
}
