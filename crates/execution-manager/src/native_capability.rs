//! Structured native CorelDRAW capability diagnostics (`NQ-03` / `ADR-041`).
//!
//! Pure policy/diagnostic model with zero COM calls. Fails closed whenever
//! native VBE or GMS project identity cannot be verified, never auto-retries
//! `RPC_E_SERVERFAULT` (`0x80010105`), and preserves COM timeout/recovery
//! no-replay guarantees.

use serde::{Deserialize, Serialize};

pub const HRESULT_RPC_E_SERVERFAULT: u32 = 0x8001_0105;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NativeActivationContext {
    HeadlessCoCreateInstance,
    InteractiveDesktopAttach,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NativeCapabilityCode {
    VbeUnavailable,
    VbeServerFault,
    NoLoadedGmsProjects,
    AmbiguousProjectIdentity,
    ProtectedProject,
    UnsupportedNativeInspection,
    NativeExecutionNotQualified,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeCapabilityDiagnostic {
    pub code: NativeCapabilityCode,
    pub activation_context: NativeActivationContext,
    pub hresult: Option<u32>,
    pub auto_retry_allowed: bool,
    pub fallback_allowed: bool,
    pub vbe_inspection_enabled: bool,
    pub native_execution_enabled: bool,
    pub recovery_required: bool,
    pub summary: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeVbeCapabilityGate {
    verified_vbe_evidence: bool,
    last_diagnostic: Option<NativeCapabilityDiagnostic>,
}

impl NativeVbeCapabilityGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn can_inspect_vbe(&self) -> bool {
        self.verified_vbe_evidence
    }

    pub fn last_diagnostic(&self) -> Option<&NativeCapabilityDiagnostic> {
        self.last_diagnostic.as_ref()
    }

    /// Record a fail-closed VBE/GMS capability diagnostic. Never crashes,
    /// never enables unsafe fallback, and never permits automatic retry.
    pub fn record_failure(
        &mut self,
        code: NativeCapabilityCode,
        activation_context: NativeActivationContext,
        hresult: Option<u32>,
        in_flight_operation: bool,
        summary: &str,
    ) -> NativeCapabilityDiagnostic {
        self.verified_vbe_evidence = false;
        let diagnostic = NativeCapabilityDiagnostic {
            code,
            activation_context,
            hresult,
            auto_retry_allowed: false,
            fallback_allowed: false,
            vbe_inspection_enabled: false,
            native_execution_enabled: false,
            recovery_required: in_flight_operation,
            summary: summary.chars().take(240).collect(),
        };
        self.last_diagnostic = Some(diagnostic.clone());
        diagnostic
    }

    /// Map an observed `Application.VBE` / `GMSManager` outcome into a
    /// structured diagnostic without retrying `RPC_E_SERVERFAULT`.
    pub fn evaluate_vbe_probe(
        &mut self,
        activation_context: NativeActivationContext,
        gms_projects_count: usize,
        vbe_hresult: Option<u32>,
        in_flight_operation: bool,
    ) -> NativeCapabilityDiagnostic {
        if let Some(hr) = vbe_hresult {
            if hr == HRESULT_RPC_E_SERVERFAULT {
                return self.record_failure(
                    NativeCapabilityCode::VbeServerFault,
                    activation_context,
                    Some(hr),
                    in_flight_operation,
                    "Application.VBE raised RPC_E_SERVERFAULT (0x80010105); auto-retry disabled.",
                );
            }
            return self.record_failure(
                NativeCapabilityCode::VbeUnavailable,
                activation_context,
                Some(hr),
                in_flight_operation,
                "Application.VBE unavailable in the tested activation context.",
            );
        }

        if gms_projects_count == 0 {
            return self.record_failure(
                NativeCapabilityCode::NoLoadedGmsProjects,
                activation_context,
                None,
                in_flight_operation,
                "GMSManager.Projects.Count is 0; no loaded GMS projects to verify.",
            );
        }

        self.record_failure(
            NativeCapabilityCode::UnsupportedNativeInspection,
            activation_context,
            None,
            in_flight_operation,
            "Required VBE/GMS identity capability evidence is absent.",
        )
    }
}
