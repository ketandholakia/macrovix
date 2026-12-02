use crate::language_index::WorkspaceIndex;
use macrovix_protocol::visual::{
    ControlKind, EventBindingResolution, FormResolveEventsResult, FormValidateResult,
    ValidationDiagnostic,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_FORM_BYTES: usize = 1_048_576;
pub const MAX_CONTROLS: usize = 256;
pub const MAX_FORM_DEPTH: usize = 8;
pub const MAX_EVENTS: usize = 256;
const MAX_PROPERTIES_PER_CONTROL: usize = 64;
const MAX_STRING_LEN: usize = 4096;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormDocument {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub title: String,
    pub width: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub events: BTreeMap<String, String>,
    pub controls: Vec<FormControl>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormControl {
    pub id: String,
    #[serde(rename = "type")]
    pub control_type: ControlKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_index: Option<u32>,
    pub bounds: ControlBounds,
    pub properties: BTreeMap<String, Value>,
    pub events: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<FormControl>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ControlBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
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

fn is_container(kind: ControlKind) -> bool {
    matches!(
        kind,
        ControlKind::GroupBox | ControlKind::Panel | ControlKind::Tabs
    )
}

fn is_deferred_control(kind: ControlKind) -> bool {
    matches!(
        kind,
        ControlKind::Slider
            | ControlKind::ProgressIndicator
            | ControlKind::Tabs
            | ControlKind::Image
    )
}

pub fn validate_form_json(content: &str) -> (Option<FormDocument>, FormValidateResult) {
    if content.len() > MAX_FORM_BYTES {
        return (
            None,
            FormValidateResult {
                valid: false,
                schema_version: 0,
                control_count: 0,
                max_depth: 0,
                diagnostics: vec![diag(
                    "FORM_SIZE_LIMIT",
                    "error",
                    "",
                    "Form document exceeds 1 MiB limit.",
                )],
            },
        );
    }

    let doc: FormDocument = match serde_json::from_str(content) {
        Ok(d) => d,
        Err(err) => {
            return (
                None,
                FormValidateResult {
                    valid: false,
                    schema_version: 0,
                    control_count: 0,
                    max_depth: 0,
                    diagnostics: vec![diag(
                        "FORM_MALFORMED_JSON",
                        "error",
                        "",
                        format!("Malformed form JSON: {err}"),
                    )],
                },
            );
        }
    };

    let result = validate_form(&doc);
    if result.valid {
        (Some(doc), result)
    } else {
        (None, result)
    }
}

pub fn validate_form(doc: &FormDocument) -> FormValidateResult {
    let mut diagnostics = Vec::new();
    if doc.schema_version != 1 {
        diagnostics.push(diag(
            "FORM_UNSUPPORTED_VERSION",
            "error",
            &doc.id,
            format!("Unsupported form schemaVersion: {}", doc.schema_version),
        ));
    }
    if doc.id.trim().is_empty() || doc.id.len() > 64 {
        diagnostics.push(diag(
            "FORM_INVALID_ID",
            "error",
            "",
            "Form id must be 1..64 characters.",
        ));
    }
    if doc.name.trim().is_empty() || doc.name.len() > 64 {
        diagnostics.push(diag(
            "FORM_INVALID_NAME",
            "error",
            &doc.id,
            "Form name must be 1..64 characters.",
        ));
    }
    if doc.title.trim().is_empty() || doc.title.len() > 128 {
        diagnostics.push(diag(
            "FORM_INVALID_TITLE",
            "error",
            &doc.id,
            "Form title must be 1..128 characters.",
        ));
    }
    if !doc.width.is_finite() || doc.width <= 0.0 || !doc.height.is_finite() || doc.height <= 0.0 {
        diagnostics.push(diag(
            "FORM_INVALID_DIMENSIONS",
            "error",
            &doc.id,
            "Form width and height must be finite positive numbers.",
        ));
    }

    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut control_count = 0usize;
    let mut max_depth = 0usize;
    let mut event_count = doc.events.len();

    struct WalkCtx<'a> {
        ids: &'a mut BTreeSet<String>,
        names: &'a mut BTreeSet<String>,
        control_count: &'a mut usize,
        max_depth: &'a mut usize,
        event_count: &'a mut usize,
        diagnostics: &'a mut Vec<ValidationDiagnostic>,
    }

    fn walk(ctrl: &FormControl, depth: usize, ctx: &mut WalkCtx<'_>) {
        *ctx.control_count += 1;
        if *ctx.control_count > MAX_CONTROLS {
            if *ctx.control_count == MAX_CONTROLS + 1 {
                ctx.diagnostics.push(diag(
                    "FORM_CONTROL_LIMIT",
                    "error",
                    &ctrl.id,
                    format!("Form exceeds maximum of {MAX_CONTROLS} controls."),
                ));
            }
            return;
        }
        *ctx.max_depth = (*ctx.max_depth).max(depth);
        if depth > MAX_FORM_DEPTH {
            ctx.diagnostics.push(diag(
                "FORM_DEPTH_LIMIT",
                "error",
                &ctrl.id,
                format!("Control nesting depth exceeds maximum of {MAX_FORM_DEPTH}."),
            ));
            return;
        }
        if ctrl.id.trim().is_empty() || ctrl.id.len() > 64 {
            ctx.diagnostics.push(diag(
                "FORM_INVALID_CONTROL_ID",
                "error",
                &ctrl.id,
                "Control id must be 1..64 characters.",
            ));
        } else if !ctx.ids.insert(ctrl.id.clone()) {
            ctx.diagnostics.push(diag(
                "FORM_DUPLICATE_CONTROL_ID",
                "error",
                &ctrl.id,
                format!("Duplicate control id '{}'.", ctrl.id),
            ));
        }
        let lower_name = ctrl.name.to_ascii_lowercase();
        if ctrl.name.trim().is_empty() || ctrl.name.len() > 64 {
            ctx.diagnostics.push(diag(
                "FORM_INVALID_CONTROL_NAME",
                "error",
                &ctrl.id,
                "Control name must be 1..64 characters.",
            ));
        } else if !ctx.names.insert(lower_name) {
            ctx.diagnostics.push(diag(
                "FORM_DUPLICATE_CONTROL_NAME",
                "error",
                &ctrl.id,
                format!("Duplicate control name '{}'.", ctrl.name),
            ));
        }
        if !ctrl.bounds.x.is_finite()
            || !ctrl.bounds.y.is_finite()
            || !ctrl.bounds.width.is_finite()
            || !ctrl.bounds.height.is_finite()
            || ctrl.bounds.width <= 0.0
            || ctrl.bounds.height <= 0.0
        {
            ctx.diagnostics.push(diag(
                "FORM_INVALID_BOUNDS",
                "error",
                &ctrl.id,
                "Control bounds must have finite coordinates and positive width/height.",
            ));
        }
        if ctrl.properties.len() > MAX_PROPERTIES_PER_CONTROL {
            ctx.diagnostics.push(diag(
                "FORM_PROPERTY_LIMIT",
                "error",
                &ctrl.id,
                "Control exceeds maximum property count.",
            ));
        }
        for (k, v) in &ctrl.properties {
            if k.len() > 64 || matches!(v, Value::String(s) if s.len() > MAX_STRING_LEN) {
                ctx.diagnostics.push(diag(
                    "FORM_PROPERTY_STRING_LIMIT",
                    "error",
                    &ctrl.id,
                    format!("Property '{k}' exceeds string length limit."),
                ));
            }
        }
        if is_deferred_control(ctrl.control_type) {
            ctx.diagnostics.push(diag(
                "FORM_CONTROL_UNSUPPORTED",
                "warning",
                &ctrl.id,
                format!(
                    "Control type '{:?}' is deferred in Milestone 1 preview.",
                    ctrl.control_type
                ),
            ));
        }
        *ctx.event_count += ctrl.events.len();
        if *ctx.event_count > MAX_EVENTS {
            ctx.diagnostics.push(diag(
                "FORM_EVENT_LIMIT",
                "error",
                &ctrl.id,
                format!("Form exceeds maximum of {MAX_EVENTS} event bindings."),
            ));
        }
        if !ctrl.children.is_empty() && !is_container(ctrl.control_type) {
            ctx.diagnostics.push(diag(
                "FORM_INVALID_CHILDREN",
                "error",
                &ctrl.id,
                "Only container controls (groupBox, panel) may have children.",
            ));
        }
        for child in &ctrl.children {
            walk(child, depth + 1, ctx);
        }
    }

    let mut ctx = WalkCtx {
        ids: &mut ids,
        names: &mut names,
        control_count: &mut control_count,
        max_depth: &mut max_depth,
        event_count: &mut event_count,
        diagnostics: &mut diagnostics,
    };
    for ctrl in &doc.controls {
        walk(ctrl, 1, &mut ctx);
    }

    let has_errors = diagnostics.iter().any(|d| d.severity == "error");
    FormValidateResult {
        valid: !has_errors,
        schema_version: doc.schema_version.min(u32::from(u16::MAX)),
        control_count: control_count.min(MAX_CONTROLS) as u32,
        max_depth: max_depth.min(64) as u32,
        diagnostics,
    }
}

/// Statically resolves typed form event bindings against the Phase 3 `WorkspaceIndex`.
/// Never modifies VBA source and never executes VBA or native COM.
pub fn resolve_form_events(
    doc: &FormDocument,
    index: Option<&WorkspaceIndex>,
    index_generation: u32,
) -> FormResolveEventsResult {
    let mut bindings = Vec::new();

    fn resolve_one(
        control_id: &str,
        event_name: &str,
        handler_ref: &str,
        index: Option<&WorkspaceIndex>,
    ) -> EventBindingResolution {
        if let Some(target) = handler_ref.strip_prefix("vba:") {
            let proc_name = target.rsplit('.').next().unwrap_or(target).trim();
            if proc_name.is_empty() {
                return EventBindingResolution {
                    control_id: control_id.to_string(),
                    event_name: event_name.to_string(),
                    handler_ref: handler_ref.to_string(),
                    status: "missing".to_string(),
                    candidate_count: 0,
                    detail: "Empty VBA procedure reference.".to_string(),
                };
            }
            let Some(idx) = index else {
                return EventBindingResolution {
                    control_id: control_id.to_string(),
                    event_name: event_name.to_string(),
                    handler_ref: handler_ref.to_string(),
                    status: "missing".to_string(),
                    candidate_count: 0,
                    detail: "Workspace index unavailable.".to_string(),
                };
            };
            let matches: Vec<_> = idx
                .lookup(proc_name)
                .into_iter()
                .filter(|m| {
                    if let Some((module_part, _)) = target.split_once('.') {
                        m.module_name.eq_ignore_ascii_case(module_part.trim())
                    } else {
                        true
                    }
                })
                .collect();
            match matches.len() {
                0 => EventBindingResolution {
                    control_id: control_id.to_string(),
                    event_name: event_name.to_string(),
                    handler_ref: handler_ref.to_string(),
                    status: "missing".to_string(),
                    candidate_count: 0,
                    detail: format!("No indexed VBA symbol matches '{target}'."),
                },
                1 => EventBindingResolution {
                    control_id: control_id.to_string(),
                    event_name: event_name.to_string(),
                    handler_ref: handler_ref.to_string(),
                    status: "resolved".to_string(),
                    candidate_count: 1,
                    detail: format!(
                        "Static symbol '{}' in {}.",
                        matches[0].name, matches[0].relative_path
                    ),
                },
                n => EventBindingResolution {
                    control_id: control_id.to_string(),
                    event_name: event_name.to_string(),
                    handler_ref: handler_ref.to_string(),
                    status: "ambiguous".to_string(),
                    candidate_count: n.min(256) as u32,
                    detail: format!("Multiple ({n}) VBA symbols match '{target}'."),
                },
            }
        } else if handler_ref.starts_with("workflow:") {
            EventBindingResolution {
                control_id: control_id.to_string(),
                event_name: event_name.to_string(),
                handler_ref: handler_ref.to_string(),
                status: "resolved".to_string(),
                candidate_count: 1,
                detail: "Declarative workflow reference (mock-simulation target).".to_string(),
            }
        } else {
            EventBindingResolution {
                control_id: control_id.to_string(),
                event_name: event_name.to_string(),
                handler_ref: handler_ref.to_string(),
                status: "unsupported".to_string(),
                candidate_count: 0,
                detail: "Unsupported handler prefix; expected 'vba:' or 'workflow:'.".to_string(),
            }
        }
    }

    fn walk_controls(
        controls: &[FormControl],
        index: Option<&WorkspaceIndex>,
        bindings: &mut Vec<EventBindingResolution>,
    ) {
        for ctrl in controls {
            for (ev, href) in &ctrl.events {
                bindings.push(resolve_one(&ctrl.id, ev, href, index));
            }
            walk_controls(&ctrl.children, index, bindings);
        }
    }

    for (ev, href) in &doc.events {
        bindings.push(resolve_one(&doc.id, ev, href, index));
    }
    walk_controls(&doc.controls, index, &mut bindings);

    FormResolveEventsResult {
        index_generation,
        bindings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language_index::DocumentProvenance;
    use serde_json::json;

    #[test]
    fn validates_valid_form_and_rejects_malformed_and_oversized() {
        let valid = json!({
            "schemaVersion": 1,
            "id": "f1",
            "name": "MainForm",
            "title": "Main",
            "width": 400,
            "height": 300,
            "controls": [
                {
                    "id": "p1",
                    "type": "panel",
                    "name": "pnlMain",
                    "tabIndex": 0,
                    "bounds": { "x": 0, "y": 0, "width": 200, "height": 200 },
                    "properties": {},
                    "events": {},
                    "children": [
                        {
                            "id": "b1",
                            "type": "button",
                            "name": "btnOk",
                            "bounds": { "x": 10, "y": 10, "width": 80, "height": 28 },
                            "properties": { "text": "OK" },
                            "events": { "onClick": "vba:Main.OnOk" }
                        }
                    ]
                }
            ]
        })
        .to_string();
        let (doc, res) = validate_form_json(&valid);
        assert!(res.valid, "{:?}", res.diagnostics);
        assert_eq!(res.control_count, 2);
        assert_eq!(res.max_depth, 2);
        assert!(doc.is_some());

        let (_, res_huge) = validate_form_json(&" ".repeat(MAX_FORM_BYTES + 1));
        assert!(!res_huge.valid);
        assert!(
            res_huge
                .diagnostics
                .iter()
                .any(|d| d.code == "FORM_SIZE_LIMIT")
        );

        // Non-container children rejected
        let bad_child = json!({
            "schemaVersion": 1,
            "id": "f2",
            "name": "Bad",
            "title": "Bad",
            "width": 100,
            "height": 100,
            "controls": [{
                "id": "b1",
                "type": "button",
                "name": "btn1",
                "bounds": { "x": 0, "y": 0, "width": 50, "height": 20 },
                "properties": {},
                "events": {},
                "children": [{
                    "id": "l1",
                    "type": "label",
                    "name": "lbl1",
                    "bounds": { "x": 0, "y": 0, "width": 20, "height": 10 },
                    "properties": {},
                    "events": {}
                }]
            }]
        })
        .to_string();
        let (_, res_child) = validate_form_json(&bad_child);
        assert!(!res_child.valid);
        assert!(
            res_child
                .diagnostics
                .iter()
                .any(|d| d.code == "FORM_INVALID_CHILDREN")
        );
    }

    #[test]
    fn resolves_static_vba_event_bindings_without_execution() {
        let mut idx = WorkspaceIndex::new("proj_1").unwrap();
        idx.update_document(
            "src/Main.bas",
            "Attribute VB_Name = \"Main\"\nPublic Sub OnOk()\nEnd Sub\n",
            DocumentProvenance::Buffer { buffer_version: 1 },
        )
        .unwrap();

        let (doc, _) = validate_form_json(
            &json!({
                "schemaVersion": 1,
                "id": "f1",
                "name": "F",
                "title": "F",
                "width": 300,
                "height": 200,
                "controls": [
                    {
                        "id": "b1",
                        "type": "button",
                        "name": "btnOk",
                        "bounds": { "x": 10, "y": 10, "width": 80, "height": 24 },
                        "properties": {},
                        "events": { "onClick": "vba:Main.OnOk" }
                    },
                    {
                        "id": "b2",
                        "type": "button",
                        "name": "btnMissing",
                        "bounds": { "x": 10, "y": 40, "width": 80, "height": 24 },
                        "properties": {},
                        "events": { "onClick": "vba:Main.MissingSub" }
                    },
                    {
                        "id": "b3",
                        "type": "button",
                        "name": "btnBad",
                        "bounds": { "x": 10, "y": 70, "width": 80, "height": 24 },
                        "properties": {},
                        "events": { "onClick": "eval:alert(1)" }
                    }
                ]
            })
            .to_string(),
        );
        let res = resolve_form_events(&doc.unwrap(), Some(&idx), idx.generation() as u32);
        assert_eq!(res.bindings.len(), 3);
        assert_eq!(res.bindings[0].status, "resolved".to_string());
        assert_eq!(res.bindings[1].status, "missing".to_string());
        assert_eq!(res.bindings[2].status, "unsupported".to_string());
    }

    #[test]
    fn supports_all_11_core_controls_flags_deferred_and_rejects_depth_and_duplicates() {
        let core_kinds = [
            "label",
            "textInput",
            "multilineInput",
            "button",
            "checkbox",
            "radioButton",
            "comboBox",
            "listBox",
            "numericInput",
            "groupBox",
            "panel",
        ];
        let controls: Vec<Value> = core_kinds
            .iter()
            .enumerate()
            .map(|(i, k)| {
                json!({
                    "id": format!("c{i}"),
                    "type": k,
                    "name": format!("ctrl{i}"),
                    "bounds": { "x": 10, "y": (i * 30) as f64, "width": 100, "height": 24 },
                    "properties": { "text": "<script>alert(1)</script>" },
                    "events": {}
                })
            })
            .collect();
        let (doc, res) = validate_form_json(
            &json!({
                "schemaVersion": 1,
                "id": "f_all",
                "name": "AllCore",
                "title": "All Core",
                "width": 500,
                "height": 500,
                "controls": controls
            })
            .to_string(),
        );
        assert!(res.valid, "{:?}", res.diagnostics);
        assert!(res.diagnostics.is_empty());
        assert_eq!(res.control_count, 11);
        assert!(doc.is_some());

        let (_, res_def) = validate_form_json(
            &json!({
                "schemaVersion": 1,
                "id": "f_def",
                "name": "Def",
                "title": "Def",
                "width": 300,
                "height": 200,
                "controls": [{
                    "id": "img1",
                    "type": "image",
                    "name": "imgLogo",
                    "bounds": { "x": 0, "y": 0, "width": 50, "height": 50 },
                    "properties": {},
                    "events": {}
                }]
            })
            .to_string(),
        );
        assert!(res_def.valid);
        assert!(
            res_def
                .diagnostics
                .iter()
                .any(|d| d.code == "FORM_CONTROL_UNSUPPORTED")
        );

        let (_, res_dup) = validate_form_json(
            &json!({
                "schemaVersion": 1,
                "id": "f_dup",
                "name": "Dup",
                "title": "Dup",
                "width": 300,
                "height": 200,
                "controls": [
                    { "id": "c1", "type": "label", "name": "LblA", "bounds": { "x": 0, "y": 0, "width": 20, "height": 10 }, "properties": {}, "events": {} },
                    { "id": "c1", "type": "label", "name": "lbla", "bounds": { "x": 0, "y": 20, "width": 20, "height": 10 }, "properties": {}, "events": {} }
                ]
            })
            .to_string(),
        );
        assert!(!res_dup.valid);
        assert!(
            res_dup
                .diagnostics
                .iter()
                .any(|d| d.code == "FORM_DUPLICATE_CONTROL_ID")
        );
        assert!(
            res_dup
                .diagnostics
                .iter()
                .any(|d| d.code == "FORM_DUPLICATE_CONTROL_NAME")
        );

        let mut nested = json!({
            "id": "c9", "type": "label", "name": "c9",
            "bounds": { "x": 0, "y": 0, "width": 10, "height": 10 },
            "properties": {}, "events": {}
        });
        for d in (1..=8).rev() {
            nested = json!({
                "id": format!("p{d}"), "type": "panel", "name": format!("p{d}"),
                "bounds": { "x": 0, "y": 0, "width": 100, "height": 100 },
                "properties": {}, "events": {},
                "children": [nested]
            });
        }
        let (_, res_depth) = validate_form_json(
            &json!({
                "schemaVersion": 1, "id": "f_deep", "name": "Deep", "title": "Deep",
                "width": 300, "height": 200, "controls": [nested]
            })
            .to_string(),
        );
        assert!(!res_depth.valid);
        assert!(
            res_depth
                .diagnostics
                .iter()
                .any(|d| d.code == "FORM_DEPTH_LIMIT")
        );
    }

    #[test]
    fn resolves_ambiguous_handlers_and_persists_forms_via_project_service() {
        let mut idx = WorkspaceIndex::new("proj_1").unwrap();
        idx.update_document(
            "src/ModA.bas",
            "Public Sub SharedProc()\nEnd Sub\n",
            DocumentProvenance::Buffer { buffer_version: 1 },
        )
        .unwrap();
        idx.update_document(
            "src/ModB.bas",
            "Public Sub SharedProc()\nEnd Sub\n",
            DocumentProvenance::Buffer { buffer_version: 1 },
        )
        .unwrap();

        let (doc, _) = validate_form_json(
            &json!({
                "schemaVersion": 1,
                "id": "f_amb",
                "name": "Amb",
                "title": "Amb",
                "width": 300,
                "height": 200,
                "controls": [{
                    "id": "b1", "type": "button", "name": "btn1",
                    "bounds": { "x": 0, "y": 0, "width": 80, "height": 24 },
                    "properties": {}, "events": { "onClick": "vba:SharedProc" }
                }]
            })
            .to_string(),
        );
        let res = resolve_form_events(&doc.unwrap(), Some(&idx), idx.generation() as u32);
        assert_eq!(res.bindings[0].status, "ambiguous");
        assert_eq!(res.bindings[0].candidate_count, 2);

        let root = std::env::temp_dir().join(format!("mvx-form-persist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let proj_dir = root.join("VisualProj");
        std::fs::create_dir_all(proj_dir.join("forms")).unwrap();
        let svc = crate::ProjectService::new(proj_dir.clone());
        let _ = svc
            .create_project(&macrovix_protocol::CreateProjectRequest {
                name: "VisualProj".to_string(),
                template: "blank-vba".to_string(),
                source_dir: None,
            })
            .unwrap();
        let rel = "forms/main.form.json".to_string();
        let zero_rev = "mvxrev-0000000000000000000000000000000000000000000000000000000000000000";
        let form_bytes = b"{\"schemaVersion\":1,\"id\":\"f1\",\"name\":\"F1\",\"title\":\"F1\",\"width\":300,\"height\":200,\"controls\":[]}";
        let saved_rev = svc.save_document(&rel, form_bytes, zero_rev).unwrap();
        let (read_bytes, _meta) = svc.read_document(&rel).unwrap();
        assert_eq!(crate::revision_token_from_bytes(&read_bytes), saved_rev);
        assert_eq!(read_bytes, form_bytes);
        let conflict = svc.save_document(&rel, b"{}", zero_rev);
        assert!(matches!(conflict, Err(crate::ProjectError::Conflict)));
        let traversal = svc.read_document(&"../escape.form.json".to_string());
        assert!(matches!(
            traversal,
            Err(crate::ProjectError::InvalidWorkspace)
        ));
        let _ = std::fs::remove_dir_all(&root);
    }
}
