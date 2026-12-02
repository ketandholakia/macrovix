//! Typed workbench command handlers. Every filesystem operation is performed by
//! the authoritative Rust workbench service — the frontend passes project ids
//! and workspace-relative paths only, never absolute or raw filesystem paths.
//!
//! Security requirements implemented here:
//! * workspace identity validation: the project id must be a registered project
//!   of the single local workspace before any operation runs;
//! * explicit authorization: read-only commands require a known workspace;
//!   filesystem mutations additionally require workspace trust plus a live,
//!   unexpired, unrevoked `workbench_write` grant (operator-issued; the Tauri
//!   capability grant is the other, frontend-side gate and is NOT sufficient);
//! * strict argument validation: lengths, bounds and content caps are checked
//!   before touching the filesystem or database;
//! * document revision verification: saves carry the caller's last-read
//!   revision and are refused on conflict;
//! * destructive-operation confirmation: deletion requires `confirm == true`;
//! * structured, redacted error responses: every failure is a fixed literal
//!   that cannot embed paths, system details or operator data.

use crate::{BROKER_ACTOR, Studio, WORKSPACE};
use macrovix_protocol::{CreateProjectRequest, LayoutState};
use macrovix_security::{Scope, allows};
use macrovix_workbench::{ProjectService, RecoveryBufferRecord, WorkbenchStore};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::SystemTime;
use tauri::State;

/// Upper input bounds (bytes) for a single document write or pair import.
const MAX_DOCUMENT_BYTES: usize = 16 * 1024 * 1024;
const MAX_RELATIVE_PATH: usize = 1024;
const MAX_PROJECT_ID: usize = 64;

/// Authorization for workbench commands, evaluated in Rust on every call.
/// Read-only commands require a known workspace; mutations additionally
/// require workspace trust plus a live `workbench_write` grant.
pub(crate) async fn authorize_workbench(
    studio: &Studio,
    mutation: bool,
) -> Result<(), &'static str> {
    let store = &studio.store;
    let known = store
        .workspace_known(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    if !known {
        return Err("Workspace state is unavailable.");
    }
    if !mutation {
        return Ok(());
    }
    let trust = store
        .trust(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    let grant = store
        .active_grant(
            BROKER_ACTOR,
            WORKSPACE,
            Scope::WorkbenchWrite,
            SystemTime::now(),
        )
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    if allows(
        trust,
        grant.as_ref(),
        BROKER_ACTOR,
        WORKSPACE,
        Scope::WorkbenchWrite,
        SystemTime::now(),
    ) {
        Ok(())
    } else {
        Err("The workbench write authorization is not active.")
    }
}

/// Redacted mapping from internal filesystem errors to fixed user-facing
/// literals. Nothing from the error escapes to the frontend.
fn redact(error: macrovix_workbench::ProjectError) -> &'static str {
    use macrovix_workbench::ProjectError;
    match error {
        ProjectError::NotFound => "The document was not found.",
        ProjectError::AlreadyExists => "The document already exists.",
        ProjectError::InvalidManifest(_) => "The project manifest is invalid.",
        ProjectError::UnsupportedSchemaVersion(_) => "The project schema version is not supported.",
        ProjectError::InvalidWorkspace => "The path is not inside the project workspace.",
        ProjectError::Conflict => "The document changed on disk. Re-read it before saving.",
        ProjectError::UnsafeOperation => "The operation was refused by filesystem security policy.",
        ProjectError::PairedCompanionGuard => {
            "The .frx companion would be orphaned. Delete it explicitly first or operate on the pair."
        }
        ProjectError::PairedReferenceGuard => {
            "The .frm source explicitly references its companion by name; renaming would break the reference and rewriting the source is not authorized."
        }
        ProjectError::StaleRecoveryData => {
            "The previous save was interrupted. Restore or discard the recoverable prior content before saving."
        }
        ProjectError::Io => "A filesystem error occurred.",
    }
}

