//! AI settings and their validation (`T6-03`).
//!
//! Settings hold no key material: keys live only in the OS vault, and unknown
//! fields are refused so one cannot be slipped in. Nothing here can enable
//! network egress, which is a separate operator decision (Phase 6 Gate 4).

use macrovix_protocol::ai::{AiEgressState, ProviderKind};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const MAX_SETTINGS_BYTES: usize = 4096;
const MAX_ENDPOINT_BYTES: usize = 256;
const MAX_MODEL_BYTES: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsError(pub &'static str);

impl fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for SettingsError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EndpointSettings {
    pub endpoint: String,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiSettings {
    pub schema_version: u32,
    pub enabled: bool,
    #[serde(default)]
    pub local_endpoint: Option<EndpointSettings>,
    #[serde(default)]
    pub cloud: Option<EndpointSettings>,
}

/// AI is off until the operator turns it on.
impl Default for AiSettings {
    fn default() -> Self {
        Self {
            schema_version: 1,
            enabled: false,
            local_endpoint: None,
            cloud: None,
        }
    }
}

impl AiSettings {
    /// Parses and validates. Parser messages are dropped because they can quote
    /// the input.
    pub fn from_json(text: &str) -> Result<Self, SettingsError> {
        if text.len() > MAX_SETTINGS_BYTES {
            return Err(SettingsError("AI settings exceed 4096 bytes."));
        }
        let settings: Self = serde_json::from_str(text)
            .map_err(|_| SettingsError("AI settings are not in the expected format."))?;
        settings.validate()?;
        Ok(settings)
    }

    pub fn validate(&self) -> Result<(), SettingsError> {
        if self.schema_version != 1 {
            return Err(SettingsError("Unsupported AI settings version."));
        }
        if let Some(local) = &self.local_endpoint {
            validate_endpoint(ProviderKind::LocalEndpoint, local)?;
        }
        if let Some(cloud) = &self.cloud {
            validate_endpoint(ProviderKind::Cloud, cloud)?;
        }
        Ok(())
    }

    /// No transport exists and Gate 4 is not open, whatever the settings say.
    pub fn egress_state(&self) -> AiEgressState {
        AiEgressState::Disabled
    }
}

fn validate_endpoint(kind: ProviderKind, settings: &EndpointSettings) -> Result<(), SettingsError> {
    let model = &settings.model;
    if model.is_empty()
        || model.len() > MAX_MODEL_BYTES
        || !model
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._:/".contains(&byte))
    {
        return Err(SettingsError("Model name is not valid."));
    }

    let url = settings.endpoint.as_str();
    if url.len() > MAX_ENDPOINT_BYTES {
        return Err(SettingsError("Endpoint is longer than 256 bytes."));
    }
    let (secure, rest) = if let Some(rest) = url.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = url.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err(SettingsError(
            "Endpoint must start with http:// or https://.",
        ));
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    // Allow-list characters: this also refuses userinfo, query, fragment,
    // percent-encoding and backslashes, any of which could carry a key or
    // disguise the host.
    if !path
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte))
        || path
            .split('/')
            .any(|segment| segment == "." || segment == "..")
    {
        return Err(SettingsError("Endpoint path is not allowed."));
    }
    let (host, port) = split_authority(authority)?;
    if let Some(port) = port
        && (!port.bytes().all(|byte| byte.is_ascii_digit())
            || !matches!(port.parse::<u16>(), Ok(1..)))
    {
        return Err(SettingsError("Endpoint port is not valid."));
    }

    // Literal addresses with a port, so nothing is looked up by name.
    let loopback = matches!(host, "127.0.0.1" | "[::1]") && port.is_some();
    match kind {
        ProviderKind::LocalEndpoint if !loopback => Err(SettingsError(
            "Local endpoint must be 127.0.0.1 or [::1], with a port.",
        )),
        ProviderKind::Cloud if !secure => Err(SettingsError("Cloud endpoint must use https.")),
        ProviderKind::Cloud if !is_public_name(host) => {
            Err(SettingsError("Cloud endpoint must be a public host name."))
        }
        _ => Ok(()),
    }
}

fn split_authority(authority: &str) -> Result<(&str, Option<&str>), SettingsError> {
    const BAD_HOST: SettingsError = SettingsError("Endpoint host is not valid.");
    if let Some(rest) = authority.strip_prefix("[::1]") {
        return match rest.strip_prefix(':') {
            Some(port) => Ok(("[::1]", Some(port))),
            None if rest.is_empty() => Ok(("[::1]", None)),
            None => Err(BAD_HOST),
        };
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-.".contains(&byte))
    {
        return Err(BAD_HOST);
    }
    Ok((host, port))
}

/// A dotted DNS name whose last label starts with a letter, which excludes IP
/// literals in any notation.
fn is_public_name(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() >= 2
        && labels.iter().all(|label| !label.is_empty())
        && labels
            .last()
            .and_then(|label| label.bytes().next())
            .is_some_and(|byte| byte.is_ascii_lowercase())
        && !matches!(labels.last(), Some(&("localhost" | "local" | "internal")))
}
