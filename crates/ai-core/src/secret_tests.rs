use super::*;
use macrovix_protocol::ai::{AiEgressState, AiMode, AiStreamEvent, AiToolName};
use macrovix_security::secrets::{SecretValue, SecretVault, VaultError};
use std::sync::atomic::AtomicBool;

const KEY: &str = "sk-test-vaulted-000001";

fn redactor() -> Redactor {
    Redactor::new(vec![SecretValue::new(KEY).unwrap()])
}

fn run(
    adapter: &dyn ProviderAdapter,
    prompt: &str,
) -> Result<(Vec<AiStreamEvent>, AiStreamSummary), AiProviderError> {
    let request = AiCompletionRequest::new("ais_1", AiMode::Ask, prompt, None).unwrap();
    let mut events = Vec::new();
    let summary = adapter.stream(
        &request,
        &mut AiBudget::default_offline(),
        &AtomicBool::new(false),
        &mut |event| events.push(event),
    )?;
    Ok((events, summary))
}

#[test]
fn provider_output_echoing_a_key_is_scrubbed_everywhere() {
    let adapter = RedactingAdapter::new(
        MockProviderAdapter::new(vec![MockTurn {
            text_chunks: vec![format!("your key is {KEY}.")],
            tool_call: Some(MockToolCallSpec {
                tool_call_id: "tc_1".to_string(),
                name: AiToolName::ReadSearch,
                arguments_digest: KEY.to_string(),
                arguments: String::new(),
            }),
            structured_payload: Some(format!("{{\"k\":\"{KEY}\"}}")),
        }]),
        redactor(),
    );
    let (events, summary) = run(&adapter, "hello").unwrap();
    assert!(!format!("{events:?}{summary:?}").contains(KEY));
    assert_eq!(events[0].text_delta, "your key is [REDACTED].");
    assert_eq!(
        summary.stream_bytes,
        events
            .iter()
            .filter(|event| event.kind != "done")
            .map(event_payload_bytes)
            .sum::<usize>()
    );
    for event in &events {
        let value = serde_json::to_value(event).unwrap();
        assert!(macrovix_protocol::ai::check_ai_value("AiStreamEvent", &value).is_ok());
    }
}

#[test]
fn a_prompt_containing_a_key_is_refused_before_the_provider_runs() {
    let mock = MockProviderAdapter::new(vec![MockTurn::default()]);
    let adapter = RedactingAdapter::new(mock, redactor());
    let error = run(&adapter, &format!("use {KEY}")).unwrap_err();
    assert_eq!(error, AiProviderError::SecretInRequest);
    assert!(!format!("{error} {error:?}").contains(KEY));
    // The only scripted turn is still unused.
    assert!(run(&adapter, "hello").is_ok());
}

#[test]
fn audit_lines_lose_vaulted_keys_and_paths() {
    let line = redactor().for_audit(&format!(r"sent {KEY} from C:\Users\someone\x.cs"));
    assert!(!line.contains(KEY) && !line.contains("someone"), "{line}");
}

struct FailingVault;
impl SecretVault for FailingVault {
    fn store(&self, _: &str, _: &SecretValue) -> Result<(), VaultError> {
        Err(VaultError::Os(5))
    }
    fn load(&self, _: &str) -> Result<Option<SecretValue>, VaultError> {
        Err(VaultError::Os(5))
    }
    fn delete(&self, _: &str) -> Result<bool, VaultError> {
        Err(VaultError::Os(5))
    }
}

#[test]
fn an_unreadable_vault_yields_no_redactor() {
    assert_eq!(
        Redactor::from_vault(&FailingVault).err(),
        Some(VaultError::Os(5))
    );
}

/// Compile-time proof that key material cannot be serialized, so it cannot be
/// put into a contract, a Tauri response or a database row by derivation.
#[test]
fn secret_values_are_not_serializable() {
    trait AmbiguousIfSerialize<Marker> {
        fn check() {}
    }
    struct Serializable;
    impl<T: ?Sized> AmbiguousIfSerialize<()> for T {}
    impl<T: ?Sized + serde::Serialize> AmbiguousIfSerialize<Serializable> for T {}
    // Fails to compile if `SecretValue` ever implements `Serialize`.
    let _ = <SecretValue as AmbiguousIfSerialize<_>>::check;
}

