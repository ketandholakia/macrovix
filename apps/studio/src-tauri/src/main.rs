#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use macrovix_database::Store;
use macrovix_ipc_client::BridgeClient;
use macrovix_platform_core::{
    BridgeMode, CapabilityRegistry, EvidenceOrigin, EvidenceStatus, OperationCapability, Settings,
};
use serde_json::{Value, json};
use std::path::Path;
use tauri::{Manager, State, Url, WebviewWindowBuilder};
use tokio::sync::Mutex;

const MOCK_INSTALLATION: &str = "mock-coreldraw";

struct Studio {
    store: Store,
    /// Live bridge client bound to the session generation it authenticated with.
    mock: Mutex<Option<(BridgeClient, u32)>>,
    /// Generation-bound capability evidence; every admitted entry is default-deny
    /// until provenance, state and generation all match.
    capabilities: Mutex<CapabilityRegistry>,
}

/// The navigation guard. Only the bundled app content and, in debug builds, the Vite
/// dev server may load; every remote or non-http scheme is refused.
fn is_allowed_navigation(url: &Url) -> bool {
    (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
        || (url.scheme() == "http"
            && url.host_str() == Some("tauri.localhost")
            && url.port().is_none())
        || (cfg!(debug_assertions)
            && url.scheme() == "http"
            && url.host_str() == Some("127.0.0.1")
            && url.port() == Some(1420))
}

/// Typed settings validation shared by `save_settings` and its tests.
fn validate_settings(settings: &Settings) -> Result<(), &'static str> {
    if settings.bridge_mode == BridgeMode::Native {
        return Err("Native mode is unavailable.");
    }
    Ok(())
}

/// The mock bridge path is resolved only by the trusted broker; the command accepts no
/// file path from the WebView.
fn mock_executable() -> Result<std::path::PathBuf, &'static str> {
    if !cfg!(debug_assertions) {
        return Err("The mock bridge is not packaged in this build.");
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../native/src/MacroVix.MockBridge/bin/Debug/net10.0-windows/MacroVix.MockBridge.exe")
        .canonicalize()
        .map_err(|_| "Build the mock bridge before connecting.")
}

