use crate::validator::{WorkflowDocument, WorkflowEdge, WorkflowNode, WorkflowPosition};
use macrovix_protocol::visual::{RecordedAction, RecordingProvenance, WorkflowNodeKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedActionInput {
    pub id: String,
    pub action_type: String,
    pub target_kind: String,
    pub parameters: BTreeMap<String, Value>,
    pub provenance: RecordingProvenance,
}

fn provenance_str(p: RecordingProvenance) -> String {
    match p {
        RecordingProvenance::Mock => "mock".to_string(),
        RecordingProvenance::Native => "native".to_string(),
    }
}

fn map_action_node(action_type: &str) -> Option<(WorkflowNodeKind, &'static str)> {
    match action_type {
        "document.inspectActive" => Some((WorkflowNodeKind::Document, "Inspect Active Document")),
        "selection.selectAll" => Some((WorkflowNodeKind::Selection, "Select All")),
        "shape.createRectangle" => Some((WorkflowNodeKind::Shape, "Create Rectangle")),
        "export.pdf" => Some((WorkflowNodeKind::Export, "Export PDF")),
        _ => None,
    }
}

pub fn normalize_recorded_actions(
    workflow_id: &str,
    workflow_name: &str,
    actions: &[RecordedActionInput],
) -> (WorkflowDocument, Vec<RecordedAction>) {
    let mut nodes = vec![WorkflowNode {
        id: "n_trigger".to_string(),
        node_type: WorkflowNodeKind::Trigger,
        label: Some("Recorded Start".to_string()),
        position: Some(WorkflowPosition { x: 40.0, y: 80.0 }),
        config: BTreeMap::from([(
            "triggerKind".to_string(),
            Value::String("recorded".to_string()),
        )]),
    }];
    let mut edges = Vec::new();
    let mut records = Vec::with_capacity(actions.len());
    let mut prev_id = "n_trigger".to_string();

    for (idx, action) in actions.iter().enumerate() {
        if let Some((node_type, label)) = map_action_node(&action.action_type) {
            let node_id = format!("n_rec_{}", idx + 1);
            let mut config = action.parameters.clone();
            config.insert(
                "action".to_string(),
                Value::String(action.action_type.clone()),
            );
            nodes.push(WorkflowNode {
                id: node_id.clone(),
                node_type,
                label: Some(label.to_string()),
                position: Some(WorkflowPosition {
                    x: 260.0 + (idx as f64) * 220.0,
                    y: 80.0,
                }),
                config,
            });
            edges.push(WorkflowEdge {
                id: Some(format!("e_rec_{}", idx + 1)),
                from: prev_id,
                from_port: "out".to_string(),
                to: node_id.clone(),
                to_port: "in".to_string(),
            });
            prev_id = node_id;
            records.push(RecordedAction {
                id: action.id.clone(),
                action_type: action.action_type.clone(),
                target_kind: action.target_kind.clone(),
                summary: format!("{label} ({})", action.target_kind),
                provenance: provenance_str(action.provenance),
                status: "supported".to_string(),
            });
        } else {
            records.push(RecordedAction {
                id: action.id.clone(),
                action_type: action.action_type.clone(),
                target_kind: action.target_kind.clone(),
                summary: format!("Unsupported action: {}", action.action_type),
                provenance: provenance_str(action.provenance),
                status: "unsupported".to_string(),
            });
        }
    }

    let doc = WorkflowDocument {
        schema_version: 1,
        id: workflow_id.to_string(),
        name: Some(workflow_name.to_string()),
        variables: Vec::new(),
        nodes,
        edges,
    };
    (doc, records)
}