#[test]
fn no_cross_language_ai_contract_has_a_secret_field() {
    fn property_names(value: &serde_json::Value, names: &mut Vec<String>) {
        if let Some(object) = value.as_object() {
            if let Some(properties) = object.get("properties").and_then(|p| p.as_object()) {
                names.extend(properties.keys().map(|key| key.to_ascii_lowercase()));
            }
            object.values().for_each(|v| property_names(v, names));
        } else if let Some(array) = value.as_array() {
            array.iter().for_each(|v| property_names(v, names));
        }
    }
    let schema = serde_json::from_str(include_str!("../../../contracts/ai.schema.json")).unwrap();
    let mut names = Vec::new();
    property_names(&schema, &mut names);
    assert!(!names.is_empty());
    for name in names {
        for banned in [
            "apikey",
            "secret",
            "password",
            "credential",
            "authorization",
        ] {
            assert!(!name.contains(banned), "contract property {name}");
        }
    }
}

#[test]
fn defaults_are_disabled_and_settings_cannot_enable_egress() {
    let defaults = AiSettings::default();
    assert!(!defaults.enabled && defaults.validate().is_ok());
    let on = AiSettings::from_json(
        r#"{"schemaVersion":1,"enabled":true,
            "localEndpoint":{"endpoint":"http://127.0.0.1:11434/v1","model":"llama3:8b"},
            "cloud":{"endpoint":"https://api.example.com/v1","model":"m-1"}}"#,
    )
    .unwrap();
    assert_eq!(on.egress_state(), AiEgressState::Disabled);
    assert!(!serde_json::to_string(&on).unwrap().contains("key"));
}

#[test]
fn settings_refuse_keys_unknown_fields_and_unsafe_endpoints() {
    assert!(
        AiSettings::from_json(r#"{"schemaVersion":1,"enabled":true,"apiKey":"sk-x"}"#).is_err()
    );
    assert!(AiSettings::from_json(r#"{"schemaVersion":2,"enabled":false}"#).is_err());
    assert!(AiSettings::from_json(&"x".repeat(5000)).is_err());

    let check = |field: &str, endpoint: &str| {
        AiSettings::from_json(
            &serde_json::json!({
                "schemaVersion": 1,
                "enabled": true,
                field: { "endpoint": endpoint, "model": "m" }
            })
            .to_string(),
        )
    };
    for good in [
        "http://127.0.0.1:8080",
        "http://[::1]:1234/v1",
        "https://127.0.0.1:8443/v1",
    ] {
        assert!(check("localEndpoint", good).is_ok(), "{good}");
    }
    for bad in [
        "http://192.168.1.10/v1",
        "http://127.0.0.1.evil.com/",
        "http://localhost@evil.com/",
        "http://localhost:8080",
        "http://127.0.0.1/v1",
        "http://localhost:0",
        "http://localhost:+80",
        "http://localhost:99999",
        "http://[::1]evil/",
        "file:///c:/x",
        "http://localhost/v1?key=abc",
        "http://localhost/../x",
    ] {
        assert!(check("localEndpoint", bad).is_err(), "{bad}");
    }
    assert!(check("cloud", "https://api.example.com").is_ok());
    for bad in [
        "http://api.example.com",
        "https://10.0.0.1/",
        "https://0x7f.0x1",
        "https://localhost",
        "https://intranet",
        "https://printer.local",
        "https://user:pass@api.example.com",
        "https://api.example.com/%2e%2e",
    ] {
        assert!(check("cloud", bad).is_err(), "{bad}");
    }
}

#[test]
fn a_vaulted_secret_in_context_or_results_stops_the_request() {
    let redactor = Redactor::new(vec![SecretValue::new("vaulted-key-000001").unwrap()]);
    let adapter = RedactingAdapter::new(MockProviderAdapter::new(Vec::new()), redactor);
    let mut request = AiCompletionRequest::new("ais_1", AiMode::Ask, "go", None).unwrap();
    request.tool_exchanges.push(crate::ToolExchange {
        tool_call_id: "c0".into(),
        name_wire: "readSearch".into(),
        arguments: "{}".into(),
        result: "vaulted-key-000001".into(),
    });
    let outcome = adapter.stream(
        &request,
        &mut AiBudget::default_offline(),
        &AtomicBool::new(false),
        &mut |_| panic!("nothing may stream"),
    );
    assert_eq!(outcome.unwrap_err(), AiProviderError::SecretInRequest);
}
