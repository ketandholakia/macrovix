mod ai_generated;
mod bridge_generated;
mod execution_generated;
mod language_generated;
mod package_generated;
mod version_generated;
mod visual_generated;
mod workbench_generated;

pub use bridge_generated::*;
pub use version_generated::ProtocolVersion;
pub use workbench_generated::*;

/// Namespace for the language-service contracts: several type aliases
/// (RelativePath, DocumentKey) intentionally match Phase 2 names but with
/// language-specific bounds, so they are namespaced instead of glob-exported.
pub mod language {
    pub use crate::language_generated::*;
}

/// Namespace for Phase 4 visual forms and workflows contracts.
pub mod visual {
    pub use crate::visual_generated::*;
}

/// Namespace for Phase 5 execution, debug, and batch runtime contracts.
pub mod execution {
    pub use crate::execution_generated::*;
}

/// Namespace for Phase 6 consent-first AI contracts. Policy (deny-by-default
/// tool authorization, egress control) lives in Rust services; these types
/// carry envelope data only.
pub mod ai {
    pub use crate::ai_generated::*;
}

/// Namespace for Phase 7 package, lockfile and declarative extension contracts.
/// Version syntax, paths, duplicates and totals are checked by `macrovix-package`.
pub mod package {
    pub use crate::package_generated::*;
}