fn validate_relative(relative: &str) -> Result<(), &'static str> {
    if relative.is_empty() || relative.len() > MAX_RELATIVE_PATH {
        return Err("The document path is outside the accepted bounds.");
    }
    Ok(())
}

fn validate_bytes(bytes: &[u8]) -> Result<(), &'static str> {
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err("The document content exceeds the accepted size limit.");
    }
    Ok(())
}

/// Resolve the registered project to its authoritative `ProjectService`.
/// The project directory is derived from the database registration by the
/// broker; the frontend never supplies a filesystem path.
pub(crate) async fn project_service(
    studio: &Studio,
    project_id: &str,
) -> Result<ProjectService, &'static str> {
    if project_id.is_empty() || project_id.len() > MAX_PROJECT_ID {
        return Err("The project identity is outside the accepted bounds.");
    }
    let workbench = WorkbenchStore::new(&studio.store);
    let registration = workbench
        .project(project_id)
        .await
        .map_err(|_| "Project state is unavailable.")?
        .ok_or("The project is not registered.")?;
    // manifest_path is workspace-relative text written only by the broker:
    // "projects/<slug>/macrovix.json". Derive the directory from it.
    let manifest = std::path::Path::new(&registration.manifest_path);
    let directory = manifest.parent().ok_or("The project is not registered.")?;
    let services = studio.workbench_services.lock().await;
    if let Some(service) = services.get(project_id) {
        return Ok(service.clone());
    }
    drop(services);
    let resolved = studio
        .data_directory
        .join(directory)
        .canonicalize()
        .map_err(|_| "The project directory could not be located.")?;
    // Containment: the resolved directory must live under the projects root.
    let projects_root = studio.data_directory.join("projects");
    if !resolved.starts_with(
        projects_root
            .canonicalize()
            .map_err(|_| "The project directory could not be located.")?,
    ) {
        return Err("The project directory could not be located.");
    }
    let service = ProjectService::new(resolved);
    let mut services = studio.workbench_services.lock().await;
    services.insert(project_id.to_string(), service.clone());
    Ok(service)
}

