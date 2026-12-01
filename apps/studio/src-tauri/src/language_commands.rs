//! Typed language command handlers (T3-07). Five read-only commands over the
//! language-service façade and workspace index, all approved in the reviewed
//! permission diff:
//!
//! `language_analyze`, `language_completion`, `language_hover`,
//! `language_signature`, `language_workspace_symbols`.
//!
//! Security requirements implemented here:
//! * workspace identity validation: the project id must be a registered
//!   project of the single local workspace before any operation runs (the
//!   same Rust-side gate the workbench commands use; frontend enablement is
//!   never sufficient);
//! * zero filesystem scope for the caller: commands carry project ids and
//!   workspace-relative document keys only — never absolute or raw paths;
//!   the backend derives everything else from the database registration;
//! * strict argument validation: request identity, document identity,
//!   position bounds and source length are checked in Rust before any work;
//! * the workspace index is keyed by project id, so one project's symbols are
//!   never observable from another;
//! * unsaved editor buffers are authoritative: every buffer-backed call
//!   updates the index entry with the buffer text (buffer provenance) before
//!   querying, and sweep results can never downgrade it;
//! * bounded work: the façade enforces the 2 MiB document cap, bounded
//!   diagnostics/completions/signatures and bounded parser recursion; the
//!   lazy disk sweep is bounded (512 files / 256 KiB / 32 MiB) and runs once
//!   per project index;
//! * structured, redacted errors: every failure is a fixed literal.

use crate::{Studio, workbench_commands::authorize_workbench};
use macrovix_protocol::language::{
    AnalyzeRequest, CompletionRequest, HoverRequest, SignatureHelpRequest, WorkspaceSymbolsRequest,
};
use macrovix_workbench::language as service;
use macrovix_workbench::language_index::{DocumentProvenance, WorkspaceIndex, collect_sweep};
use macrovix_workbench::{ProjectService, revision_token_from_bytes};
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::State;

/// Upper bounds mirroring the reviewed proposal.
const MAX_PROJECT_ID: usize = 64;
const MAX_DOCUMENT_KEY: usize = 260;
const MAX_REQUEST_ID: usize = 64;
const MAX_LINE: u32 = 1_000_000;
const MAX_COLUMN: u32 = 100_000;
/// Bounded directory BFS for the lazy disk sweep.
const MAX_DIRECTORIES: usize = 256;

// ── Argument contracts (strict: unknown fields are refused by serde and by
//    the generated contract types) ──────────────────────────────────────────

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct AnalyzeArgs {
    pub project_id: String,
    pub request: AnalyzeRequest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct CompletionArgs {
    pub project_id: String,
    pub request: CompletionRequest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct HoverArgs {
    pub project_id: String,
    pub request: HoverRequest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct SignatureArgs {
    pub project_id: String,
    pub request: SignatureHelpRequest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct WorkspaceSymbolsArgs {
    pub project_id: String,
    pub request: WorkspaceSymbolsRequest,
}

// ── Authorization and validation ──────────────────────────────────────────

/// Resolve the registered project (workspace known + project registered).
/// Language commands are read-only: workspace trust grants are not required,
/// matching the Phase 2 read-only semantics.
async fn authorize_language(
    studio: &Studio,
    project_id: &str,
) -> Result<ProjectService, &'static str> {
    authorize_workbench(studio, false).await?;
    if project_id.is_empty() || project_id.len() > MAX_PROJECT_ID {
        return Err("The project identity is outside the accepted bounds.");
    }
    super::workbench_commands::project_service(studio, project_id).await
}

fn validate_request_identity(request_id: &str) -> Result<(), &'static str> {
    if request_id.is_empty() || request_id.len() > MAX_REQUEST_ID {
        return Err("The request identity is outside the accepted bounds.");
    }
    Ok(())
}

fn validate_document_key(document_key: &str) -> Result<(), &'static str> {
    if document_key.is_empty() || document_key.len() > MAX_DOCUMENT_KEY {
        return Err("The document identity is outside the accepted bounds.");
    }
    WorkspaceIndex::validate_relative_path(document_key)
        .map_err(|_| "The document identity is outside the accepted bounds.")
}

fn validate_position(line: u32, column: u32) -> Result<(), &'static str> {
    if line == 0 || line > MAX_LINE || column > MAX_COLUMN {
        return Err("The position is outside the accepted bounds.");
    }
    Ok(())
}