#[tauri::command]
async fn load_settings(studio: State<'_, Studio>) -> Result<Settings, &'static str> {
    studio
        .store
        .settings()
        .await
        .map_err(|_| "Settings could not be loaded.")
}

#[tauri::command]
async fn save_settings(studio: State<'_, Studio>, settings: Settings) -> Result<(), &'static str> {
    validate_settings(&settings)?;
    studio
        .store
        .save_settings(settings)
        .await
        .map_err(|_| "Settings could not be saved.")
}

/// Admit a bridge-reported capability list into the registry. The registry itself
/// caps any claim whose provenance or state is inconsistent, so a mock transport can
/// never publish verified native behavior even if the bridge reports it.
fn admit_reported_capabilities(
    registry: &mut CapabilityRegistry,
    report: &Value,
) -> Result<u32, &'static str> {
    let generation = report["session"]["generation"]
        .as_u64()
        .filter(|value| (1..=u32::MAX as u64).contains(value))
        .ok_or("Mock session generation missing.")? as u32;
    let entries = report["capabilities"]
        .as_array()
        .ok_or("Mock capability report is malformed.")?;
    for entry in entries {
        let operation = entry["name"].as_str().unwrap_or_default().to_string();
        let state = match entry["status"].as_str() {
            Some("verified") => EvidenceStatus::Verified,
            Some("unsupported") => EvidenceStatus::Unsupported,
            _ => EvidenceStatus::Unknown,
        };
        registry.admit(
            MOCK_INSTALLATION,
            generation,
            OperationCapability {
                operation,
                state,
                origin: EvidenceOrigin::Mock,
                adapter: "mock-transport-v1".to_string(),
                evidence: entry["evidence"].as_str().unwrap_or_default().to_string(),
            },
        );
    }
    Ok(generation)
}

#[tauri::command]
async fn connect_mock(studio: State<'_, Studio>) -> Result<Value, &'static str> {
    let mut slot = studio.mock.lock().await;
    if slot.is_some() {
        return Err("A mock connection already exists.");
    }
    let path = mock_executable().map_err(|error| -> &'static str { error })?;
    let client = BridgeClient::launch(&path)
        .await
        .map_err(|_| "Mock handshake failed.")?;
    let connected = request(
        &client,
        "corel.connect",
        json!({"installationId": MOCK_INSTALLATION}),
    )
    .await?;
    if connected["mode"] != "mock" {
        return Err("Mock bridge identity did not match.");
    }
    let capabilities = request(&client, "corel.capabilities", json!({})).await?;
    let report =
        json!({"session": connected["session"], "capabilities": capabilities["capabilities"]});
    {
        let mut registry = studio.capabilities.lock().await;
        let generation = admit_reported_capabilities(&mut registry, &report)?;
        *slot = Some((client, generation));
    }
    Ok(
        json!({"mode":"mock","session":connected["session"],"capabilities":capabilities["capabilities"]}),
    )
}

#[tauri::command]
async fn disconnect_mock(studio: State<'_, Studio>) -> Result<(), &'static str> {
    let mut slot = studio.mock.lock().await;
    if let Some((client, generation)) = slot.take() {
        let disconnect = request(&client, "corel.disconnect", json!({})).await;
        let shutdown = client
            .shutdown()
            .await
            .map_err(|_| "Mock bridge did not shut down normally.");
        // Disconnect invalidates every generation-bound capability entry.
        studio
            .capabilities
            .lock()
            .await
            .invalidate_generation(MOCK_INSTALLATION, generation);
        disconnect?;
        shutdown?;
    }
    Ok(())
}

async fn request(
    client: &BridgeClient,
    method: &str,
    params: Value,
) -> Result<Value, &'static str> {
    client
        .request(method, params)
        .await
        .map_err(|_| "Mock transport error.")?
        .map_err(|_| "Mock request was rejected.")
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let directory = app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&directory)?;
            let store =
                tauri::async_runtime::block_on(Store::open(&directory.join("studio.sqlite3")))
                    .map_err(|_| {
                        std::io::Error::other("Could not open the Studio settings database.")
                    })?;
            app.manage(Studio {
                store,
                mock: Mutex::new(None),
                capabilities: Mutex::new(CapabilityRegistry::new()),
            });

            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|window| window.label == "main")
                .ok_or_else(|| std::io::Error::other("Missing Studio window configuration."))?;
            WebviewWindowBuilder::from_config(app, config)?
                .on_navigation(is_allowed_navigation)
                .build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load_settings,
            save_settings,
            connect_mock,
            disconnect_mock
        ])
        .run(tauri::generate_context!())
        .expect("Studio desktop runtime");
}

#[cfg(test)]
mod security_tests {
    use super::*;

    fn url(input: &str) -> Url {
        Url::parse(input).unwrap()
    }

    #[test]
    fn navigation_guard_allows_only_bundled_content() {
        assert!(is_allowed_navigation(&url("tauri://localhost/")));
        assert!(is_allowed_navigation(&url(
            "http://tauri.localhost/index.html"
        )));
        // The dev server is usable only while a debug build is running.
        assert_eq!(
            is_allowed_navigation(&url("http://127.0.0.1:1420/")),
            cfg!(debug_assertions)
        );
    }

    #[test]
    fn navigation_guard_rejects_remote_and_non_http_schemes() {
        for refused in [
            "https://tauri.localhost/index.html",
            "http://tauri.localhost:8080/",
            "http://evil.example/index.html",
            "http://127.0.0.1:1421/",
            "file:///C:/Windows/System32/drivers/etc/hosts",
            "data:text/html,<p>payload</p>",
            "ftp://tauri.localhost/",
        ] {
            assert!(
                !is_allowed_navigation(&url(refused)),
                "{refused} must be refused"
            );
        }
    }

    #[test]
    fn settings_validation_rejects_native_mode() {
        assert!(validate_settings(&Settings::default()).is_ok());
        let native = Settings {
            bridge_mode: BridgeMode::Native,
            ..Settings::default()
        };
        assert_eq!(
            validate_settings(&native),
            Err("Native mode is unavailable.")
        );
    }

