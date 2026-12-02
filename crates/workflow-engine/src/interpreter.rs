use crate::validator::{
    MAX_INTERPRETER_STEPS, MAX_LOOP_ITERATIONS, WorkflowDocument, WorkflowNode, validate_workflow,
};
use macrovix_protocol::visual::{
    SimulationNodeTrace, ValidationDiagnostic, WorkflowNodeKind, WorkflowSimulateResult,
};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_TRACE_ENTRIES: usize = 500;
const MAX_SUMMARY_LEN: usize = 256;

#[derive(Debug, Clone)]
pub struct SimulationContext {
    pub active_document_name: String,
    pub selected_shape_count: u32,
    pub mock_fail_node_id: Option<String>,
}

impl Default for SimulationContext {
    fn default() -> Self {
        Self {
            active_document_name: "MockDocument1.cdr".to_string(),
            selected_shape_count: 1,
            mock_fail_node_id: None,
        }
    }
}

fn node_kind_str(kind: WorkflowNodeKind) -> &'static str {
    match kind {
        WorkflowNodeKind::Trigger => "trigger",
        WorkflowNodeKind::Document => "document",
        WorkflowNodeKind::Selection => "selection",
        WorkflowNodeKind::Shape => "shape",
        WorkflowNodeKind::Export => "export",
        WorkflowNodeKind::Condition => "condition",
        WorkflowNodeKind::Loop => "loop",
        WorkflowNodeKind::Subworkflow => "subworkflow",
        WorkflowNodeKind::Script => "script",
    }
}

fn bound_summary(mut s: String) -> String {
    if s.len() > MAX_SUMMARY_LEN {
        s.truncate(MAX_SUMMARY_LEN - 3);
        s.push_str("...");
    }
    s
}

