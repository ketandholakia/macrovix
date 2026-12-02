use macrovix_execution_manager::native_capability::{
    HRESULT_RPC_E_SERVERFAULT, NativeActivationContext, NativeCapabilityCode,
    NativeVbeCapabilityGate,
};

#[test]
fn vbe_server_fault_fails_closed_without_retry_or_fallback() {
    let mut gate = NativeVbeCapabilityGate::new();
    assert!(!gate.can_inspect_vbe());

    let diag = gate.evaluate_vbe_probe(
        NativeActivationContext::HeadlessCoCreateInstance,
        0,
        Some(HRESULT_RPC_E_SERVERFAULT),
        false,
    );

    assert_eq!(diag.code, NativeCapabilityCode::VbeServerFault);
    assert_eq!(diag.hresult, Some(0x8001_0105));
    assert!(!diag.auto_retry_allowed);
    assert!(!diag.fallback_allowed);
    assert!(!diag.vbe_inspection_enabled);
    assert!(!diag.native_execution_enabled);
    assert!(!diag.recovery_required);
    assert!(!gate.can_inspect_vbe());
}

#[test]
fn covers_all_required_native_capability_diagnostic_conditions() {
    let mut gate = NativeVbeCapabilityGate::new();

    let d1 = gate.evaluate_vbe_probe(
        NativeActivationContext::HeadlessCoCreateInstance,
        0,
        Some(0x8000_4005),
        false,
    );
    assert_eq!(d1.code, NativeCapabilityCode::VbeUnavailable);
    assert!(!d1.vbe_inspection_enabled);

    let d2 = gate.evaluate_vbe_probe(
        NativeActivationContext::HeadlessCoCreateInstance,
        0,
        None,
        false,
    );
    assert_eq!(d2.code, NativeCapabilityCode::NoLoadedGmsProjects);

    let d3 = gate.record_failure(
        NativeCapabilityCode::AmbiguousProjectIdentity,
        NativeActivationContext::InteractiveDesktopAttach,
        None,
        false,
        "Duplicate VBProject name without file path proof.",
    );
    assert_eq!(d3.code, NativeCapabilityCode::AmbiguousProjectIdentity);
    assert!(!d3.fallback_allowed);

    let d4 = gate.record_failure(
        NativeCapabilityCode::ProtectedProject,
        NativeActivationContext::InteractiveDesktopAttach,
        None,
        false,
        "VBProject is locked/protected; refusing bypass.",
    );
    assert_eq!(d4.code, NativeCapabilityCode::ProtectedProject);

    let d5 = gate.evaluate_vbe_probe(
        NativeActivationContext::InteractiveDesktopAttach,
        1,
        None,
        false,
    );
    assert_eq!(d5.code, NativeCapabilityCode::UnsupportedNativeInspection);

    let d6 = gate.record_failure(
        NativeCapabilityCode::NativeExecutionNotQualified,
        NativeActivationContext::HeadlessCoCreateInstance,
        None,
        true,
        "In-flight native call timed out or unqualified; recovery required.",
    );
    assert_eq!(d6.code, NativeCapabilityCode::NativeExecutionNotQualified);
    assert!(d6.recovery_required);
    assert!(!d6.auto_retry_allowed);
    assert!(!d6.native_execution_enabled);
}