// ── Argument contracts (strict: unknown fields are refused by serde) ──────

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ProjectRef {
    pub project_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct RelativeRef {
    pub project_id: String,
    pub relative_path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct SaveDocumentArgs {
    pub project_id: String,
    pub relative_path: String,
    pub content: Vec<u8>,
    /// The caller's full opaque revision token from the last read
    /// (`mvxrev-` + 64 lowercase hex; the zero token for new documents).
    pub expected_revision: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct RenameDocumentArgs {
    pub project_id: String,
    pub from: String,
    pub to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct DeleteDocumentArgs {
    pub project_id: String,
    pub relative_path: String,
    /// Explicit destructive confirmation; a missing or false flag refuses.
    pub confirm: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct SessionArgs {
    pub project_id: String,
    pub layout: LayoutState,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct RecoveryBufferArgs {
    pub project_id: String,
    pub buffer: RecoveryBufferRecord,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct DiscardRecoveryArgs {
    pub project_id: String,
    pub buffer_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ImportPairArgs {
    pub project_id: String,
    pub relative_path: String,
    pub form_bytes: Vec<u8>,
    pub resource_bytes: Vec<u8>,
}

// ── Read-only commands ────────────────────────────────────────────────────

#[tauri::command]
pub(crate) async fn workbench_list_projects(
    studio: State<'_, Studio>,
) -> Result<Value, &'static str> {
    authorize_workbench(&studio, false).await?;
    let workbench = WorkbenchStore::new(&studio.store);
    let recent = workbench
        .recent_projects()
        .await
        .map_err(|_| "Project state is unavailable.")?;
    Ok(json!({ "recent": recent }))
}

#[tauri::command]
pub(crate) async fn workbench_project_state(
    studio: State<'_, Studio>,
    args: ProjectRef,
) -> Result<Value, &'static str> {
    authorize_workbench(&studio, false).await?;
    let workbench = WorkbenchStore::new(&studio.store);
    let registration = workbench
        .project(&args.project_id)
        .await
        .map_err(|_| "Project state is unavailable.")?
        .ok_or("The project is not registered.")?;
    let session = workbench
        .editor_session(&args.project_id)
        .await
        .map_err(|_| "Project state is unavailable.")?;
    let layout = workbench
        .layout(&args.project_id)
        .await
        .map_err(|_| "Project state is unavailable.")?;
    let recovery_buffers = workbench
        .recovery_buffers(&args.project_id)
        .await
        .map_err(|_| "Project state is unavailable.")?;
    Ok(json!({
        "registration": registration,
        "session": session,
        "layout": layout,
        "recoveryBuffers": recovery_buffers,
    }))
}

#[tauri::command]
pub(crate) async fn workbench_list_directory(
    studio: State<'_, Studio>,
    args: RelativeRef,
) -> Result<Value, &'static str> {
    authorize_workbench(&studio, false).await?;
    validate_relative(&args.relative_path)?;
    let service = project_service(&studio, &args.project_id).await?;
    let entries = service
        .list_directory(&macrovix_protocol::RelativePath::from(
            args.relative_path.as_str(),
        ))
        .map_err(redact)?;
    Ok(json!({ "entries": entries }))
}

#[tauri::command]
pub(crate) async fn workbench_read_document(
    studio: State<'_, Studio>,
    args: RelativeRef,
) -> Result<Value, &'static str> {
    authorize_workbench(&studio, false).await?;
    validate_relative(&args.relative_path)?;
    let service = project_service(&studio, &args.project_id).await?;
    let (bytes, encoding) = service
        .read_document(&macrovix_protocol::RelativePath::from(
            args.relative_path.as_str(),
        ))
        .map_err(redact)?;
    Ok(json!({
        "bytes": bytes,
        "encoding": encoding.encoding,
        "lineEnding": encoding.line_ending,
        "hasBom": encoding.has_bom,
        "revision": macrovix_workbench::revision_token_from_bytes(&bytes),
    }))
}

#[tauri::command]
pub(crate) async fn workbench_export_document_pair(
    studio: State<'_, Studio>,
    args: RelativeRef,
) -> Result<Value, &'static str> {
    authorize_workbench(&studio, false).await?;
    validate_relative(&args.relative_path)?;
    let service = project_service(&studio, &args.project_id).await?;
    let (form_bytes, encoding, resource_bytes) = service
        .export_document_pair(&macrovix_protocol::RelativePath::from(
            args.relative_path.as_str(),
        ))
        .map_err(redact)?;
    Ok(json!({
        "formBytes": form_bytes,
        "resourceBytes": resource_bytes,
        "encoding": encoding.encoding,
        "lineEnding": encoding.line_ending,
        "hasBom": encoding.has_bom,
    }))
}

// ── Filesystem mutation commands ──────────────────────────────────────────

#[tauri::command]
pub(crate) async fn workbench_create_project(
    studio: State<'_, Studio>,
    request: CreateProjectRequest,
) -> Result<Value, &'static str> {
    authorize_workbench(&studio, true).await?;
    // Create the project directory under the broker-owned projects root; the
    // manifest-relative path is derived server-side, never by the frontend.
    let projects_root = studio.data_directory.join("projects");
    let slug = slugify(&request.name);
    let directory = projects_root.join(&slug);
    std::fs::create_dir_all(&directory).map_err(|_| "The project could not be created.")?;
    let canonical = directory
        .canonicalize()
        .map_err(|_| "The project could not be created.")?;
    if !canonical.starts_with(
        projects_root
            .canonicalize()
            .map_err(|_| "The project could not be created.")?,
    ) {
        return Err("The project could not be created.");
    }
    let service = ProjectService::new(canonical.clone());
    let result = service.create_project(&request).map_err(redact)?;
    let manifest_relative = format!("projects/{slug}/{}", result.manifest_path);
    let workbench = WorkbenchStore::new(&studio.store);
    workbench
        .register_project(
            WORKSPACE,
            &result.project.project_id,
            &request.name,
            &manifest_relative,
        )
        .await
        .map_err(|_| "The project could not be registered.")?;
    workbench
        .touch_recent(&result.project.project_id)
        .await
        .map_err(|_| "The project could not be registered.")?;
    studio
        .workbench_services
        .lock()
        .await
        .insert(result.project.project_id.clone(), service);
    Ok(json!({
        "projectId": result.project.project_id,
        "name": result.project.name,
        "schemaVersion": result.project.schema_version,
        "manifestPath": manifest_relative,
    }))
}

pub(crate) fn validate_visual_save_bytes(
    relative_path: &str,
    content: &[u8],
) -> Result<(), &'static str> {
    if relative_path.ends_with(".form.json") {
        let text =
            std::str::from_utf8(content).map_err(|_| "Form document must be valid UTF-8.")?;
        let (_, res) = macrovix_workbench::forms::validate_form_json(text);
        if !res.valid {
            return Err("Form document failed validation.");
        }
    } else if relative_path.ends_with(".workflow.json") {
        let text =
            std::str::from_utf8(content).map_err(|_| "Workflow document must be valid UTF-8.")?;
        let (_, res) = macrovix_workflow_engine::validate_workflow_json(text);
        if !res.valid {
            return Err("Workflow document failed validation.");
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn workbench_save_document(
    studio: State<'_, Studio>,
    args: SaveDocumentArgs,
) -> Result<Value, &'static str> {
    authorize_workbench(&studio, true).await?;
    validate_relative(&args.relative_path)?;
    validate_bytes(&args.content)?;
    validate_visual_save_bytes(&args.relative_path, &args.content)?;
    let service = project_service(&studio, &args.project_id).await?;
    let revision = service
        .save_document(
            &macrovix_protocol::RelativePath::from(args.relative_path.as_str()),
            &args.content,
            &args.expected_revision,
        )
        .map_err(redact)?;
    Ok(json!({ "revision": revision }))
}

#[tauri::command]
pub(crate) async fn workbench_rename_document(
    studio: State<'_, Studio>,
    args: RenameDocumentArgs,
) -> Result<(), &'static str> {
    authorize_workbench(&studio, true).await?;
    validate_relative(&args.from)?;
    validate_relative(&args.to)?;
    let service = project_service(&studio, &args.project_id).await?;
    service
        .rename(
            &macrovix_protocol::RelativePath::from(args.from.as_str()),
            &macrovix_protocol::RelativePath::from(args.to.as_str()),
        )
        .map_err(redact)
}

#[tauri::command]
pub(crate) async fn workbench_delete_document(
    studio: State<'_, Studio>,
    args: DeleteDocumentArgs,
) -> Result<(), &'static str> {
    authorize_workbench(&studio, true).await?;
    if !args.confirm {
        return Err("The destructive operation was not confirmed.");
    }
    validate_relative(&args.relative_path)?;
    let service = project_service(&studio, &args.project_id).await?;
    service
        .delete(&macrovix_protocol::RelativePath::from(
            args.relative_path.as_str(),
        ))
        .map_err(redact)
}

#[tauri::command]
pub(crate) async fn workbench_import_document_pair(
    studio: State<'_, Studio>,
    args: ImportPairArgs,
) -> Result<(), &'static str> {
    authorize_workbench(&studio, true).await?;
    validate_relative(&args.relative_path)?;
    validate_bytes(&args.form_bytes)?;
    validate_bytes(&args.resource_bytes)?;
    let service = project_service(&studio, &args.project_id).await?;
    service
        .import_document_pair(
            &macrovix_protocol::RelativePath::from(args.relative_path.as_str()),
            &args.form_bytes,
            &args.resource_bytes,
        )
        .map_err(redact)
}

