use macrovix_protocol::visual::{
    ValidationDiagnostic, WorkflowNodeKind, WorkflowPortType, WorkflowValidateResult,
    WorkflowVariableType,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const MAX_WORKFLOW_BYTES: usize = 1_048_576;
pub const MAX_NODES: usize = 256;
pub const MAX_EDGES: usize = 512;
pub const MAX_VARIABLES: usize = 128;
pub const MAX_VARIABLE_BYTES: usize = 65_536;
pub const MAX_LOOP_ITERATIONS: u64 = 1_000;
pub const MAX_SUBWORKFLOW_DEPTH: usize = 8;
pub const MAX_INTERPRETER_STEPS: u32 = 10_000;
const MAX_STRING_LEN: usize = 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowDocument {
    pub schema_version: u32,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<WorkflowVariable>,
    pub nodes: Vec<WorkflowNode>,
    pub edges: Vec<WorkflowEdge>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowVariable {
    pub name: String,
    #[serde(rename = "type")]
    pub var_type: WorkflowVariableType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowPosition {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowNode {
    pub id: String,
    #[serde(rename = "type")]
    pub node_type: WorkflowNodeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<WorkflowPosition>,
    pub config: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowEdge {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub from: String,
    pub from_port: String,
    pub to: String,
    pub to_port: String,
}

fn diag(
    code: &str,
    severity: &str,
    target_id: &str,
    message: impl Into<String>,
) -> ValidationDiagnostic {
    let mut msg = message.into();
    if msg.len() > 512 {
        msg.truncate(509);
        msg.push_str("...");
    }
    ValidationDiagnostic {
        code: code.to_string(),
        severity: severity.to_string(),
        target_id: target_id.to_string(),
        message: msg,
    }
}

fn output_port_type(node_type: WorkflowNodeKind, port: &str) -> Option<WorkflowPortType> {
    match (node_type, port) {
        (_, "out") | (WorkflowNodeKind::Condition, "true" | "false") => {
            Some(WorkflowPortType::Flow)
        }
        (WorkflowNodeKind::Loop, "body" | "done") => Some(WorkflowPortType::Flow),
        (WorkflowNodeKind::Document, "document") => Some(WorkflowPortType::DocumentRef),
        (WorkflowNodeKind::Selection, "selection") => Some(WorkflowPortType::SelectionRef),
        (WorkflowNodeKind::Shape, "shape") => Some(WorkflowPortType::ShapeRef),
        _ => None,
    }
}

fn input_port_type(node_type: WorkflowNodeKind, port: &str) -> Option<WorkflowPortType> {
    match (node_type, port) {
        (WorkflowNodeKind::Trigger, _) => None,
        (_, "in") => Some(WorkflowPortType::Flow),
        (WorkflowNodeKind::Selection | WorkflowNodeKind::Export, "document") => {
            Some(WorkflowPortType::DocumentRef)
        }
        (WorkflowNodeKind::Shape, "selection") => Some(WorkflowPortType::SelectionRef),
        (WorkflowNodeKind::Export, "shape") => Some(WorkflowPortType::ShapeRef),
        _ => None,
    }
}

fn ports_compatible(from: WorkflowPortType, to: WorkflowPortType) -> bool {
    from == to || from == WorkflowPortType::Any || to == WorkflowPortType::Any
}

pub fn validate_workflow_json(content: &str) -> (Option<WorkflowDocument>, WorkflowValidateResult) {
    if content.len() > MAX_WORKFLOW_BYTES {
        return (
            None,
            WorkflowValidateResult {
                valid: false,
                schema_version: 0,
                node_count: 0,
                edge_count: 0,
                diagnostics: vec![diag(
                    "WF_SIZE_LIMIT",
                    "error",
                    "",
                    "Workflow document exceeds 1 MiB limit.",
                )],
            },
        );
    }

    let doc: WorkflowDocument = match serde_json::from_str(content) {
        Ok(d) => d,
        Err(err) => {
            return (
                None,
                WorkflowValidateResult {
                    valid: false,
                    schema_version: 0,
                    node_count: 0,
                    edge_count: 0,
                    diagnostics: vec![diag(
                        "WF_MALFORMED_JSON",
                        "error",
                        "",
                        format!("Malformed workflow JSON: {err}"),
                    )],
                },
            );
        }
    };

    let result = validate_workflow(&doc);
    if result.valid {
        (Some(doc), result)
    } else {
        (None, result)
    }
}

pub fn validate_workflow(doc: &WorkflowDocument) -> WorkflowValidateResult {
    let mut diagnostics = Vec::new();
    let node_count = doc.nodes.len().min(MAX_NODES) as u32;
    let edge_count = doc.edges.len().min(MAX_EDGES) as u32;

    if doc.schema_version != 1 {
        diagnostics.push(diag(
            "WF_UNSUPPORTED_VERSION",
            "error",
            &doc.id,
            format!("Unsupported workflow schemaVersion: {}", doc.schema_version),
        ));
    }
    if doc.id.trim().is_empty() || doc.id.len() > 64 {
        diagnostics.push(diag(
            "WF_INVALID_ID",
            "error",
            "",
            "Workflow id must be 1..64 characters.",
        ));
    }
    if doc.variables.len() > MAX_VARIABLES {
        diagnostics.push(diag(
            "WF_VARIABLE_LIMIT",
            "error",
            &doc.id,
            format!("Workflow exceeds maximum of {MAX_VARIABLES} variables."),
        ));
    }
    if doc.nodes.len() > MAX_NODES {
        diagnostics.push(diag(
            "WF_NODE_LIMIT",
            "error",
            &doc.id,
            format!("Workflow exceeds maximum of {MAX_NODES} nodes."),
        ));
    }
    if doc.edges.len() > MAX_EDGES {
        diagnostics.push(diag(
            "WF_EDGE_LIMIT",
            "error",
            &doc.id,
            format!("Workflow exceeds maximum of {MAX_EDGES} edges."),
        ));
    }

    let mut var_names = BTreeSet::new();
    let mut var_bytes = 0usize;
    for var in &doc.variables {
        var_bytes += var.name.len()
            + var
                .default_value
                .as_ref()
                .map_or(0, |v| v.to_string().len());
        let lower = var.name.to_ascii_lowercase();
        if var.name.trim().is_empty() || var.name.len() > 64 {
            diagnostics.push(diag(
                "WF_INVALID_VAR_NAME",
                "error",
                &var.name,
                "Variable name must be 1..64 characters.",
            ));
        } else if !var_names.insert(lower) {
            diagnostics.push(diag(
                "WF_DUPLICATE_VAR",
                "error",
                &var.name,
                format!("Duplicate variable name '{}'.", var.name),
            ));
        }
    }
    if var_bytes > MAX_VARIABLE_BYTES {
        diagnostics.push(diag(
            "WF_VARIABLE_MEMORY_LIMIT",
            "error",
            &doc.id,
            format!("Workflow variables exceed {MAX_VARIABLE_BYTES} byte aggregate limit."),
        ));
    }

    let mut nodes_by_id = BTreeMap::new();
    for node in &doc.nodes {
        if node.id.trim().is_empty() || node.id.len() > 64 {
            diagnostics.push(diag(
                "WF_INVALID_NODE_ID",
                "error",
                &node.id,
                "Node id must be 1..64 characters.",
            ));
            continue;
        }
        if nodes_by_id.insert(node.id.as_str(), node).is_some() {
            diagnostics.push(diag(
                "WF_DUPLICATE_NODE_ID",
                "error",
                &node.id,
                format!("Duplicate node id '{}'.", node.id),
            ));
        }
        if let Some(pos) = &node.position
            && (!pos.x.is_finite() || !pos.y.is_finite())
        {
            diagnostics.push(diag(
                "WF_NON_FINITE_POS",
                "error",
                &node.id,
                "Node position coordinates must be finite.",
            ));
        }
        if let Some(label) = &node.label
            && label.len() > MAX_STRING_LEN
        {
            diagnostics.push(diag(
                "WF_LABEL_TOO_LONG",
                "error",
                &node.id,
                "Node label exceeds maximum length.",
            ));
        }
        match node.node_type {
            WorkflowNodeKind::Loop => {
                let iters = node.config.get("maxIterations").and_then(Value::as_u64);
                match iters {
                    Some(n) if (1..=MAX_LOOP_ITERATIONS).contains(&n) => {}
                    _ => diagnostics.push(diag(
                        "WF_INVALID_LOOP_BOUND",
                        "error",
                        &node.id,
                        format!(
                            "Loop node requires config.maxIterations in 1..={MAX_LOOP_ITERATIONS}."
                        ),
                    )),
                }
            }
            WorkflowNodeKind::Subworkflow => {
                if let Some(target) = node.config.get("workflowId").and_then(Value::as_str) {
                    if target == doc.id {
                        diagnostics.push(diag(
                            "WF_SUBWORKFLOW_SELF_CYCLE",
                            "error",
                            &node.id,
                            "Subworkflow cannot recursively reference the same workflow.",
                        ));
                    }
                } else {
                    diagnostics.push(diag(
                        "WF_SUBWORKFLOW_MISSING_TARGET",
                        "error",
                        &node.id,
                        "Subworkflow node requires config.workflowId.",
                    ));
                }
            }
            WorkflowNodeKind::Script => {
                diagnostics.push(diag(
                    "WF_SCRIPT_DISABLED_OFFLINE",
                    "warning",
                    &node.id,
                    "Script node is disabled in offline/simulation mode.",
                ));
            }
            _ => {}
        }
    }

    let mut edge_ids = BTreeSet::new();
    let mut indegree: BTreeMap<&str, usize> = nodes_by_id.keys().copied().map(|k| (k, 0)).collect();
    let mut adj: BTreeMap<&str, Vec<&str>> = nodes_by_id
        .keys()
        .copied()
        .map(|k| (k, Vec::new()))
        .collect();

    for edge in &doc.edges {
        if let Some(eid) = &edge.id
            && !edge_ids.insert(eid.as_str())
        {
            diagnostics.push(diag(
                "WF_DUPLICATE_EDGE_ID",
                "error",
                eid,
                format!("Duplicate edge id '{eid}'."),
            ));
        }
        let from_node = nodes_by_id.get(edge.from.as_str()).copied();
        let to_node = nodes_by_id.get(edge.to.as_str()).copied();
        let (Some(src), Some(dst)) = (from_node, to_node) else {
            diagnostics.push(diag(
                "WF_DANGLING_EDGE",
                "error",
                edge.id.as_deref().unwrap_or(&edge.from),
                format!(
                    "Edge references missing node '{}' -> '{}'.",
                    edge.from, edge.to
                ),
            ));
            continue;
        };
        if edge.from == edge.to {
            diagnostics.push(diag(
                "WF_SELF_EDGE",
                "error",
                &edge.from,
                "Self-loop edges are not permitted; use an explicit loop node.",
            ));
            continue;
        }
        let src_port = output_port_type(src.node_type, &edge.from_port);
        let dst_port = input_port_type(dst.node_type, &edge.to_port);
        match (src_port, dst_port) {
            (Some(sp), Some(dp)) if ports_compatible(sp, dp) => {}
            (None, _) | (_, None) => diagnostics.push(diag(
                "WF_INVALID_PORT",
                "error",
                edge.id.as_deref().unwrap_or(&edge.from),
                format!(
                    "Invalid port reference '{}.{}' -> '{}.{}'.",
                    edge.from, edge.from_port, edge.to, edge.to_port
                ),
            )),
            (Some(sp), Some(dp)) => diagnostics.push(diag(
                "WF_PORT_TYPE_MISMATCH",
                "error",
                edge.id.as_deref().unwrap_or(&edge.from),
                format!("Incompatible port types {sp:?} -> {dp:?}."),
            )),
        }
        if let Some(list) = adj.get_mut(src.id.as_str()) {
            list.push(dst.id.as_str());
        }
        if let Some(deg) = indegree.get_mut(dst.id.as_str()) {
            *deg += 1;
        }
    }

    // Kahn's algorithm to reject unrestricted graph cycles.
    let mut queue: VecDeque<&str> = indegree
        .iter()
        .filter_map(|(&id, &deg)| (deg == 0).then_some(id))
        .collect();
    let mut visited = 0usize;
    while let Some(u) = queue.pop_front() {
        visited += 1;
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
    if visited < nodes_by_id.len() {
        diagnostics.push(diag(
            "WF_CYCLE_DETECTED",
            "error",
            &doc.id,
            "Graph contains a cycle; loops are permitted only through explicit bounded loop nodes.",
        ));
    }

    let has_errors = diagnostics.iter().any(|d| d.severity == "error");
    WorkflowValidateResult {
        valid: !has_errors,
        schema_version: doc.schema_version.min(u32::from(u16::MAX)),
        node_count,
        edge_count,
        diagnostics,
    }
}
