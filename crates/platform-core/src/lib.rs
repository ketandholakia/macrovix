pub mod diagnostics;

pub use diagnostics::{
    Classification, DiagnosticEvent, DiagnosticFileSink, DiagnosticLog, FileSink, classify_rpc,
    redact,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BridgeMode {
    #[default]
    Offline,
    Mock,
    Native,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub theme: Theme,
    pub bridge_mode: BridgeMode,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkspaceTrust {
    #[default]
    Restricted,
    Trusted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceStatus {
    Verified,
    Extracted,
    Unsupported,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvidenceOrigin {
    Native,
    Mock,
}

pub fn permits_native_read(
    mode: BridgeMode,
    trust: WorkspaceTrust,
    status: EvidenceStatus,
    origin: EvidenceOrigin,
) -> bool {
    mode == BridgeMode::Native
        && trust == WorkspaceTrust::Trusted
        && status == EvidenceStatus::Verified
        && origin == EvidenceOrigin::Native
}

/// Provenance-carrying capability record. `adapter` names the exact adapter that
/// produced the evidence, never a marketing capability list.#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationCapability {
    pub operation: String,
    pub state: EvidenceStatus,
    pub origin: EvidenceOrigin,
    pub adapter: String,
    pub evidence: String,
}

/// Default-deny capability registry. Nothing is usable until admitted with consistent
/// provenance, and everything admitted is generation-bound: a disconnect or restart
/// invalidates it. Operator approval can never promote an unavailable capability.
#[derive(Default)]
pub struct CapabilityRegistry {
    entries: Vec<(String, u32, OperationCapability)>,
}

impl CapabilityRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn provenance_consistent(capability: &OperationCapability) -> bool {
        !capability.adapter.is_empty()
            && !capability.evidence.is_empty()
            && match capability.origin {
                EvidenceOrigin::Native => capability.state == EvidenceStatus::Verified,
                // A simulated transport may only report what it can actually exercise,
                // and never as verified native behavior.
                EvidenceOrigin::Mock => {
                    capability.state != EvidenceStatus::Verified
                        && capability.adapter.starts_with("mock-")
                }
            }
    }

    /// Admit one reported capability for an installation at a session generation.
    /// Inconsistent provenance is recorded as unknown instead of trusted.
    pub fn admit(&mut self, installation: &str, generation: u32, capability: OperationCapability) {
        let mut capability = capability;
        if !Self::provenance_consistent(&capability) {
            capability.state = EvidenceStatus::Unknown;
            capability.evidence = format!("provenance rejected: {}", capability.evidence);
        }
        self.entries
            .retain(|(installation_id, entry_generation, entry)| {
                !(installation_id == installation
                    && entry.operation == capability.operation
                    && *entry_generation == generation)
            });
        self.entries
            .push((installation.to_string(), generation, capability));
    }

    /// Usable only with a verified claim, consistent provenance and the live generation.
    pub fn is_usable(&self, installation: &str, operation: &str, generation: u32) -> bool {
        self.entries
            .iter()
            .any(|(installation_id, entry_generation, entry)| {
                installation_id == installation
                    && entry.operation == operation
                    && *entry_generation == generation
                    && entry.state == EvidenceStatus::Verified
                    && Self::provenance_consistent(entry)
            })
    }

    /// Disconnect or bridge restart: every generation-bound entry for the installation
    /// becomes stale and is dropped.
    pub fn invalidate_generation(&mut self, installation: &str, generation: u32) -> usize {
        let before = self.entries.len();
        self.entries
            .retain(|(installation_id, entry_generation, _)| {
                !(installation_id == installation && *entry_generation == generation)
            });
        before - self.entries.len()
    }
}

#[cfg(test)]
mod capability_tests {
    use super::*;

    fn capability(
        operation: &str,
        state: EvidenceStatus,
        origin: EvidenceOrigin,
    ) -> OperationCapability {
        OperationCapability {
            operation: operation.to_string(),
            state,
            origin,
            adapter: match origin {
                EvidenceOrigin::Native => "qualified-native-adapter-v1".to_string(),
                EvidenceOrigin::Mock => "mock-transport-v1".to_string(),
            },
            evidence: match origin {
                EvidenceOrigin::Native => "Verified against the qualified build.".to_string(),
                EvidenceOrigin::Mock => "Simulated transport execution.".to_string(),
            },
        }
    }

    #[test]
    fn unknown_installation_and_operation_are_denied_by_default() {
        let registry = CapabilityRegistry::new();
        assert!(!registry.is_usable("unknown-build", "corel.connect", 1));
        assert!(!registry.is_usable("mock-coreldraw", "corel.execute", 1));
    }

    #[test]
    fn approval_cannot_promote_mock_claims_to_verified_native_behavior() {
        let mut registry = CapabilityRegistry::new();
        registry.admit(
            "mock-coreldraw",
            1,
            capability(
                "corel.connect",
                EvidenceStatus::Verified,
                EvidenceOrigin::Mock,
            ),
        );
        assert!(!registry.is_usable("mock-coreldraw", "corel.connect", 1));
    }

    #[test]
    fn unsupported_mock_operations_stay_recorded_but_unusable() {
        let mut registry = CapabilityRegistry::new();
        registry.admit(
            "mock-coreldraw",
            1,
            capability(
                "document.list",
                EvidenceStatus::Unsupported,
                EvidenceOrigin::Mock,
            ),
        );
        assert!(!registry.is_usable("mock-coreldraw", "document.list", 1));
    }

    #[test]
    fn inconsistent_provenance_is_capped_at_unknown() {
        let mut registry = CapabilityRegistry::new();
        registry.admit(
            "mock-coreldraw",
            1,
            OperationCapability {
                operation: "corel.connect".to_string(),
                state: EvidenceStatus::Verified,
                origin: EvidenceOrigin::Mock,
                adapter: "qualified-native-adapter".to_string(),
                evidence: "Claimed native evidence through the mock.".to_string(),
            },
        );
        assert!(!registry.is_usable("mock-coreldraw", "corel.connect", 1));
    }

    #[test]
    fn missing_adapter_evidence_is_refused() {
        let mut registry = CapabilityRegistry::new();
        registry.admit(
            "mock-coreldraw",
            1,
            OperationCapability {
                operation: "document.list".to_string(),
                state: EvidenceStatus::Verified,
                origin: EvidenceOrigin::Mock,
                adapter: String::new(),
                evidence: String::new(),
            },
        );
        assert!(!registry.is_usable("mock-coreldraw", "document.list", 1));
    }

    #[test]
    fn disconnect_invalidates_generation_bound_entries() {
        let mut registry = CapabilityRegistry::new();
        registry.admit(
            "mock-coreldraw",
            1,
            capability(
                "document.list",
                EvidenceStatus::Verified,
                EvidenceOrigin::Native,
            ),
        );
        registry.admit(
            "mock-coreldraw",
            2,
            capability(
                "document.list",
                EvidenceStatus::Verified,
                EvidenceOrigin::Native,
            ),
        );
        assert_eq!(registry.invalidate_generation("mock-coreldraw", 1), 1);
        assert!(!registry.is_usable("mock-coreldraw", "document.list", 1));
        // Generation 2 stays live, and a full restart (new generation) admits fresh data.
        assert!(registry.is_usable("mock-coreldraw", "document.list", 2));
        assert_eq!(registry.invalidate_generation("unknown", 1), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_mode_is_offline_and_only_native_evidence_can_enable_native_read() {
        assert_eq!(Settings::default().bridge_mode, BridgeMode::Offline);
        for mode in [BridgeMode::Offline, BridgeMode::Mock, BridgeMode::Native] {
            for trust in [WorkspaceTrust::Restricted, WorkspaceTrust::Trusted] {
                for status in [
                    EvidenceStatus::Verified,
                    EvidenceStatus::Extracted,
                    EvidenceStatus::Unsupported,
                    EvidenceStatus::Unknown,
                ] {
                    for origin in [EvidenceOrigin::Native, EvidenceOrigin::Mock] {
                        assert_eq!(
                            permits_native_read(mode, trust, status, origin),
                            (mode, trust, status, origin)
                                == (
                                    BridgeMode::Native,
                                    WorkspaceTrust::Trusted,
                                    EvidenceStatus::Verified,
                                    EvidenceOrigin::Native
                                )
                        );
                    }
                }
            }
        }
    }
}