// ── Persistence mutation commands (database only, no filesystem writes) ──

#[tauri::command]
pub(crate) async fn workbench_save_editor_session(
    studio: State<'_, Studio>,
    args: SessionArgs,
) -> Result<(), &'static str> {
    authorize_workbench(&studio, false).await?;
    let workbench = WorkbenchStore::new(&studio.store);
    workbench
        .save_editor_session(&args.project_id, &args.layout)
        .await
        .map_err(|_| "The editor session could not be saved.")
}

#[tauri::command]
pub(crate) async fn workbench_save_layout(
    studio: State<'_, Studio>,
    args: SessionArgs,
) -> Result<(), &'static str> {
    authorize_workbench(&studio, false).await?;
    let workbench = WorkbenchStore::new(&studio.store);
    workbench
        .save_layout(&args.project_id, &args.layout)
        .await
        .map_err(|_| "The layout could not be saved.")
}

#[tauri::command]
pub(crate) async fn workbench_save_recovery_buffer(
    studio: State<'_, Studio>,
    args: RecoveryBufferArgs,
) -> Result<(), &'static str> {
    authorize_workbench(&studio, false).await?;
    let workbench = WorkbenchStore::new(&studio.store);
    workbench
        .save_recovery_buffer(&args.project_id, &args.buffer)
        .await
        .map_err(|_| "The recovery buffer could not be saved.")
}