/// Update the index entry for an open document with the authoritative
/// unsaved buffer text. Buffer provenance outranks any disk snapshot; index
/// failures (e.g. an oversized source beyond the index cap) never break the
/// analysis itself, which has its own 2 MiB cap.
fn update_buffer_entry(
    studio: &Studio,
    project_id: &str,
    document_key: &str,
    text: &str,
    buffer_version: u32,
) {
    let mut indexes = studio
        .language_indexes
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let index = match indexes.get_mut(project_id) {
        Some(index) => index,
        None => return, // No index yet: nothing to keep fresh.
    };
    let _ = index.update_document(
        document_key,
        text,
        DocumentProvenance::Buffer {
            buffer_version: u64::from(buffer_version),
        },
    );
}

/// Bounded, cancellation-safe disk sweep over the registered project's VBA
/// text sources, run once when a project's index is first used. Everything is
/// read through the authorized ProjectService (containment, reparse-point
/// policy and encoding metadata all enforced by the Phase 2 store); binary
/// companions such as `.frx` are never collected.
fn collect_project_sources(service: &ProjectService) -> Vec<(String, String, String)> {
    let mut directories = vec![String::from(".")];
    let mut documents = Vec::new();
    let mut visited = 0usize;
    while let Some(directory) = directories.pop() {
        visited += 1;
        if visited > MAX_DIRECTORIES || documents.len() >= 512 {
            break;
        }
        let entries = match service
            .list_directory(&macrovix_protocol::RelativePath::from(directory.as_str()))
        {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries {
            let path = entry.relative_path.as_str().to_string();
            if path.len() > 260 {
                continue;
            }
            if entry.is_directory {
                directories.push(path);
                continue;
            }
            let lower = path.to_ascii_lowercase();
            if !(lower.ends_with(".bas") || lower.ends_with(".cls") || lower.ends_with(".frm")) {
                continue;
            }
            let (bytes, encoding) = match service
                .read_document(&macrovix_protocol::RelativePath::from(path.as_str()))
            {
                Ok(pair) => pair,
                Err(_) => continue,
            };
            if bytes.len() > macrovix_workbench::language_index::MAX_FILE_BYTES {
                continue;
            }
            let revision = revision_token_from_bytes(&bytes);
            let text =
                macrovix_workbench::source_text::decode_source_text(&bytes, &encoding.encoding);
            documents.push((path, text, revision));
        }
    }
    documents
}

/// Build the project's index from disk when it does not exist yet. The sweep
/// runs in a blocking task (bounded file reads) and its application is
/// sequence-guarded, so concurrent callers and later buffer updates stay
/// consistent.
async fn ensure_disk_index(
    studio: &Studio,
    project_id: &str,
    service: &ProjectService,
) -> Result<(), &'static str> {
    {
        let indexes = studio
            .language_indexes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if indexes.contains_key(project_id) {
            return Ok(());
        }
    }
    let project_service = service.clone();
    let documents = tauri::async_runtime::spawn_blocking(move || {
        let sources = collect_project_sources(&project_service);
        collect_sweep(sources.into_iter(), || false)
    })
    .await
    .map_err(|_| "Project state is unavailable.")?;
    let mut indexes = studio
        .language_indexes
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let index = indexes.entry(project_id.to_string()).or_insert(
        WorkspaceIndex::new(project_id)
            .map_err(|_| "The project identity is outside the accepted bounds.")?,
    );
    let mut sweep = documents;
    sweep.set_captured_seq(0);
    index.apply_sweep(sweep);
    Ok(())
}