pub fn negotiate(local: ProtocolVersion, peer: ProtocolVersion) -> Option<ProtocolVersion> {
    (local.major == peer.major).then(|| ProtocolVersion {
        major: local.major,
        minor: local.minor.min(peer.minor),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn shared_schema_fixtures_match_rust_types() {
        let fixtures: Value = serde_json::from_str(include_str!(
            "../../../tests/contract/fixtures/protocol-version.json"
        ))
        .unwrap();
        for (key, valid) in [("valid", true), ("invalid", false)] {
            for fixture in fixtures[key].as_array().unwrap() {
                assert_eq!(
                    serde_json::from_value::<ProtocolVersion>(fixture.clone()).is_ok(),
                    valid,
                    "{fixture}"
                );
            }
        }
    }

    #[test]
    fn bridge_method_fixtures_match_rust_contracts() {
        let fixtures: Value = serde_json::from_str(include_str!(
            "../../../tests/contract/fixtures/bridge-methods.json"
        ))
        .unwrap();
        for fixture in fixtures["params"].as_array().unwrap() {
            let method = fixture["method"].as_str().unwrap();
            let allow_mock_only = fixture["allowMockOnly"].as_bool().unwrap_or(false);
            assert_eq!(
                check_params(method, &fixture["value"], allow_mock_only).is_ok(),
                fixture["accept"].as_bool().unwrap(),
                "{fixture}"
            );
        }
        for fixture in fixtures["results"].as_array().unwrap() {
            let method = fixture["method"].as_str().unwrap();
            assert_eq!(
                check_result(method, &fixture["value"]).is_ok(),
                fixture["accept"].as_bool().unwrap(),
                "{fixture}"
            );
        }
        assert!(is_known_method("corel.connect"));
        assert!(is_mock_only_method("mock.fault.crash"));
        assert!(!is_mock_only_method("corel.connect"));
        assert!(!is_known_method("mock.fault.unknown"));
    }

    #[test]
    fn bridge_types_decode_canonical_payloads() {
        let connect: ConnectResult = serde_json::from_value(serde_json::json!({
            "mode": "mock",
            "session": { "id": "abc", "generation": 2 }
        }))
        .unwrap();
        assert_eq!(connect.mode, BridgeMode::Mock);
        assert_eq!(connect.session.generation, 2);
        assert!(
            serde_json::from_value::<ConnectParams>(serde_json::json!({ "installationId": 1 }))
                .is_err()
        );
        assert!(
            serde_json::from_value::<ConnectParams>(
                serde_json::json!({ "installationId": "x", "extra": true })
            )
            .is_err()
        );
    }

    #[test]
    fn workbench_fixtures_match_rust_contracts() {
        let fixtures: Value = serde_json::from_str(include_str!(
            "../../../tests/contract/fixtures/workbench.json"
        ))
        .unwrap();
        for group in ["types", "objects", "unknown"] {
            for fixture in fixtures[group].as_array().unwrap() {
                let type_ = fixture["type"].as_str().unwrap();
                let accepted = check_workbench_value(type_, &fixture["value"]).is_ok();
                assert_eq!(accepted, fixture["accept"].as_bool().unwrap(), "{fixture}");
            }
        }
        assert!(is_known_workbench_type("RelativePath"));
        assert!(!is_known_workbench_type("UnknownType"));
        // RelativePath deliberately carries only length bounds; deep containment is the
        // authoritative workbench service's responsibility.
        assert!(check_workbench_value("RelativePath", &json!("../escape")).is_ok());
        assert!(check_workbench_value("RelativePath", &json!("C:/absolute")).is_ok());
    }

    #[test]
    fn visual_fixtures_match_rust_contracts() {
        let fixtures: Value =
            serde_json::from_str(include_str!("../../../tests/contract/fixtures/visual.json"))
                .unwrap();
        for group in ["types", "objects", "unknown"] {
            for fixture in fixtures[group].as_array().unwrap() {
                let type_ = fixture["type"].as_str().unwrap();
                let accepted = visual::check_visual_value(type_, &fixture["value"]).is_ok();
                assert_eq!(accepted, fixture["accept"].as_bool().unwrap(), "{fixture}");
            }
        }
        assert!(visual::is_known_visual_type("FormValidateRequest"));
        assert!(!visual::is_known_visual_type("UnknownVisualType"));
    }

    #[test]
    fn execution_fixtures_match_rust_contracts() {
        let fixtures: Value = serde_json::from_str(include_str!(
            "../../../tests/contract/fixtures/execution.json"
        ))
        .unwrap();
        for group in ["types", "objects", "unknown"] {
            for fixture in fixtures[group].as_array().unwrap() {
                let type_ = fixture["type"].as_str().unwrap();
                let accepted = execution::check_execution_value(type_, &fixture["value"]).is_ok();
                assert_eq!(accepted, fixture["accept"].as_bool().unwrap(), "{fixture}");
            }
        }
        assert!(execution::is_known_execution_type("ExecutionRequest"));
        assert!(!execution::is_known_execution_type("UnknownExecutionType"));
    }

    #[test]
    fn ai_fixtures_match_rust_contracts() {
        let fixtures: Value =
            serde_json::from_str(include_str!("../../../tests/contract/fixtures/ai.json")).unwrap();
        for group in ["types", "objects", "unknown"] {
            for fixture in fixtures[group].as_array().unwrap() {
                let type_ = fixture["type"].as_str().unwrap();
                let accepted = ai::check_ai_value(type_, &fixture["value"]).is_ok();
                assert_eq!(accepted, fixture["accept"].as_bool().unwrap(), "{fixture}");
            }
        }
        assert!(ai::is_known_ai_type("AiDiffProposal"));
        assert!(!ai::is_known_ai_type("UnknownAiType"));
        // 53-bit revision tokens must stay JS-safe: both boundary directions reject.
        let token = format!("mvxrev-{}", "0".repeat(64));
        assert!(ai::check_ai_value("RevisionToken", &json!(token)).is_ok());
        assert!(ai::check_ai_value("RevisionToken", &json!("mvxrev-0")).is_err());
    }

    #[test]
    fn package_fixtures_match_rust_contracts() {
        let fixtures: Value = serde_json::from_str(include_str!(
            "../../../tests/contract/fixtures/package.json"
        ))
        .unwrap();
        for group in ["types", "objects", "unknown"] {
            for fixture in fixtures[group].as_array().unwrap() {
                let type_ = fixture["type"].as_str().unwrap();
                let accepted = package::check_package_value(type_, &fixture["value"]).is_ok();
                assert_eq!(accepted, fixture["accept"].as_bool().unwrap(), "{fixture}");
            }
        }
    }

    #[test]
    fn negotiation_rejects_other_majors_and_selects_the_lower_minor() {
        let local = ProtocolVersion { major: 1, minor: 3 };
        let peer = ProtocolVersion { major: 1, minor: 2 };
        assert_eq!(negotiate(local, peer), Some(peer));
        assert_eq!(negotiate(peer, local), Some(peer));
        assert_eq!(
            negotiate(local, ProtocolVersion { major: 2, minor: 0 }),
            None
        );
    }
}
