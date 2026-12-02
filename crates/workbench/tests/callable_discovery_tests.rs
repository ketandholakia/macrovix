use macrovix_vba_language::{ModuleKind, Visibility};
use macrovix_workbench::callable_discovery::{
    CallableExecutionStatus, CallableKind, DiscoveryIssueKind, discover_callables_from_index,
};
use macrovix_workbench::language_index::{DocumentProvenance, WorkspaceIndex};

const PHASE_00_FIXTURE: &str =
    include_str!("../../../tests/compatibility/fixtures/MacroVixPhase00.bas");

#[test]
fn discovers_phase0_fixture_without_authorizing_execution() {
    let mut index = WorkspaceIndex::new("ws-phase0").expect("index");
    index
        .update_document(
            "src/MacroVixPhase00.bas",
            PHASE_00_FIXTURE,
            DocumentProvenance::Disk {
                revision: "mvxrev-phase0".to_string(),
            },
        )
        .expect("update");

    let report = discover_callables_from_index(&index);
    assert!(!report.authorizes_native_execution);
    assert_eq!(report.callables.len(), 1);
    let c = &report.callables[0];
    assert_eq!(c.module_name, "MacroVixPhase00");
    assert_eq!(c.name, "MacroVixPhase00Probe");
    assert_eq!(c.qualified_name, "MacroVixPhase00.MacroVixPhase00Probe");
    assert_eq!(c.kind, CallableKind::Function);
    assert_eq!(c.visibility, Visibility::Public);
    assert!(c.is_project_visible);
    assert!(c.is_entry_point_candidate);
    assert_eq!(c.return_type_text.as_deref(), Some("String"));
    assert_eq!(c.status, CallableExecutionStatus::DiscoveredSourceOnly);
}

#[test]
fn discovers_full_vba_declaration_matrix_and_diagnostics() {
    let mut index = WorkspaceIndex::new("ws-nq04").expect("index");

    let mod_a = r#"Attribute VB_Name = "CoreOps"
Option Explicit

Public Sub RunBatch(ByVal count As Long, ByRef total As Double, Optional ByVal dryRun As Boolean = True)
End Sub

Public Function ComputeLabel(ParamArray items() As Variant) As String
End Function

Private Sub InternalHelper()
End Sub

Public Sub SharedEntry()
End Sub
"#;

    let mod_b = r#"Attribute VB_Name = "DuplicateOps"
Public Sub SharedEntry()
End Sub

Declare PtrSafe Function GetTickCount64 Lib "kernel32" () As LongLong
"#;

    let cls_mod = r#"Attribute VB_Name = "DocumentWatcher"
Option Explicit

Public Event SelectionChanged(ByVal count As Long)

Private mTitle As String

Public Property Get Title() As String
    Title = mTitle
End Property

Public Property Let Title(ByVal value As String)
    mTitle = value
End Property

Public Property Set TargetDoc(ByVal doc As Object)
End Property

Private Sub Class_Initialize()
End Sub

Public Sub
"#;

    index
        .update_document(
            "src/CoreOps.bas",
            mod_a,
            DocumentProvenance::Disk {
                revision: "mvxrev-1".to_string(),
            },
        )
        .expect("mod_a");
    index
        .update_document(
            "src/DuplicateOps.bas",
            mod_b,
            DocumentProvenance::Disk {
                revision: "mvxrev-2".to_string(),
            },
        )
        .expect("mod_b");
    index
        .update_document(
            "src/DocumentWatcher.cls",
            cls_mod,
            DocumentProvenance::Buffer { buffer_version: 3 },
        )
        .expect("cls_mod");

    let report = discover_callables_from_index(&index);
    assert!(!report.authorizes_native_execution);
    assert!(
        report
            .callables
            .iter()
            .all(|c| c.status == CallableExecutionStatus::DiscoveredSourceOnly)
    );

    // Public Sub with ByVal, ByRef, Optional
    let run_batch = report
        .callables
        .iter()
        .find(|c| c.name == "RunBatch")
        .expect("RunBatch");
    assert_eq!(run_batch.kind, CallableKind::Sub);
    assert_eq!(run_batch.module_kind, ModuleKind::Standard);
    assert!(run_batch.is_entry_point_candidate);
    assert_eq!(run_batch.parameters.len(), 3);
    assert!(run_batch.parameters[0].is_byval);
    assert!(run_batch.parameters[1].is_byref);
    assert!(run_batch.parameters[2].is_optional);
    assert_eq!(
        run_batch.parameters[2].default_text.as_deref(),
        Some("True")
    );

    // Public Function with ParamArray (cannot be a parameterless entry-point candidate)
    let compute_label = report
        .callables
        .iter()
        .find(|c| c.name == "ComputeLabel")
        .expect("ComputeLabel");
    assert_eq!(compute_label.kind, CallableKind::Function);
    assert!(compute_label.parameters[0].is_param_array);
    assert!(!compute_label.is_entry_point_candidate);
    assert_eq!(compute_label.return_type_text.as_deref(), Some("String"));

    // Private procedure
    let helper = report
        .callables
        .iter()
        .find(|c| c.name == "InternalHelper")
        .expect("InternalHelper");
    assert_eq!(helper.visibility, Visibility::Private);
    assert!(!helper.is_project_visible);
    assert!(!helper.is_entry_point_candidate);

    // Duplicate / ambiguous callable names across modules
    let shared: Vec<_> = report
        .callables
        .iter()
        .filter(|c| c.name == "SharedEntry")
        .collect();
    assert_eq!(shared.len(), 2);
    assert!(shared.iter().all(|c| c.ambiguous_name));
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.kind == DiscoveryIssueKind::AmbiguousCallableName)
    );

    // Class module: Event, Property Get/Let/Set, Class_Initialize event handler
    assert!(
        report
            .callables
            .iter()
            .any(|c| c.module_kind == ModuleKind::Class
                && c.kind == CallableKind::Event
                && c.name == "SelectionChanged")
    );
    assert!(
        report
            .callables
            .iter()
            .any(|c| c.kind == CallableKind::PropertyGet && c.name == "Title")
    );
    assert!(
        report
            .callables
            .iter()
            .any(|c| c.kind == CallableKind::PropertyLet && c.name == "Title")
    );
    assert!(
        report
            .callables
            .iter()
            .any(|c| c.kind == CallableKind::PropertySet && c.name == "TargetDoc")
    );
    let init = report
        .callables
        .iter()
        .find(|c| c.name == "Class_Initialize")
        .expect("Class_Initialize");
    assert!(init.is_event_handler);
    assert!(!init.is_entry_point_candidate);

    // Malformed declaration diagnostic (`Public Sub` with missing name)
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.kind == DiscoveryIssueKind::MalformedDeclaration)
    );
}