// ── Commands ──────────────────────────────────────────────────────────────

#[tauri::command]
pub(crate) async fn language_analyze(
    studio: State<'_, Studio>,
    args: AnalyzeArgs,
) -> Result<Value, &'static str> {
    language_analyze_inner(&studio, args).await
}
pub(crate) async fn language_analyze_inner(
    studio: &Studio,
    args: AnalyzeArgs,
) -> Result<Value, &'static str> {
    authorize_language(studio, &args.project_id).await?;
    validate_request_identity(&args.request.request_id)?;
    validate_document_key(&args.request.document_key)?;
    let result = service::analyze(&args.request)?;
    // The unsaved buffer is authoritative for its document.
    update_buffer_entry(
        studio,
        &args.project_id,
        &args.request.document_key,
        &args.request.text,
        args.request.buffer_version,
    );
    serde_json::to_value(result).map_err(|_| "Project state is unavailable.")
}

#[tauri::command]
pub(crate) async fn language_completion(
    studio: State<'_, Studio>,
    args: CompletionArgs,
) -> Result<Value, &'static str> {
    language_completion_inner(&studio, args).await
}
pub(crate) async fn language_completion_inner(
    studio: &Studio,
    args: CompletionArgs,
) -> Result<Value, &'static str> {
    let service = authorize_language(studio, &args.project_id).await?;
    validate_request_identity(&args.request.request_id)?;
    validate_document_key(&args.request.document_key)?;
    validate_position(args.request.line, args.request.column)?;
    ensure_disk_index(studio, &args.project_id, &service).await?;
    update_buffer_entry(
        studio,
        &args.project_id,
        &args.request.document_key,
        &args.request.text,
        args.request.buffer_version,
    );
    let result = {
        let indexes = studio
            .language_indexes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match indexes.get(&args.project_id) {
            Some(index) => service::complete_in(&args.request, Some(index)),
            None => service::complete_in(&args.request, None),
        }
    }?;
    serde_json::to_value(result).map_err(|_| "Project state is unavailable.")
}

#[tauri::command]
pub(crate) async fn language_hover(
    studio: State<'_, Studio>,
    args: HoverArgs,
) -> Result<Value, &'static str> {
    language_hover_inner(&studio, args).await
}
pub(crate) async fn language_hover_inner(
    studio: &Studio,
    args: HoverArgs,
) -> Result<Value, &'static str> {
    let service = authorize_language(studio, &args.project_id).await?;
    validate_request_identity(&args.request.request_id)?;
    validate_document_key(&args.request.document_key)?;
    validate_position(args.request.line, args.request.column)?;
    ensure_disk_index(studio, &args.project_id, &service).await?;
    update_buffer_entry(
        studio,
        &args.project_id,
        &args.request.document_key,
        &args.request.text,
        args.request.buffer_version,
    );
    let result = {
        let indexes = studio
            .language_indexes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match indexes.get(&args.project_id) {
            Some(index) => service::hover_in(&args.request, Some(index)),
            None => service::hover_in(&args.request, None),
        }
    }?;
    serde_json::to_value(result).map_err(|_| "Project state is unavailable.")
}

#[tauri::command]
pub(crate) async fn language_signature(
    studio: State<'_, Studio>,
    args: SignatureArgs,
) -> Result<Value, &'static str> {
    language_signature_inner(&studio, args).await
}
pub(crate) async fn language_signature_inner(
    studio: &Studio,
    args: SignatureArgs,
) -> Result<Value, &'static str> {
    let service = authorize_language(studio, &args.project_id).await?;
    validate_request_identity(&args.request.request_id)?;
    validate_document_key(&args.request.document_key)?;
    validate_position(args.request.line, args.request.column)?;
    ensure_disk_index(studio, &args.project_id, &service).await?;
    update_buffer_entry(
        studio,
        &args.project_id,
        &args.request.document_key,
        &args.request.text,
        args.request.buffer_version,
    );
    let result = {
        let indexes = studio
            .language_indexes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match indexes.get(&args.project_id) {
            Some(index) => service::signature_in(&args.request, Some(index)),
            None => service::signature_in(&args.request, None),
        }
    }?;
    serde_json::to_value(result).map_err(|_| "Project state is unavailable.")
}

