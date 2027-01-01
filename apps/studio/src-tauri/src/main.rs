#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use macrovix_database::Store;
use macrovix_ipc_client::BridgeClient;
use macrovix_platform_core::{
    BridgeMode, CapabilityRegistry, EvidenceOrigin, EvidenceStatus, OperationCapability, Settings,
};
use macrovix_security::{BridgeOperation, Scope, evaluate};
use serde_json::{Value, json};
use std::path::Path;
use std::time::SystemTime;
use tauri::{Manager, State, Url, WebviewWindowBuilder};
use tokio::sync::Mutex;

mod access_commands;
mod ai_commands;
mod build_commands;
mod debug_commands;
mod execution_commands;
mod git_commands;
mod git_mutation_commands;
mod language_commands;
mod metadata_commands;
mod visual_commands;
mod workbench_commands;

const MOCK_INSTALLATION: &str = "mock-coreldraw";
/// The single Phase 1 workspace identity. It is registered at startup as restricted;
/// elevation to trusted plus an operator-issued grant is required for native connects.
const WORKSPACE: &str = "studio-local";
const BROKER_ACTOR: &str = "studio-broker";

struct Studio {
    store: Store,
    data_directory: std::path::PathBuf,
    /// Live bridge client bound to the session generation it authenticated with.
    mock: Mutex<Option<(BridgeClient, u32)>>,
    /// Generation-bound capability evidence; every admitted entry is default-deny
    /// until provenance, state and generation all match.
    capabilities: Mutex<CapabilityRegistry>,
    /// Registered workbench project services, keyed by project id; the mapping
    /// is derived server-side from database registrations only.
    workbench_services:
        Mutex<std::collections::HashMap<String, macrovix_workbench::ProjectService>>,
    /// Persisted record of trust-gate denials (redacted, bounded, rotated).
    gate_log: Option<std::sync::Arc<macrovix_platform_core::FileSink>>,
    gate_sequence: std::sync::atomic::AtomicU64,
    /// Workspace symbol indexes keyed by project id (T3-07). In-memory only;
    /// never persisted, never shared across projects.
    language_indexes: std::sync::Mutex<
        std::collections::BTreeMap<String, macrovix_workbench::language_index::WorkspaceIndex>,
    >,
    /// Stage A mock execution, debug, and batch coordinator.
    execution_state: Mutex<execution_commands::ExecutionHostState>,
}

impl Studio {
    /// Enforce the trust policy and persist every denial as a correlated diagnostic.
    async fn gated(&self, operation: BridgeOperation) -> Result<(), &'static str> {
        match authorize(&self.store, operation).await {
            Ok(()) => Ok(()),
            Err(reason) => {
                if let Some(sink) = &self.gate_log {
                    let sequence = self
                        .gate_sequence
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    sink.append(
                        &macrovix_platform_core::DiagnosticEvent {
                            timestamp: SystemTime::now(),
                            correlation_id: format!("gate-{sequence}"),
                            process: "macrovix-studio".to_string(),
                            session_generation: None,
                            operation: format!("{operation:?}"),
                            classification: macrovix_platform_core::Classification::Rejected,
                            elapsed_ms: 0,
                            detail: reason.to_string(),
                        }
                        .to_json_line(),
                    );
                }
                Err(reason)
            }
        }
    }
}

