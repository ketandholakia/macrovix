//! Stage F1 controlled C# workspace compilation commands (`build_workspace_preview`,
//! `build_workspace_run`, `build_workspace_cancel`), gated by `Scope::BuildWorkspace`
//! and `CSHARP_WORKSPACE_BUILD_ENABLED`.

use crate::{BROKER_ACTOR, Studio, WORKSPACE};
use macrovix_database::sqlx;
use macrovix_execution_manager::csharp_build::{
    CSharpBuildPreview, CSharpBuildPreviewRequest, CSharpBuildService,
};
use macrovix_platform_core::WorkspaceTrust;
use macrovix_security::Scope;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

const MAX_PENDING_BUILD_PREVIEWS: usize = 64;

#[derive(Default)]
pub struct BuildWorkspaceState {
    pub service: CSharpBuildService,
    pub previews: BTreeMap<String, CSharpBuildPreview>,
    pub preview_order: VecDeque<String>,
    pub cancel_tokens: BTreeMap<String, Arc<AtomicBool>>,
}

static BUILD_STATE: std::sync::LazyLock<Mutex<BuildWorkspaceState>> =
    std::sync::LazyLock::new(|| Mutex::new(BuildWorkspaceState::default()));

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildWorkspacePreviewInput {
    pub project_id: String,
    pub build_id: String,
    pub assembly_name: String,
    pub target_framework: String,
    pub source_rel_paths: Vec<String>,
    pub timeout_ms: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildWorkspacePreviewOutput {
    pub preview_id: String,
    pub build_id: String,
    pub assembly_name: String,
    pub target_framework: String,
    pub source_revision: String,
    pub generated_csproj: String,
    pub csproj_sha256: String,
    pub dotnet_sha256: String,
    pub expires_at_epoch_ms: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildWorkspaceRunInput {
    pub project_id: String,
    pub build_id: String,
    pub preview_id: String,
    pub operator_confirmed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildDiagnosticDto {
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub severity: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildOutputManifestDto {
    pub dll_path: String,
    pub dll_sha256: String,
    pub runtimeconfig_path: String,
    pub runtimeconfig_sha256: String,
    pub deps_path: String,
    pub deps_sha256: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildWorkspaceRunOutput {
    pub build_id: String,
    pub lifecycle: String,
    pub diagnostics: Vec<BuildDiagnosticDto>,
    pub output_manifest: Option<BuildOutputManifestDto>,
    pub cancelled: bool,
    pub timed_out: bool,
    pub recovery_required: bool,
    pub error_message: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildWorkspaceCancelInput {
    pub build_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildWorkspaceCancelOutput {
    pub build_id: String,
    pub cancelled: bool,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

async fn require_trusted_build_grant(studio: &Studio) -> Result<i64, &'static str> {
    if !CSharpBuildService::is_production_enabled() {
        return Err("Controlled C# workspace build is disabled.");
    }
    let known = studio
        .store
        .workspace_known(WORKSPACE)
        .await
        .map_err(|_| "Workspace state unavailable.")?;
    if !known {
        return Err("Workspace is not registered.");
    }
    let trust = studio
        .store
        .trust(WORKSPACE)
        .await
        .map_err(|_| "Workspace trust unavailable.")?;
    if trust != WorkspaceTrust::Trusted {
        return Err("Restricted workspaces cannot run C# builds.");
    }
    let Some((grant_id, _)) = studio
        .store
        .active_grant_with_id(
            BROKER_ACTOR,
            WORKSPACE,
            Scope::BuildWorkspace,
            SystemTime::now(),
        )
        .await
        .map_err(|_| "Build authorization unavailable.")?
    else {
        return Err("A live build_workspace grant is required.");
    };
    Ok(grant_id)
}

#[tauri::command]
pub async fn build_workspace_preview(
    studio: tauri::State<'_, Studio>,
    request: BuildWorkspacePreviewInput,
) -> Result<BuildWorkspacePreviewOutput, &'static str> {
    let _grant_id = require_trusted_build_grant(&studio).await?;
    let project_root = {
        let services = studio.workbench_services.lock().await;
        let svc = services
            .get(&request.project_id)
            .ok_or("Project is not open.")?;
        svc.workspace_root().to_path_buf()
    };

    let req = CSharpBuildPreviewRequest {
        actor: BROKER_ACTOR.to_string(),
        workspace_id: WORKSPACE.to_string(),
        project_id: request.project_id,
        build_id: request.build_id,
        assembly_name: request.assembly_name,
        target_framework: request.target_framework,
        source_rel_paths: request.source_rel_paths,
        timeout_ms: request.timeout_ms.clamp(1_000, 60_000),
        now_epoch_ms: now_ms(),
    };

    let mut st = BUILD_STATE.lock().await;
    let preview = st.service.prepare_preview(&project_root, &req)?;
    let out = BuildWorkspacePreviewOutput {
        preview_id: preview.preview_id.clone(),
        build_id: preview.build_id.clone(),
        assembly_name: preview.assembly_name.clone(),
        target_framework: preview.target_framework.clone(),
        source_revision: preview.source_revision.clone(),
        generated_csproj: preview.generated_csproj.clone(),
        csproj_sha256: preview.csproj_sha256.clone(),
        dotnet_sha256: preview.dotnet_sha256.clone(),
        expires_at_epoch_ms: preview.expires_at_epoch_ms,
    };
    if st.preview_order.len() >= MAX_PENDING_BUILD_PREVIEWS
        && let Some(old) = st.preview_order.pop_front()
    {
        st.previews.remove(&old);
    }
    st.preview_order.push_back(preview.preview_id.clone());
    st.previews.insert(preview.preview_id.clone(), preview);
    Ok(out)
}

#[tauri::command]
pub async fn build_workspace_run(
    studio: tauri::State<'_, Studio>,
    request: BuildWorkspaceRunInput,
) -> Result<BuildWorkspaceRunOutput, &'static str> {
    if !request.operator_confirmed {
        return Err("Explicit build confirmation is required.");
    }
    let grant_id = require_trusted_build_grant(&studio).await?;
    let project_root = {
        let services = studio.workbench_services.lock().await;
        let svc = services
            .get(&request.project_id)
            .ok_or("Project is not open.")?;
        svc.workspace_root().to_path_buf()
    };

    let preview = {
        let mut st = BUILD_STATE.lock().await;
        st.previews
            .remove(&request.preview_id)
            .ok_or("Build preview missing or already consumed.")?
    };
    if preview.project_id != request.project_id || preview.build_id != request.build_id {
        return Err("Build preview does not match project or build_id.");
    }

    let now = now_ms();
    let consent_id = format!("bcons_{}", request.build_id);
    sqlx::query(
        "INSERT INTO build_consents(consent_id, actor, workspace_id, project_id, grant_id, assembly_name, target_framework, source_revision, csproj_sha256, dotnet_sha256, issued_at, expires_at, consumed_at, consumed_build_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&consent_id)
    .bind(BROKER_ACTOR)
    .bind(WORKSPACE)
    .bind(&request.project_id)
    .bind(grant_id)
    .bind(&preview.assembly_name)
    .bind(&preview.target_framework)
    .bind(&preview.source_revision)
    .bind(&preview.csproj_sha256)
    .bind(&preview.dotnet_sha256)
    .bind(now)
    .bind(preview.expires_at_epoch_ms)
    .bind(now)
    .bind(&request.build_id)
    .execute(studio.store.pool_handle())
    .await
    .map_err(|_| "Could not persist single-use build consent.")?;

    sqlx::query(
        "INSERT INTO build_runs(build_id, actor, workspace_id, project_id, grant_id, consent_id, assembly_name, target_framework, source_revision, csproj_sha256, lifecycle, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'running', ?, ?)",
    )
    .bind(&request.build_id)
    .bind(BROKER_ACTOR)
    .bind(WORKSPACE)
    .bind(&request.project_id)
    .bind(grant_id)
    .bind(&consent_id)
    .bind(&preview.assembly_name)
    .bind(&preview.target_framework)
    .bind(&preview.source_revision)
    .bind(&preview.csproj_sha256)
    .bind(now)
    .bind(now)
    .execute(studio.store.pool_handle())
    .await
    .map_err(|_| "Could not persist build dispatch intent.")?;

    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut st = BUILD_STATE.lock().await;
        st.cancel_tokens
            .insert(request.build_id.clone(), Arc::clone(&cancel));
    }

    let staging_root: PathBuf = std::env::temp_dir()
        .join("macrovix-stagef1-build")
        .join(&request.build_id);
    let cancel_bg = Arc::clone(&cancel);
    let spawn_counter = {
        let st = BUILD_STATE.lock().await;
        Arc::clone(&st.service.spawn_attempts)
    };
    let build_res = tokio::task::spawn_blocking(move || {
        let svc = CSharpBuildService {
            spawn_attempts: spawn_counter,
        };
        svc.execute_build(
            &project_root,
            &staging_root,
            &preview,
            BROKER_ACTOR,
            WORKSPACE,
            true,
            now_ms(),
            &cancel_bg,
        )
    })
    .await
    .map_err(|_| "C# build task panicked.")?;

    {
        let mut st = BUILD_STATE.lock().await;
        st.cancel_tokens.remove(&request.build_id);
    }

    let res = build_res?;
    let recovery_required = res.cancelled || res.timed_out || !res.quiescence_proven;
    let dll_sha = res.output_manifest.as_ref().map(|m| m.dll_sha256.clone());
    let rc_sha = res
        .output_manifest
        .as_ref()
        .map(|m| m.runtimeconfig_sha256.clone());
    let deps_sha = res.output_manifest.as_ref().map(|m| m.deps_sha256.clone());

    sqlx::query(
        "UPDATE build_runs
         SET lifecycle = ?, dll_sha256 = ?, runtimeconfig_sha256 = ?, deps_sha256 = ?,
             recovery_required = ?, error_message = ?, updated_at = ?
         WHERE build_id = ?",
    )
    .bind(&res.lifecycle)
    .bind(&dll_sha)
    .bind(&rc_sha)
    .bind(&deps_sha)
    .bind(i64::from(recovery_required))
    .bind(&res.error_message)
    .bind(now_ms())
    .bind(&request.build_id)
    .execute(studio.store.pool_handle())
    .await
    .map_err(|_| "Could not persist build outcome.")?;

    Ok(BuildWorkspaceRunOutput {
        build_id: res.build_id,
        lifecycle: res.lifecycle,
        diagnostics: res
            .diagnostics
            .into_iter()
            .map(|d| BuildDiagnosticDto {
                file: d.file,
                line: d.line,
                column: d.column,
                severity: d.severity,
                code: d.code,
                message: d.message,
            })
            .collect(),
        output_manifest: res.output_manifest.map(|m| BuildOutputManifestDto {
            dll_path: m.dll_path.to_string_lossy().to_string(),
            dll_sha256: m.dll_sha256,
            runtimeconfig_path: m.runtimeconfig_path.to_string_lossy().to_string(),
            runtimeconfig_sha256: m.runtimeconfig_sha256,
            deps_path: m.deps_path.to_string_lossy().to_string(),
            deps_sha256: m.deps_sha256,
        }),
        cancelled: res.cancelled,
        timed_out: res.timed_out,
        recovery_required,
        error_message: res.error_message,
    })
}

#[tauri::command]
pub async fn build_workspace_cancel(
    request: BuildWorkspaceCancelInput,
) -> Result<BuildWorkspaceCancelOutput, &'static str> {
    let st = BUILD_STATE.lock().await;
    if let Some(tok) = st.cancel_tokens.get(&request.build_id) {
        tok.store(true, Ordering::Release);
        return Ok(BuildWorkspaceCancelOutput {
            build_id: request.build_id,
            cancelled: true,
        });
    }
    Ok(BuildWorkspaceCancelOutput {
        build_id: request.build_id,
        cancelled: false,
    })
}
