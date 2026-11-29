// Generated from contracts/bridge-methods.schema.json; run pnpm generate:bridge.

use serde::{Deserialize, Serialize};

pub const BRIDGE_PROTOCOL_MAJOR: u16 = 1;
pub const BRIDGE_PROTOCOL_MINOR: u16 = 0;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EmptyParams {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EmptyResult {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BridgeMode {
    #[serde(rename = "offline")]
    Offline,
    #[serde(rename = "mock")]
    Mock,
    #[serde(rename = "native")]
    Native,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectionState {
    #[serde(rename = "disconnected")]
    Disconnected,
    #[serde(rename = "connected")]
    Connected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Apartment {
    #[serde(rename = "STA")]
    Sta,
    #[serde(rename = "MTA")]
    Mta,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CapabilityStatus {
    #[serde(rename = "verified")]
    Verified,
    #[serde(rename = "unsupported")]
    Unsupported,
    #[serde(rename = "unknown")]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HealthResult {
    pub mode: BridgeMode,
    pub state: ConnectionState,
    pub activation_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apartment: Option<Apartment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<u32>,
}

pub type DiscoverResult = Vec<Installation>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Installation {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<BridgeMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub architecture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectParams {
    pub installation_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectResult {
    pub mode: BridgeMode,
    pub session: Session,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Session {
    pub id: String,
    pub generation: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisconnectResult {
    pub mode: BridgeMode,
    pub state: ConnectionState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapabilitiesResult {
    pub installation_id: String,
    pub version: String,
    pub capabilities: Vec<Capability>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Capability {
    pub name: String,
    pub status: CapabilityStatus,
    pub evidence: String,
}

pub const BRIDGE_METHODS: &[(&str, bool)] = &[
    ("system.health", false),
    ("corel.discover", false),
    ("corel.connect", false),
    ("corel.disconnect", false),
    ("corel.capabilities", false),
    ("mock.fault.crash", true),
    ("mock.fault.timeout", true),
    ("mock.fault.denied", true),
    ("mock.fault.badResult", true),
    ("mock.fault.dispatchThrow", true),
];

pub fn is_known_method(method: &str) -> bool {
    BRIDGE_METHODS.iter().any(|(name, _)| *name == method)
}

pub fn is_mock_only_method(method: &str) -> bool {
    BRIDGE_METHODS
        .iter()
        .any(|(name, mock)| *name == method && *mock)
}

pub fn check_params(
    method: &str,
    value: &serde_json::Value,
    allow_mock_only: bool,
) -> Result<(), &'static str> {
    if !is_known_method(method) {
        return Err("unknown method");
    }
    if is_mock_only_method(method) && !allow_mock_only {
        return Err("mock-only method");
    }
    match method {
        "system.health" => object::<EmptyParams>(value).map(drop),
        "corel.discover" => object::<EmptyParams>(value).map(drop),
        "corel.connect" => {
            let parsed = object::<ConnectParams>(value)?;
            bounds_connect_params(&parsed)
        }
        "corel.disconnect" => object::<EmptyParams>(value).map(drop),
        "corel.capabilities" => object::<EmptyParams>(value).map(drop),
        "mock.fault.crash" => object::<EmptyParams>(value).map(drop),
        "mock.fault.timeout" => object::<EmptyParams>(value).map(drop),
        "mock.fault.denied" => object::<EmptyParams>(value).map(drop),
        "mock.fault.badResult" => object::<EmptyParams>(value).map(drop),
        "mock.fault.dispatchThrow" => object::<EmptyParams>(value).map(drop),
        _ => Err("unknown method"),
    }
}

pub fn check_result(method: &str, value: &serde_json::Value) -> Result<(), &'static str> {
    match method {
        "system.health" => {
            let parsed = object::<HealthResult>(value)?;
            bounds_health_result(&parsed)
        }
        "corel.discover" => {
            let parsed = array::<DiscoverResult>(value)?;
            bounds_discover_result(&parsed)
        }
        "corel.connect" => {
            let parsed = object::<ConnectResult>(value)?;
            bounds_connect_result(&parsed)
        }
        "corel.disconnect" => object::<DisconnectResult>(value).map(drop),
        "corel.capabilities" => {
            let parsed = object::<CapabilitiesResult>(value)?;
            bounds_capabilities_result(&parsed)
        }
        "mock.fault.crash" => object::<EmptyResult>(value).map(drop),
        "mock.fault.timeout" => object::<EmptyResult>(value).map(drop),
        "mock.fault.denied" => object::<EmptyResult>(value).map(drop),
        "mock.fault.badResult" => object::<EmptyResult>(value).map(drop),
        "mock.fault.dispatchThrow" => object::<EmptyResult>(value).map(drop),
        _ => Err("unknown method"),
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    serde_json::from_value(value.clone()).map_err(|_| "contract violation")
}

fn object<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    if !value.is_object() {
        return Err("contract violation");
    }
    parse(value)
}

fn array<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    if !value.is_array() {
        return Err("contract violation");
    }
    parse(value)
}

fn bounded(value: &str, minimum: usize, maximum: usize) -> Result<(), &'static str> {
    // JSON Schema string lengths count code points, not UTF-16 units.
    let length = value.chars().count();
    if length < minimum || length > maximum {
        return Err("contract violation");
    }
    Ok(())
}

fn bounded_u32(value: u32, minimum: u32, maximum: u32) -> Result<(), &'static str> {
    if value < minimum || value > maximum {
        return Err("contract violation");
    }
    Ok(())
}

fn bounds_health_result(value: &HealthResult) -> Result<(), &'static str> {
    if let Some(item) = value.thread_id {
        bounded_u32(item, 1, 4294967295)?;
    }
    Ok(())
}

fn bounds_discover_result(value: &DiscoverResult) -> Result<(), &'static str> {
    for item in value {
        bounds_installation(item)?;
    }
    Ok(())
}

fn bounds_installation(value: &Installation) -> Result<(), &'static str> {
    bounded(&value.id, 1, 128)?;
    if let Some(item) = &value.name {
        bounded(item, 0, 128)?;
    }
    if let Some(item) = &value.build {
        bounded(item, 0, 64)?;
    }
    if let Some(item) = &value.architecture {
        bounded(item, 0, 16)?;
    }
    if let Some(item) = &value.status {
        bounded(item, 0, 32)?;
    }
    if let Some(item) = &value.evidence {
        bounded(item, 0, 512)?;
    }
    Ok(())
}

fn bounds_connect_params(value: &ConnectParams) -> Result<(), &'static str> {
    bounded(&value.installation_id, 1, 128)?;
    Ok(())
}

fn bounds_connect_result(value: &ConnectResult) -> Result<(), &'static str> {
    bounds_session(&value.session)?;
    Ok(())
}

fn bounds_session(value: &Session) -> Result<(), &'static str> {
    bounded(&value.id, 1, 64)?;
    bounded_u32(value.generation, 1, 4294967295)?;
    Ok(())
}

fn bounds_capabilities_result(value: &CapabilitiesResult) -> Result<(), &'static str> {
    bounded(&value.installation_id, 1, 128)?;
    bounded(&value.version, 1, 64)?;
    for item in &value.capabilities {
        bounds_capability(item)?;
    }
    Ok(())
}

fn bounds_capability(value: &Capability) -> Result<(), &'static str> {
    bounded(&value.name, 1, 128)?;
    bounded(&value.evidence, 0, 512)?;
    Ok(())
}