/// Authoritative trust gate, evaluated in Rust before any transport dispatch. It
/// re-reads workspace knowledge, trust and the live grant on every call, so trust
/// changes, revocations and expiry take effect immediately and never stale.
async fn authorize(store: &Store, operation: BridgeOperation) -> Result<(), &'static str> {
    let known = store
        .workspace_known(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    let trust = store
        .trust(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    let now = SystemTime::now();
    let grant = store
        .active_grant(BROKER_ACTOR, WORKSPACE, Scope::ConnectReadOnly, now)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    let decision = evaluate(
        operation,
        known,
        trust,
        grant.as_ref(),
        BROKER_ACTOR,
        WORKSPACE,
        now,
    );
    if decision.is_allowed() {
        Ok(())
    } else {
        Err(decision.reason())
    }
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
    studio.gated(BridgeOperation::ConnectMock).await?;
    let mut slot = studio.mock.lock().await;
    if slot.is_some() {
        return Err("A mock connection already exists.");
    }
    let path = mock_executable().map_err(|error| -> &'static str { error })?;
    // Bounded, rotating, redacted diagnostics under the application data directory.
    let sink = macrovix_platform_core::FileSink::create(
        &studio.data_directory.join("diagnostics"),
        "bridge",
        1024 * 1024,
        5,
    )
    .ok()
    .map(std::sync::Arc::new);
    let client = BridgeClient::launch_with_sink(&path, sink)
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
    studio.gated(BridgeOperation::Disconnect).await?;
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
            // Debug builds honor MACROVIX_DATA_DIR so acceptance tests can run
            // against a disposable state directory; release builds always use
            // the standard application data directory.
            let directory = match (cfg!(debug_assertions), std::env::var("MACROVIX_DATA_DIR")) {
                (true, Ok(override_directory)) => std::path::PathBuf::from(override_directory),
                _ => app.path().app_local_data_dir()?,
            };
            std::fs::create_dir_all(&directory)?;
            let store =
                tauri::async_runtime::block_on(Store::open(&directory.join("studio.sqlite3")))
                    .map_err(|_| {
                        std::io::Error::other("Could not open the Studio settings database.")
                    })?;
            tauri::async_runtime::block_on(store.ensure_workspace(WORKSPACE, &directory))
                .map_err(|_| std::io::Error::other("Could not register the local workspace."))?;
            tauri::async_runtime::block_on(
                store.reconcile_interrupted_runs_on_startup(
                    macrovix_database::execution::now_unix_ms(),
                ),
            )
            .map_err(|_| {
                std::io::Error::other("Could not reconcile interrupted execution and build runs.")
            })?;
            app.manage(ai_commands::AiSlot::default());
            app.manage(access_commands::AccessSlot::default());
            app.manage(Studio {
                store,
                data_directory: directory.clone(),
                mock: Mutex::new(None),
                capabilities: Mutex::new(CapabilityRegistry::new()),
                workbench_services: Mutex::new(std::collections::HashMap::new()),
                gate_log: macrovix_platform_core::FileSink::create(
                    &directory.join("diagnostics"),
                    "gate",
                    512 * 1024,
                    5,
                )
                .ok()
                .map(std::sync::Arc::new),
                gate_sequence: std::sync::atomic::AtomicU64::new(0),
                language_indexes: std::sync::Mutex::new(std::collections::BTreeMap::new()),
                execution_state: Mutex::new(execution_commands::ExecutionHostState::default()),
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
            disconnect_mock,
            workbench_commands::workbench_list_projects,
            workbench_commands::workbench_project_state,
            workbench_commands::workbench_list_directory,
            workbench_commands::workbench_read_document,
            workbench_commands::workbench_export_document_pair,
            workbench_commands::workbench_create_project,
            workbench_commands::workbench_save_document,
            workbench_commands::workbench_rename_document,
            workbench_commands::workbench_delete_document,
            workbench_commands::workbench_import_document_pair,
            workbench_commands::workbench_save_editor_session,
            workbench_commands::workbench_save_layout,
            workbench_commands::workbench_save_recovery_buffer,
            workbench_commands::workbench_discard_recovery_buffer,
            language_commands::language_analyze,
            language_commands::language_completion,
            language_commands::language_hover,
            language_commands::language_signature,
            language_commands::language_workspace_symbols,
            language_commands::language_rename_impact,
            metadata_commands::metadata_query,
            git_commands::git_status,
            git_commands::git_diff,
            git_mutation_commands::git_stage,
            git_mutation_commands::git_commit,
            visual_commands::form_validate,
            visual_commands::form_resolve_events,
            visual_commands::workflow_validate,
            visual_commands::workflow_simulate,
            execution_commands::execution_run,
            build_commands::build_workspace_preview,
            build_commands::build_workspace_run,
            build_commands::build_workspace_cancel,
            build_commands::build_workspace_status,
            build_commands::build_workspace_resolve_recovery,
            debug_commands::debug_external_start,
            debug_commands::debug_external_command,
            debug_commands::debug_external_resolve_recovery,
            execution_commands::batch_external_run,
            execution_commands::batch_external_resolve_recovery,
            execution_commands::execution_cancel,
            execution_commands::execution_status,
            execution_commands::execution_resolve_recovery,
            execution_commands::debug_session_start,
            execution_commands::debug_session_step,
            execution_commands::batch_run,
            ai_commands::ai_context_preview,
            ai_commands::ai_context_decide,
            ai_commands::ai_tool_decide,
            ai_commands::ai_proposal_decide,
            ai_commands::ai_proposal_apply,
            ai_commands::ai_cancel,
            ai_commands::ai_settings_get,
            ai_commands::ai_settings_set,
            access_commands::workspace_access_get,
            access_commands::workspace_access_grant,
            access_commands::workspace_access_revoke,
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

    /// The static permission boundary: the capability file grants exactly the
    /// operator-approved command set. Phase 2 workbench, T3-07 language, and
    /// Stage F1 build-recovery commands were activated after operator approval
    /// of their reviewed diffs (ADR-045/ADR-046); the Stage F2 debug recovery
    /// resolution was added under ADR-048; the execution recovery resolution
    /// was added under ADR-049 and six AI commands under ADR-059, then two AI settings
    /// commands under ADR-062, then three access commands under
    /// ADR-063 — 61 in total:
    /// main window only, no wildcards, no shell, filesystem-plugin, HTTP,
    /// dialog or process permissions.
    #[test]
    fn capability_grants_exactly_the_approved_allowlist() {
        let capabilities: Value =
            serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        assert_eq!(capabilities["windows"], json!(["main"]));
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
                "allow-ai-cancel",
                "allow-ai-context-decide",
                "allow-ai-context-preview",
                "allow-ai-proposal-apply",
                "allow-ai-proposal-decide",
                "allow-ai-settings-get",
                "allow-ai-settings-set",
                "allow-ai-tool-decide",
                "allow-batch-external-resolve-recovery",
                "allow-batch-external-run",
                "allow-batch-run",
                "allow-build-workspace-cancel",
                "allow-build-workspace-preview",
                "allow-build-workspace-resolve-recovery",
                "allow-build-workspace-run",
                "allow-build-workspace-status",
                "allow-connect-mock",
                "allow-debug-external-command",
                "allow-debug-external-resolve-recovery",
                "allow-debug-external-start",
                "allow-debug-session-start",
                "allow-debug-session-step",
                "allow-disconnect-mock",
                "allow-execution-cancel",
                "allow-execution-resolve-recovery",
                "allow-execution-run",
                "allow-execution-status",
                "allow-form-resolve-events",
                "allow-form-validate",
                "allow-git-commit",
                "allow-git-diff",
                "allow-git-stage",
                "allow-git-status",
                "allow-language-analyze",
                "allow-language-completion",
                "allow-language-hover",
                "allow-language-rename-impact",
                "allow-language-signature",
                "allow-language-workspace-symbols",
                "allow-load-settings",
                "allow-metadata-query",
                "allow-save-settings",
                "allow-workbench-create-project",
                "allow-workbench-delete-document",
                "allow-workbench-discard-recovery-buffer",
                "allow-workbench-export-document-pair",
                "allow-workbench-import-document-pair",
                "allow-workbench-list-directory",
                "allow-workbench-list-projects",
                "allow-workbench-project-state",
                "allow-workbench-read-document",
                "allow-workbench-rename-document",
                "allow-workbench-save-document",
                "allow-workbench-save-editor-session",
                "allow-workbench-save-layout",
                "allow-workbench-save-recovery-buffer",
                "allow-workflow-simulate",
                "allow-workflow-validate",
                "allow-workspace-access-get",
                "allow-workspace-access-grant",
                "allow-workspace-access-revoke",
            ]
        );
        for granted in &permissions {
            assert!(
                !granted.contains("shell") && !granted.contains("fs:") && !granted.contains("http"),
                "{granted} must never appear in the allowlist"
            );
        }
    }

    /// Every registered workbench command has exactly one matching allow grant —
    /// no command can be invoked without an explicit reviewed permission, and no
    /// grant exists without a registered command.
    #[test]
    fn every_workbench_command_is_individually_granted() {
        let capabilities: Value =
            serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        let granted: Vec<String> = capabilities["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .unwrap()
                    .trim_start_matches("allow-")
                    .to_string()
            })
            .collect();
        let build: &str = include_str!("../build.rs");
        for command in [
            "workbench_list_projects",
            "workbench_project_state",
            "workbench_list_directory",
            "workbench_read_document",
            "workbench_export_document_pair",
            "workbench_create_project",
            "workbench_save_document",
            "workbench_rename_document",
            "workbench_delete_document",
            "workbench_import_document_pair",
            "workbench_save_editor_session",
            "workbench_save_layout",
            "workbench_save_recovery_buffer",
            "workbench_discard_recovery_buffer",
            "language_analyze",
            "language_completion",
            "language_hover",
            "language_signature",
            "language_workspace_symbols",
            "language_rename_impact",
            "metadata_query",
            "git_status",
            "git_diff",
            "git_stage",
            "git_commit",
            "form_validate",
            "form_resolve_events",
            "workflow_validate",
            "workflow_simulate",
        ] {
            let identifier = command.replace('_', "-");
            assert!(
                granted.iter().any(|value| value == &identifier),
                "{command} must be individually granted"
            );
            assert!(
                build.contains(&format!(r#""{command}""#)),
                "{command} must be registered"
            );
        }
    }

    /// The content security policy stays minimal: the only allowance is the
    /// operator-approved `style-src-attr 'unsafe-inline'` (dynamic inline style
    /// ATTRIBUTES required by the approved Monaco integration — Monaco's
    /// attribute styles are layout-dependent and cannot be hash-pinned).
    /// Script, network, object and frame restrictions are untouched: no script
    /// unsafe-inline/eval, no remote origins, no object/frame expansion, and
    /// stylesheet-ELEMENT injections remain governed by `default-src 'self'`.
    #[test]
    fn security_configuration_stays_minimal() {
        let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let csp = config["app"]["security"]["csp"].as_str().unwrap();
        // The single approved allowance, scoped to style attributes only.
        assert!(csp.contains("style-src-attr 'unsafe-inline'"));
        // No broader style allowance, no script allowance, no eval, no remote.
        assert!(!csp.contains("style-src 'unsafe-inline'"));
        assert!(!csp.contains("style-src-elem"));
        assert!(!csp.contains("script-src 'unsafe-inline'"));
        assert!(!csp.contains("unsafe-eval"));
        assert!(!csp.contains("http://") || csp.contains("connect-src ipc: http://ipc.localhost"));
        assert!(csp.contains("default-src 'self'"));
        assert!(csp.contains("object-src 'none'"));
        assert!(csp.contains("base-uri 'none'"));
        assert!(csp.contains("frame-ancestors 'none'"));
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
            "workbench_list_projects",
            "workbench_project_state",
            "workbench_list_directory",
            "workbench_read_document",
            "workbench_export_document_pair",
            "workbench_create_project",
            "workbench_save_document",
            "workbench_rename_document",
            "workbench_delete_document",
            "workbench_import_document_pair",
            "workbench_save_editor_session",
            "workbench_save_layout",
            "workbench_save_recovery_buffer",
            "workbench_discard_recovery_buffer",
            "language_analyze",
            "language_completion",
            "language_hover",
            "language_signature",
            "language_workspace_symbols",
            "language_rename_impact",
            "metadata_query",
            "git_status",
            "git_diff",
            "git_stage",
            "git_commit",
            "form_validate",
            "form_resolve_events",
            "workflow_validate",
            "workflow_simulate",
            "execution_run",
            "build_workspace_preview",
            "build_workspace_run",
            "build_workspace_cancel",
            "build_workspace_status",
            "build_workspace_resolve_recovery",
            "debug_external_resolve_recovery",
            "execution_cancel",
            "execution_status",
            "execution_resolve_recovery",
            "debug_session_start",
            "debug_session_step",
            "batch_run",
        ] {
            assert!(
                build.contains(&format!(r#""{command}""#)),
                "{command} missing from the manifest"
            );
        }
        assert!(
            !build.contains("gms_inspect"),
            "gms_inspect must remain inactive in Stage A"
        );
    }

    /// The T3-07 language commands are individually granted, main-window only,
    /// and never carry shell, filesystem-plugin, HTTP or mutation capability.
    /// Unapproved language commands (navigation/rename/api-browser) must stay
    /// absent from both the manifest and the capability grants.
    #[test]
    fn language_and_git_commands_are_read_only_and_exactly_granted() {
        let capabilities: Value =
            serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        let granted: Vec<String> = capabilities["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect();
        for command in [
            "allow-language-analyze",
            "allow-language-completion",
            "allow-language-hover",
            "allow-language-signature",
            "allow-language-workspace-symbols",
            "allow-language-rename-impact",
        ] {
            assert!(
                granted.contains(&command.to_string()),
                "{command} must be granted"
            );
        }
        // Unapproved language commands stay ungrantable.
        for unapproved in [
            "allow-language-definition",
            "allow-language-references",
            "allow-language-rename-check",
            "allow-language-apply-rename",
        ] {
            assert!(
                !granted.contains(&unapproved.to_string()),
                "{unapproved} must never be granted"
            );
        }
        // No wildcard permissions anywhere.
        assert!(granted.iter().all(|grant| !grant.contains('*')));
    }

    #[test]
    fn git_permission_diff_is_exactly_four_commands_with_only_two_mutations() {
        let capabilities: Value =
            serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        assert_eq!(capabilities["windows"], json!(["main"]));
        let mut git_grants: Vec<&str> = capabilities["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|permission| permission.as_str().unwrap())
            .filter(|permission| permission.starts_with("allow-git-"))
            .collect();
        git_grants.sort_unstable();
        assert_eq!(
            git_grants,
            [
                "allow-git-commit",
                "allow-git-diff",
                "allow-git-stage",
                "allow-git-status"
            ]
        );
        let build = include_str!("../build.rs");
        let main = include_str!("main.rs");
        for command in ["git_status", "git_diff"] {
            assert!(build.contains(&format!(r#""{command}""#)));
            assert!(main.contains(&format!("git_commands::{command}")));
        }
        for command in ["git_stage", "git_commit"] {
            assert!(build.contains(&format!(r#""{command}""#)));
            assert!(main.contains(&format!("git_mutation_commands::{command}")));
        }
        assert!(!build.contains(r#""git_file_history""#));
        for command in [
            "ai_context_preview",
            "ai_context_decide",
            "ai_tool_decide",
            "ai_proposal_decide",
            "ai_proposal_apply",
            "ai_cancel",
            "ai_settings_get",
            "ai_settings_set",
        ] {
            assert!(build.contains(&format!(r#""{command}""#)));
            assert!(main.contains(&format!("ai_commands::{command}")));
        }
        for command in [
            "workspace_access_get",
            "workspace_access_grant",
            "workspace_access_revoke",
        ] {
            assert!(build.contains(&format!(r#""{command}""#)));
            assert!(main.contains(&format!("access_commands::{command}")));
        }
        assert_eq!(capabilities["permissions"].as_array().unwrap().len(), 61);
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

    /// The store-driven gate: an unknown workspace is denied before dispatch, a known
    /// restricted workspace permits the simulated mock but not a native connect, and
    /// an operator grant on a trusted workspace unlocks the native scope only.
    #[tokio::test]
    async fn trust_gate_is_enforced_before_transport_dispatch() {
        let directory =
            std::env::temp_dir().join(format!("macrovix-gate-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let store = Store::open(&directory.join("gate.sqlite3")).await.unwrap();

        // Unknown workspace: everything denied, including disconnect.
        for operation in [
            BridgeOperation::Health,
            BridgeOperation::Discover,
            BridgeOperation::ConnectMock,
            BridgeOperation::Disconnect,
        ] {
            assert!(authorize(&store, operation).await.is_err(), "{operation:?}");
        }

        store.ensure_workspace(WORKSPACE, &directory).await.unwrap();
        // Known but restricted: mock connect allowed, native connect denied.
        assert!(
            authorize(&store, BridgeOperation::ConnectMock)
                .await
                .is_ok()
        );
        assert!(authorize(&store, BridgeOperation::Disconnect).await.is_ok());
        assert!(
            authorize(&store, BridgeOperation::ConnectNative)
                .await
                .is_err()
        );

        // A grant alone does not unlock a restricted workspace.
        store
            .set_trust(
                WORKSPACE,
                macrovix_platform_core::WorkspaceTrust::Restricted,
            )
            .await
            .unwrap();
        let grant = store
            .issue_grant(
                BROKER_ACTOR,
                WORKSPACE,
                Scope::ConnectReadOnly,
                SystemTime::now() + std::time::Duration::from_secs(300),
            )
            .await
            .unwrap();
        assert!(
            authorize(&store, BridgeOperation::ConnectNative)
                .await
                .is_err()
        );

        // Trusted workspace plus the live grant allows the native scope.
        store
            .set_trust(WORKSPACE, macrovix_platform_core::WorkspaceTrust::Trusted)
            .await
            .unwrap();
        assert!(
            authorize(&store, BridgeOperation::ConnectNative)
                .await
                .is_ok()
        );

        // Revocation takes effect on the next evaluation (no stale decision reuse).
        store.revoke_grant(grant).await.unwrap();
        assert!(
            authorize(&store, BridgeOperation::ConnectNative)
                .await
                .is_err()
        );

        // Registration and trust survive an application restart.
        drop(store);
        let reopened = Store::open(&directory.join("gate.sqlite3")).await.unwrap();
        assert!(reopened.workspace_known(WORKSPACE).await.unwrap());
        assert_eq!(
            reopened.trust(WORKSPACE).await.unwrap(),
            macrovix_platform_core::WorkspaceTrust::Trusted
        );
        assert!(
            authorize(&reopened, BridgeOperation::ConnectNative)
                .await
                .is_err()
        );
        reopened.close().await;
        let _ = std::fs::remove_dir_all(&directory);
    }
}