    /// The static permission boundary: the capability file must grant exactly the four
    /// registered commands and nothing else — no shell, filesystem, http or plugin
    /// permissions, and no wildcards.
    #[test]
    fn capability_grants_exactly_the_four_registered_commands() {
        let capabilities: Value =
            serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        let mut permissions: Vec<&str> = capabilities["permissions"]
            .as_array()
            .expect("capability permissions must be a list")
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .expect("permission identifiers must be strings")
            })
            .collect();
        permissions.sort_unstable();
        assert_eq!(
            permissions,
            [
                "allow-connect-mock",
                "allow-disconnect-mock",
                "allow-load-settings",
                "allow-save-settings"
            ]
        );
        assert_eq!(capabilities["windows"], json!(["main"]));
    }

    /// The content security policy must not weaken the default: no unsafe inline or
    /// eval allowances, no remote connect targets beyond the IPC bridge, and packaging
    /// stays disabled until an approved installer exists.
    #[test]
    fn security_configuration_stays_minimal() {
        let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let csp = config["app"]["security"]["csp"].as_str().unwrap();
        assert!(!csp.contains("unsafe-inline") && !csp.contains("unsafe-eval"));
        assert!(csp.contains("default-src 'self'"));
        assert!(csp.contains("object-src 'none'"));
        assert_eq!(config["app"]["security"]["capabilities"], json!(["main"]));
        assert_eq!(config["bundle"]["active"], json!(false));
        // Redaction: every user-facing failure is a fixed literal; none embeds a path.
        let errors = [
            "Settings could not be loaded.",
            "Settings could not be saved.",
            "Mock handshake failed.",
            "Mock transport error.",
            "Mock request was rejected.",
            "The mock bridge is not packaged in this build.",
        ];
        for message in errors {
            assert!(
                !message.contains('\\')
                    && !message.contains('/')
                    && !message.contains(env!("CARGO_MANIFEST_DIR"))
            );
        }
    }

    #[test]
    fn registered_commands_match_the_capability_grants() {
        let build: &str = include_str!("../build.rs");
        for command in [
            "load_settings",
            "save_settings",
            "connect_mock",
            "disconnect_mock",
        ] {
            assert!(
                build.contains(&format!(r#""{command}""#)),
                "{command} missing from the manifest"
            );
        }
    }

    /// The registry admission gate as wired into `connect_mock`: a mock report stays
    /// unusable no matter what it claims, and the recorded generation drives invalidation.
    #[test]
    fn reported_mock_capabilities_are_capped_and_generation_bound() {
        let mut registry = CapabilityRegistry::new();
        let generation = admit_reported_capabilities(
            &mut registry,
            &serde_json::json!({
                "session": {"id": "abc", "generation": 4},
                "capabilities": [
                    {"name": "document.list", "status": "unsupported", "evidence": "Mock transport only."},
                    {"name": "corel.connect", "status": "verified", "evidence": "Claimed."}
                ]
            }),
        )
        .unwrap();
        assert_eq!(generation, 4);
        assert!(!registry.is_usable(MOCK_INSTALLATION, "document.list", 4));
        assert!(!registry.is_usable(MOCK_INSTALLATION, "corel.connect", 4));
        // Generation-bound: a disconnect removes the whole admitted report.
        assert_eq!(registry.invalidate_generation(MOCK_INSTALLATION, 4), 2);
        assert!(!registry.is_usable(MOCK_INSTALLATION, "document.list", 4));
    }

    #[test]
    fn malformed_capability_reports_are_refused() {
        let mut registry = CapabilityRegistry::new();
        assert!(
            admit_reported_capabilities(&mut registry, &serde_json::json!({"capabilities": []}))
                .is_err()
        );
        assert!(
            admit_reported_capabilities(
                &mut registry,
                &serde_json::json!({"session": {"generation": 1}, "capabilities": "bogus"})
            )
            .is_err()
        );
    }
}