#[tauri::command]
pub(crate) async fn workbench_discard_recovery_buffer(
    studio: State<'_, Studio>,
    args: DiscardRecoveryArgs,
) -> Result<(), &'static str> {
    authorize_workbench(&studio, false).await?;
    let workbench = WorkbenchStore::new(&studio.store);
    workbench
        .delete_recovery_buffer(&args.project_id, &args.buffer_id)
        .await
        .map_err(|_| "The recovery buffer could not be discarded.")
}

/// Filesystem-safe slug for the broker-derived project directory: lowercase
/// alphanumerics and dashes, non-empty, bounded. A name that sanitizes to
/// nothing falls back to a fixed prefix (the service still validates the
/// human-readable project name separately).
fn slugify(name: &str) -> String {
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else if character.is_whitespace() || character == '-' || character == '_' {
                '-'
            } else {
                '\u{0}'
            }
        })
        .filter(|character| *character != '\u{0}')
        .collect::<String>()
        .chars()
        .fold(String::new(), |mut collapsed, character| {
            if character == '-' && collapsed.ends_with('-') {
                collapsed
            } else {
                collapsed.push(character);
                collapsed
            }
        })
        .trim_matches('-')
        .to_string();
    if slug.is_empty() || slug.len() > 64 {
        "project".to_string()
    } else {
        slug
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macrovix_database::Store;
    use macrovix_platform_core::CapabilityRegistry;
    use tokio::sync::Mutex;

    fn test_directory(name: &str) -> std::path::PathBuf {
        let directory =
            std::env::temp_dir().join(format!("macrovix-wb-cmd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    #[test]
    fn slugify_produces_safe_bounded_directory_names() {
        assert_eq!(slugify("My Demo Project"), "my-demo-project");
        let hostile = slugify("Path/to:evil*chars");
        assert!(!hostile.contains('/') && !hostile.contains('\\') && !hostile.contains(':'));
        assert_eq!(hostile, "pathtoevilchars");
        assert_eq!(slugify("   "), "project");
        let long = "x".repeat(200);
        assert_eq!(
            slugify(&long).len(),
            7,
            "oversized names fall back to the fixed prefix"
        );
    }

    #[test]
    fn redaction_maps_every_error_to_a_fixed_literal_without_paths() {
        use macrovix_workbench::ProjectError;
        for error in [
            ProjectError::NotFound,
            ProjectError::AlreadyExists,
            ProjectError::InvalidManifest("x"),
            ProjectError::UnsupportedSchemaVersion(9),
            ProjectError::InvalidWorkspace,
            ProjectError::Conflict,
            ProjectError::UnsafeOperation,
            ProjectError::PairedCompanionGuard,
            ProjectError::PairedReferenceGuard,
            ProjectError::StaleRecoveryData,
            ProjectError::Io,
        ] {
            let message = redact(error);
            assert!(!message.contains('\\') && !message.contains('/'));
        }
    }

    #[tokio::test]
    async fn workbench_authorization_separates_reads_from_granted_mutations() {
        use macrovix_platform_core::WorkspaceTrust;
        let directory = test_directory("authorize");
        let store = Store::open(&directory.join("wb.sqlite3")).await.unwrap();
        let studio = Studio {
            store,
            data_directory: directory.clone(),
            mock: Mutex::new(None),
            capabilities: Mutex::new(CapabilityRegistry::new()),
            workbench_services: Mutex::new(std::collections::HashMap::new()),
            gate_log: None,
            gate_sequence: std::sync::atomic::AtomicU64::new(0),
            language_indexes: std::sync::Mutex::new(std::collections::BTreeMap::new()),
            execution_state: Mutex::new(crate::execution_commands::ExecutionHostState::default()),
        };
        // Unknown workspace: everything is refused.
        assert!(authorize_workbench(&studio, false).await.is_err());
        assert!(authorize_workbench(&studio, true).await.is_err());
        studio
            .store
            .ensure_workspace(WORKSPACE, &directory)
            .await
            .unwrap();
        // Known workspace: read-only commands run; mutations do not.
        assert!(authorize_workbench(&studio, false).await.is_ok());
        assert!(authorize_workbench(&studio, true).await.is_err());
        // A grant alone on a restricted workspace is not enough.
        let grant = studio
            .store
            .issue_grant(
                BROKER_ACTOR,
                WORKSPACE,
                Scope::WorkbenchWrite,
                SystemTime::now() + std::time::Duration::from_secs(300),
            )
            .await
            .unwrap();
        assert!(authorize_workbench(&studio, true).await.is_err());
        // Trusted workspace plus the live workbench_write grant: mutations run.
        studio
            .store
            .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
            .await
            .unwrap();
        assert!(authorize_workbench(&studio, true).await.is_ok());
        // A bridge read-only grant never authorizes workbench mutations.
        studio.store.revoke_grant(grant).await.unwrap();
        let bridge_grant = studio
            .store
            .issue_grant(
                BROKER_ACTOR,
                WORKSPACE,
                Scope::ConnectReadOnly,
                SystemTime::now() + std::time::Duration::from_secs(300),
            )
            .await
            .unwrap();
        assert!(authorize_workbench(&studio, true).await.is_err());
        studio.store.revoke_grant(bridge_grant).await.unwrap();
        // Revocation takes effect immediately; expiry is enforced by time.
        let live = studio
            .store
            .issue_grant(
                BROKER_ACTOR,
                WORKSPACE,
                Scope::WorkbenchWrite,
                SystemTime::now() + std::time::Duration::from_secs(300),
            )
            .await
            .unwrap();
        assert!(authorize_workbench(&studio, true).await.is_ok());
        studio.store.revoke_grant(live).await.unwrap();
        assert!(authorize_workbench(&studio, true).await.is_err());
        let expired = studio
            .store
            .issue_grant(
                BROKER_ACTOR,
                WORKSPACE,
                Scope::WorkbenchWrite,
                SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1),
            )
            .await
            .unwrap();
        assert!(authorize_workbench(&studio, true).await.is_err());
        studio.store.revoke_grant(expired).await.unwrap();
        studio.store.close().await;
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn visual_documents_cannot_bypass_validation_on_save() {
        assert!(validate_visual_save_bytes("forms/bad.form.json", b"{}").is_err());
        assert!(validate_visual_save_bytes("workflows/bad.workflow.json", b"{}").is_err());
        assert!(
            validate_visual_save_bytes(
                "forms/ok.form.json",
                br#"{"schemaVersion":1,"id":"f1","name":"F","title":"F","width":100,"height":100,"controls":[]}"#
            )
            .is_ok()
        );
        assert!(
            validate_visual_save_bytes(
                "workflows/ok.workflow.json",
                br#"{"schemaVersion":1,"id":"w1","nodes":[],"edges":[]}"#
            )
            .is_ok()
        );
        assert!(validate_visual_save_bytes("src/Main.bas", b"Sub Foo()\nEnd Sub").is_ok());
    }
}