pub fn simulate_workflow(
    doc: &WorkflowDocument,
    ctx: &SimulationContext,
    max_steps: u32,
    cancel: &AtomicBool,
) -> WorkflowSimulateResult {
    let validation = validate_workflow(doc);
    if !validation.valid {
        return WorkflowSimulateResult {
            mode: "mock-simulation".to_string(),
            status: "failed".to_string(),
            steps_executed: 0,
            truncated: false,
            traces: Vec::new(),
            diagnostics: validation.diagnostics,
        };
    }

    let step_cap = max_steps.clamp(1, MAX_INTERPRETER_STEPS);
    let nodes_by_id: BTreeMap<&str, &WorkflowNode> =
        doc.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut indegree: BTreeMap<&str, usize> = nodes_by_id.keys().copied().map(|k| (k, 0)).collect();
    let mut adj: BTreeMap<&str, Vec<&str>> = nodes_by_id
        .keys()
        .copied()
        .map(|k| (k, Vec::new()))
        .collect();

    for edge in &doc.edges {
        if let Some(list) = adj.get_mut(edge.from.as_str()) {
            list.push(edge.to.as_str());
        }
        if let Some(deg) = indegree.get_mut(edge.to.as_str()) {
            *deg += 1;
        }
    }

    let mut queue: VecDeque<&str> = indegree
        .iter()
        .filter_map(|(&id, &deg)| (deg == 0).then_some(id))
        .collect();
    let mut order = Vec::with_capacity(nodes_by_id.len());
    while let Some(u) = queue.pop_front() {
        order.push(u);
        if let Some(neighbors) = adj.get(u) {
            for &v in neighbors {
                if let Some(deg) = indegree.get_mut(v) {
                    *deg -= 1;
                    if *deg == 0 {
                        queue.push_back(v);
                    }
                }
            }
        }
    }

    let mut steps_executed = 0u32;
    let mut traces = Vec::new();
    let mut truncated = false;
    let mut diagnostics = validation.diagnostics;

    for node_id in order {
        let Some(node) = nodes_by_id.get(node_id).copied() else {
            continue;
        };
        let repeat_count = if node.node_type == WorkflowNodeKind::Loop {
            node.config
                .get("maxIterations")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .min(MAX_LOOP_ITERATIONS)
        } else {
            1
        };

        for iter in 0..repeat_count {
            if cancel.load(Ordering::Acquire) {
                return WorkflowSimulateResult {
                    mode: "mock-simulation".to_string(),
                    status: "cancelled".to_string(),
                    steps_executed,
                    truncated,
                    traces,
                    diagnostics,
                };
            }
            if steps_executed >= step_cap {
                return WorkflowSimulateResult {
                    mode: "mock-simulation".to_string(),
                    status: "stepLimitReached".to_string(),
                    steps_executed,
                    truncated,
                    traces,
                    diagnostics,
                };
            }
            steps_executed += 1;

            if node.node_type == WorkflowNodeKind::Script {
                if traces.len() < MAX_TRACE_ENTRIES {
                    traces.push(SimulationNodeTrace {
                        step: steps_executed,
                        node_id: node.id.clone(),
                        node_type: node_kind_str(node.node_type).to_string(),
                        outcome: "unsupported".to_string(),
                        input_summary: "script".to_string(),
                        output_summary: "disabled in offline simulation".to_string(),
                    });
                } else {
                    truncated = true;
                }
                diagnostics.push(ValidationDiagnostic {
                    code: "SIM_SCRIPT_UNSUPPORTED".to_string(),
                    severity: "error".to_string(),
                    target_id: node.id.clone(),
                    message: "Script node cannot execute in offline simulation.".to_string(),
                });
                return WorkflowSimulateResult {
                    mode: "mock-simulation".to_string(),
                    status: "unsupported".to_string(),
                    steps_executed,
                    truncated,
                    traces,
                    diagnostics,
                };
            }

            if ctx.mock_fail_node_id.as_deref() == Some(node.id.as_str()) {
                if traces.len() < MAX_TRACE_ENTRIES {
                    traces.push(SimulationNodeTrace {
                        step: steps_executed,
                        node_id: node.id.clone(),
                        node_type: node_kind_str(node.node_type).to_string(),
                        outcome: "failed".to_string(),
                        input_summary: "mock-input".to_string(),
                        output_summary: "simulated failure (no automatic retry)".to_string(),
                    });
                } else {
                    truncated = true;
                }
                return WorkflowSimulateResult {
                    mode: "mock-simulation".to_string(),
                    status: "failed".to_string(),
                    steps_executed,
                    truncated,
                    traces,
                    diagnostics,
                };
            }

            let (in_sum, out_sum) = match node.node_type {
                WorkflowNodeKind::Trigger => ("manual".to_string(), "triggered".to_string()),
                WorkflowNodeKind::Document => (
                    "active".to_string(),
                    format!("mock-doc:{}", ctx.active_document_name),
                ),
                WorkflowNodeKind::Selection => (
                    "active-doc".to_string(),
                    format!("selected:{}", ctx.selected_shape_count),
                ),
                WorkflowNodeKind::Shape => ("selection".to_string(), "mock-shape-ok".to_string()),
                WorkflowNodeKind::Export => ("target".to_string(), "mock-export-ok".to_string()),
                WorkflowNodeKind::Condition => ("eval".to_string(), "branch:true".to_string()),
                WorkflowNodeKind::Loop => (
                    format!("iter:{}/{}", iter + 1, repeat_count),
                    "loop-step-ok".to_string(),
                ),
                WorkflowNodeKind::Subworkflow => {
                    ("subworkflow".to_string(), "mock-sub-ok".to_string())
                }
                WorkflowNodeKind::Script => unreachable!(),
            };

            if traces.len() < MAX_TRACE_ENTRIES {
                traces.push(SimulationNodeTrace {
                    step: steps_executed,
                    node_id: node.id.clone(),
                    node_type: node_kind_str(node.node_type).to_string(),
                    outcome: "ok".to_string(),
                    input_summary: bound_summary(in_sum),
                    output_summary: bound_summary(out_sum),
                });
            } else {
                truncated = true;
            }
        }
    }

    WorkflowSimulateResult {
        mode: "mock-simulation".to_string(),
        status: "completed".to_string(),
        steps_executed,
        truncated,
        traces,
        diagnostics,
    }
}