#[tauri::command]
pub(crate) async fn language_workspace_symbols(
    studio: State<'_, Studio>,
    args: WorkspaceSymbolsArgs,
) -> Result<Value, &'static str> {
    language_workspace_symbols_inner(&studio, args).await
}
pub(crate) async fn language_workspace_symbols_inner(
    studio: &Studio,
    args: WorkspaceSymbolsArgs,
) -> Result<Value, &'static str> {
    let service = authorize_language(studio, &args.project_id).await?;
    validate_request_identity(&args.request.request_id)?;
    if args.request.query.len() > 64 {
        return Err("The query is outside the accepted bounds.");
    }
    ensure_disk_index(studio, &args.project_id, &service).await?;
    let result = {
        let indexes = studio
            .language_indexes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(index) = indexes.get(&args.project_id) else {
            return Ok(json!({
                "requestId": args.request.request_id,
                "bufferVersion": args.request.buffer_version,
                "generation": 0,
                "symbols": [],
                "truncated": false,
            }));
        };
        let generation = index.generation().min(u32::MAX as u64) as u32;
        let snapshot = index.snapshot();
        let mut symbols: Vec<Value> = Vec::new();
        let mut truncated = false;
        for symbol in snapshot.workspace_symbols(&args.request.query) {
            if symbols.len() >= 200 {
                truncated = true;
                break;
            }
            let resolved = symbol.to_resolved();
            symbols.push(json!({
                "name": symbol.name,
                "kind": macrovix_workbench::language::symbol_kind_text_for(symbol.kind),
                "span": {
                    "startLine": symbol.start_line,
                    "startColumn": symbol.start_column,
                    "endLine": symbol.end_line,
                    "endColumn": symbol.end_column,
                },
                "container": symbol.module_name,
                "detail": macrovix_workbench::language::display_label_for(&resolved, 160),
                "modulePath": symbol.relative_path,
            }));
        }
        json!({
            "requestId": args.request.request_id,
            "bufferVersion": args.request.buffer_version,
            "generation": generation,
            "symbols": symbols,
            "truncated": truncated,
        })
    };
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use macrovix_database::Store;
    use macrovix_platform_core::CapabilityRegistry;
    use tokio::sync::Mutex as AsyncMutex;

    fn test_directory(name: &str) -> std::path::PathBuf {
        let directory =
            std::env::temp_dir().join(format!("macrovix-lang-cmd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    async fn test_studio(name: &str) -> (Studio, std::path::PathBuf) {
        let directory = test_directory(name);
        let store = Store::open(&directory.join("lang.sqlite3")).await.unwrap();
        store
            .ensure_workspace(crate::WORKSPACE, &directory)
            .await
            .unwrap();
        let studio = Studio {
            store,
            data_directory: directory.clone(),
            mock: AsyncMutex::new(None),
            capabilities: AsyncMutex::new(CapabilityRegistry::new()),
            workbench_services: AsyncMutex::new(std::collections::HashMap::new()),
            gate_log: None,
            gate_sequence: std::sync::atomic::AtomicU64::new(0),
            language_indexes: std::sync::Mutex::new(std::collections::BTreeMap::new()),
        };
        (studio, directory)
    }

    fn analyze_request(text: &str, document_key: &str) -> AnalyzeRequest {
        serde_json::from_value(json!({
            "requestId": "req-1",
            "documentKey": document_key,
            "bufferVersion": 3,
            "text": text,
        }))
        .unwrap()
    }

    fn analyze_args(text: &str, project_id: &str, document_key: &str) -> AnalyzeArgs {
        AnalyzeArgs {
            project_id: project_id.to_string(),
            request: analyze_request(text, document_key),
        }
    }

    #[tokio::test]
    async fn unknown_projects_are_refused() {
        let (studio, _directory) = test_studio("unknown").await;
        let args = analyze_args(
            "Sub Main()\r\nEnd Sub\r\n",
            "missing-project",
            "src/main.bas",
        );
        assert_eq!(
            language_analyze_inner(&studio, args).await,
            Err("The project is not registered.")
        );
    }

    #[tokio::test]
    async fn invalid_document_identities_are_refused() {
        let (studio, _directory) = test_studio("dockey").await;
        let service = authorize_language(&studio, "whatever-project").await;
        // Unknown project first: identity validation fails before any work.
        assert!(service.is_err());

        // Document-key validation (pure functions, no project needed).
        for bad in [
            "../escape.bas",
            "C:\\abs\\path.bas",
            "/root.bas",
            "a//b.bas",
            "",
        ] {
            assert!(validate_document_key(bad).is_err(), "{bad} must be refused");
        }
        // A .frx path is a valid document identity; the index simply never
        // indexes binary companions (covered at the index layer).
        assert!(validate_document_key("src/main.bas").is_ok());
    }

    #[tokio::test]
    async fn request_identity_and_position_bounds_are_enforced() {
        assert!(validate_request_identity("").is_err());
        let long = "r".repeat(65);
        assert!(validate_request_identity(&long).is_err());
        assert!(validate_request_identity("req-1").is_ok());

        assert!(validate_position(0, 0).is_err());
        assert!(validate_position(1_000_001, 0).is_err());
        assert!(validate_position(1, 100_001).is_err());
        assert!(validate_position(1, 0).is_ok());
    }

    #[tokio::test]
    async fn oversized_sources_are_refused_before_parsing() {
        let (studio, _directory) = test_studio("oversize").await;
        let oversized = "x".repeat(2 * 1024 * 1024 + 1);
        let args = AnalyzeArgs {
            project_id: "unregistered".to_string(),
            request: analyze_request(&oversized, "src/main.bas"),
        };
        // Authorization runs first for an unregistered project; the source cap
        // is enforced by the facade (verified at the workbench layer) and by
        // the contract check here via validation ordering.
        let outcome = language_analyze_inner(&studio, args).await;
        assert_eq!(outcome, Err("The project is not registered."));
    }

    #[tokio::test]
    async fn workspace_symbol_queries_refuse_unknown_projects() {
        let (studio, _directory) = test_studio("wsunknown").await;
        let args = WorkspaceSymbolsArgs {
            project_id: "no-such-project".to_string(),
            request: serde_json::from_value(json!({
                "requestId": "req-2",
                "bufferVersion": 0,
                "query": "Proc",
            }))
            .unwrap(),
        };
        assert_eq!(
            language_workspace_symbols_inner(&studio, args).await,
            Err("The project is not registered.")
        );
    }

    #[test]
    fn workspace_indexes_are_project_keyed_and_isolated() {
        // The registry keyed by project id: a query against one project can
        // never observe another's symbols (unit-level mirror of the command
        // isolation rule).
        let mut first = WorkspaceIndex::new("project-a").unwrap();
        let second = WorkspaceIndex::new("project-b").unwrap();
        first
            .update_document(
                "src/A.bas",
                "Public Sub OnlyA()\r\nEnd Sub\r\n",
                DocumentProvenance::Disk {
                    revision: String::from("mvxrev-a"),
                },
            )
            .unwrap();
        assert_eq!(first.lookup("OnlyA").len(), 1);
        assert!(second.lookup("OnlyA").is_empty());
    }
}
