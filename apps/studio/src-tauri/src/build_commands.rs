//! Stage F1 controlled C# workspace compilation commands (`build_workspace_preview`,
//! `build_workspace_run`, `build_workspace_cancel`), gated by `Scope::BuildWorkspace`
//! and `CSHARP_WORKSPACE_BUILD_ENABLED`.

use crate::{BROKER_ACTOR, Studio, WORKSPACE};
use macrovix_database::execution::VerifiedBuildRecoveryEvidence;
use macrovix_database::sqlx;
use macrovix_execution_manager::csharp_build::{
    BuildProcessObserver, CSharpBuildPreview, CSharpBuildPreviewRequest, CSharpBuildService,
    safe_cleanup_build_staging, validate_build_identifier,
};
use macrovix_execution_manager::external_worker::{
    ProcessExitVerification, WatchdogBinding, WatchdogConfig, WatchdogSubject,
    WorkerTerminationWitness, verify_process_identity_exited,
};
use macrovix_execution_manager::runtime_consent::generate_unpredictable_token;
use macrovix_platform_core::WorkspaceTrust;
use macrovix_security::Scope;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildWorkspaceStatusInput {
    pub project_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildRunSummaryDto {
    pub build_id: String,
    pub project_id: String,
    pub assembly_name: String,
    pub lifecycle: String,
    pub recovery_required: bool,
    pub error_message: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildRecoverySummaryDto {
    pub build_id: String,
    pub project_id: String,
    pub historical_lifecycle: String,
    pub error_message: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub witness_count: usize,
    pub available_evidence_summary: String,
    pub missing_evidence_summary: String,
    pub verification_status: String,
    pub supported_next_action: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildWorkspaceStatusOutput {
    pub recovery_blocked: bool,
    pub unresolved_recovery: Option<BuildRecoverySummaryDto>,
    pub recent_builds: Vec<BuildRunSummaryDto>,
    pub supported_next_action: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildWorkspaceResolveRecoveryInput {
    pub project_id: String,
    pub build_id: String,
    pub operator_confirmed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildWorkspaceResolveRecoveryOutput {
    pub build_id: String,
    pub resolved: bool,
    pub historical_lifecycle: String,
    pub evidence_kind: String,
    pub evidence_digest: String,
    pub resolved_at: i64,
}

pub(crate) const EXPECTED_WATCHDOG_SHA256: &str = env!("MACROVIX_WATCHDOG_SHA256");

pub(crate) fn resolve_watchdog_executable() -> Result<PathBuf, String> {
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Failed to resolve current executable path: {e}"))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "Current executable has no parent directory.".to_string())?;
    let direct = exe_dir.join("macrovix-job-watchdog.exe");
    if direct.is_file() {
        return Ok(direct);
    }
    #[cfg(test)]
    {
        let test_bin = PathBuf::from(env!("MACROVIX_WATCHDOG_TEST_BIN"));
        if test_bin.is_file() {
            return Ok(test_bin);
        }
    }
    Err(format!(
        "Trusted watchdog companion binary not found next to {}",
        current_exe.display()
    ))
}

pub(crate) async fn resolve_sqlite_db_path(pool: &sqlx::SqlitePool) -> Result<PathBuf, String> {
    use sqlx::Row;
    let rows = sqlx::query("PRAGMA database_list")
        .fetch_all(pool)
        .await
        .map_err(|e| format!("Failed to query database path: {e}"))?;
    for row in rows {
        let name: String = row.try_get("name").map_err(|e| e.to_string())?;
        if name == "main" {
            let file: String = row.try_get("file").map_err(|e| e.to_string())?;
            if !file.is_empty() {
                return Ok(PathBuf::from(file));
            }
        }
    }
    Err("Persistent SQLite database file path required for Job Object watchdog.".into())
}

struct DbBuildProcessObserver {
    store: macrovix_database::Store,
    pool: sqlx::SqlitePool,
    db_path: PathBuf,
    build_id: String,
    rt: tokio::runtime::Handle,
    step_seq: std::sync::atomic::AtomicU64,
    last_witness_id: Option<i64>,
    last_containment_id: Option<String>,
}

impl BuildProcessObserver for DbBuildProcessObserver {
    fn watchdog_config_for_step(&self, step: &str) -> Result<Option<WatchdogConfig>, String> {
        let exe = resolve_watchdog_executable()?;
        let seq = self.step_seq.fetch_add(1, Ordering::AcqRel) + 1;
        let containment_instance_id = format!("cnt_{}_{}_{}", self.build_id, step, seq);
        Ok(Some(WatchdogConfig {
            executable: exe,
            expected_sha256: EXPECTED_WATCHDOG_SHA256.to_string(),
            subject: WatchdogSubject::Build {
                build_id: self.build_id.clone(),
                step: step.to_string(),
            },
            containment_instance_id,
            db_path: self.db_path.clone(),
        }))
    }

    fn on_worker_spawned(
        &mut self,
        step: &str,
        root_pid: u32,
        creation_time_100ns: u64,
    ) -> Result<(), String> {
        self.on_worker_spawned_with_watchdog(step, root_pid, creation_time_100ns, None)
    }

    fn on_worker_spawned_with_watchdog(
        &mut self,
        step: &str,
        root_pid: u32,
        creation_time_100ns: u64,
        watchdog: Option<&WatchdogBinding>,
    ) -> Result<(), String> {
        let store = self.store.clone();
        let build_id = self.build_id.clone();
        let step_owned = step.to_string();
        let containment_id = watchdog.map(|w| w.containment_instance_id.clone());
        let wd_pid = watchdog.map(|w| w.watchdog_pid);
        let wd_ctime = watchdog.map(|w| w.watchdog_creation_time_100ns);
        let observed_at = now_ms();
        let wid = self.rt.block_on(async move {
            store
                .record_build_process_witness_with_containment(
                    &build_id,
                    &step_owned,
                    root_pid,
                    creation_time_100ns,
                    containment_id.as_deref(),
                    wd_pid,
                    wd_ctime,
                    observed_at,
                )
                .await
                .map_err(|e| format!("Failed to persist build process witness: {e}"))
        })?;
        self.last_witness_id = Some(wid);
        self.last_containment_id = watchdog.map(|w| w.containment_instance_id.clone());
        Ok(())
    }

    fn on_worker_exited(&mut self, step: &str, witness: &WorkerTerminationWitness) {
        let Some(wid) = self.last_witness_id.take() else {
            return;
        };
        let containment_id = self.last_containment_id.take();
        let pool = self.pool.clone();
        let store = self.store.clone();
        let build_id = self.build_id.clone();
        let step_owned = step.to_string();
        let exited_at = now_ms();
        let exit_code = i64::from(witness.exit_code);
        let quiescence_proven = i64::from(witness.quiescence_proven);
        let remaining = i64::from(witness.remaining_active_processes);
        let wd_binding = witness.watchdog_binding.clone();
        let root_pid = witness.root_pid;
        let worker_ctime = witness.creation_time_100ns;
        self.rt.block_on(async move {
            let _ = sqlx::query(
                "UPDATE build_process_witnesses
                 SET exited_at = ?, exit_code = ?, quiescence_proven = ?, remaining_active_processes = ?
                 WHERE witness_id = ?",
            )
            .bind(exited_at)
            .bind(exit_code)
            .bind(quiescence_proven)
            .bind(remaining)
            .bind(wid)
            .execute(&pool)
            .await;

            if witness.quiescence_proven
                && witness.remaining_active_processes == 0
                && let Some(wb) = wd_binding
            {
                let cid = containment_id.unwrap_or(wb.containment_instance_id);
                let _ = store
                    .record_live_job_object_quiescence(
                        &build_id,
                        &step_owned,
                        &cid,
                        wb.owner_pid,
                        wb.owner_creation_time_100ns,
                        wb.watchdog_pid,
                        wb.watchdog_creation_time_100ns,
                        root_pid,
                        worker_ctime,
                        exited_at,
                    )
                    .await;
            }
        });
    }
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

async fn require_build_status_grant(studio: &Studio) -> Result<i64, &'static str> {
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

async fn ensure_no_unresolved_build_recovery(studio: &Studio) -> Result<(), &'static str> {
    let unresolved = studio
        .store
        .unresolved_build_recovery_runs(WORKSPACE)
        .await
        .map_err(|_| "Build recovery state unavailable.")?;
    if !unresolved.is_empty() {
        let mut st = BUILD_STATE.lock().await;
        st.previews.clear();
        st.preview_order.clear();
        return Err("Build blocked until unresolved build recovery is reconciled.");
    }
    Ok(())
}

async fn record_build_terminal_failure(
    studio: &Studio,
    build_id: &str,
    lifecycle: &str,
    recovery_required: bool,
    error_message: &str,
) -> Result<(), &'static str> {
    sqlx::query(
        "UPDATE build_runs
         SET lifecycle = ?, recovery_required = ?, error_message = ?, updated_at = ?
         WHERE build_id = ?",
    )
    .bind(lifecycle)
    .bind(i64::from(recovery_required))
    .bind(error_message)
    .bind(now_ms())
    .bind(build_id)
    .execute(studio.store.pool_handle())
    .await
    .map_err(|_| "Could not persist build failure outcome.")?;
    Ok(())
}

pub(crate) async fn build_workspace_preview_inner(
    studio: &Studio,
    request: BuildWorkspacePreviewInput,
) -> Result<BuildWorkspacePreviewOutput, &'static str> {
    let _grant_id = require_trusted_build_grant(studio).await?;
    ensure_no_unresolved_build_recovery(studio).await?;
    validate_build_identifier(&request.build_id)?;

    if studio
        .store
        .get_build_run(&request.build_id)
        .await
        .map_err(|_| "Build history unavailable.")?
        .is_some()
    {
        return Err("Duplicate build_id is not permitted.");
    }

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
pub async fn build_workspace_preview(
    studio: tauri::State<'_, Studio>,
    request: BuildWorkspacePreviewInput,
) -> Result<BuildWorkspacePreviewOutput, &'static str> {
    build_workspace_preview_inner(&studio, request).await
}

pub(crate) async fn build_workspace_run_inner(
    studio: &Studio,
    request: BuildWorkspaceRunInput,
) -> Result<BuildWorkspaceRunOutput, &'static str> {
    if !request.operator_confirmed {
        return Err("Explicit build confirmation is required.");
    }
    validate_build_identifier(&request.build_id)?;
    let grant_id = require_trusted_build_grant(studio).await?;
    ensure_no_unresolved_build_recovery(studio).await?;

    let project_root = {
        let services = studio.workbench_services.lock().await;
        let svc = services
            .get(&request.project_id)
            .ok_or("Project is not open.")?;
        svc.workspace_root().to_path_buf()
    };

    let preview = {
        let mut st = BUILD_STATE.lock().await;
        let removed = st
            .previews
            .remove(&request.preview_id)
            .ok_or("Build preview missing or already consumed.")?;
        st.preview_order.retain(|id| id != &request.preview_id);
        removed
    };

    if preview.project_id != request.project_id
        || preview.build_id != request.build_id
        || preview.actor != BROKER_ACTOR
        || preview.workspace_id != WORKSPACE
    {
        return Err("Build preview does not match project, actor, workspace, or build_id.");
    }

    let now = now_ms();
    if now > preview.expires_at_epoch_ms {
        return Err("Build authorization/preview has expired.");
    }

    let consent_id = format!("bcons_{}", preview.preview_id);
    let mut tx = studio
        .store
        .pool_handle()
        .begin()
        .await
        .map_err(|_| "Could not start build dispatch transaction.")?;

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
    .execute(&mut *tx)
    .await
    .map_err(|_| "Could not persist single-use build consent.")?;

    sqlx::query(
        "INSERT INTO build_runs(build_id, actor, workspace_id, project_id, grant_id, consent_id, assembly_name, target_framework, source_revision, csproj_sha256, staging_dir_name, lifecycle, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'running', ?, ?)",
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
    .bind(&preview.staging_dir_name)
    .bind(now)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|_| "Could not persist build dispatch intent (duplicate build_id rejected).")?;

    tx.commit()
        .await
        .map_err(|_| "Could not commit build dispatch intent.")?;

    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut st = BUILD_STATE.lock().await;
        st.cancel_tokens
            .insert(request.build_id.clone(), Arc::clone(&cancel));
    }

    let db_path = resolve_sqlite_db_path(studio.store.pool_handle())
        .await
        .map_err(|_| "Persistent database file path required for Job Object watchdog.")?;
    let staging_base: PathBuf = std::env::temp_dir().join("macrovix-stagef1-build");
    let cancel_bg = Arc::clone(&cancel);
    let local_spawns = Arc::new(AtomicUsize::new(0));
    let local_spawns_bg = Arc::clone(&local_spawns);
    let mut observer = DbBuildProcessObserver {
        store: studio.store.clone(),
        pool: studio.store.pool_handle().clone(),
        db_path,
        build_id: request.build_id.clone(),
        rt: tokio::runtime::Handle::current(),
        step_seq: std::sync::atomic::AtomicU64::new(0),
        last_witness_id: None,
        last_containment_id: None,
    };

    let join_res = tokio::task::spawn_blocking(move || {
        let svc = CSharpBuildService {
            spawn_attempts: local_spawns_bg,
        };
        svc.execute_build_with_observer(
            &project_root,
            &staging_base,
            &preview,
            BROKER_ACTOR,
            WORKSPACE,
            true,
            now_ms(),
            &cancel_bg,
            &mut observer,
        )
    })
    .await;

    {
        let mut st = BUILD_STATE.lock().await;
        st.cancel_tokens.remove(&request.build_id);
    }

    let build_res = match join_res {
        Ok(res) => res,
        Err(_) => {
            record_build_terminal_failure(
                studio,
                &request.build_id,
                "unknown",
                true,
                "C# build task panicked.",
            )
            .await?;
            return Err("C# build task panicked.");
        }
    };

    let res = match build_res {
        Ok(r) => r,
        Err(err_msg) => {
            let spawned = local_spawns.load(Ordering::Acquire) > 0;
            let lifecycle = if spawned { "unknown" } else { "failed" };
            record_build_terminal_failure(studio, &request.build_id, lifecycle, spawned, err_msg)
                .await?;
            return Err(err_msg);
        }
    };

    let spawned = local_spawns.load(Ordering::Acquire) > 0;
    let recovery_required = (res.cancelled && spawned) || res.timed_out || !res.quiescence_proven;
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
pub async fn build_workspace_run(
    studio: tauri::State<'_, Studio>,
    request: BuildWorkspaceRunInput,
) -> Result<BuildWorkspaceRunOutput, &'static str> {
    build_workspace_run_inner(&studio, request).await
}

pub(crate) async fn build_workspace_cancel_inner(
    request: BuildWorkspaceCancelInput,
) -> Result<BuildWorkspaceCancelOutput, &'static str> {
    validate_build_identifier(&request.build_id)?;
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

#[tauri::command]
pub async fn build_workspace_cancel(
    request: BuildWorkspaceCancelInput,
) -> Result<BuildWorkspaceCancelOutput, &'static str> {
    build_workspace_cancel_inner(request).await
}

pub(crate) async fn build_workspace_status_inner(
    studio: &Studio,
    request: BuildWorkspaceStatusInput,
) -> Result<BuildWorkspaceStatusOutput, &'static str> {
    let _grant_id = require_build_status_grant(studio).await?;
    {
        let services = studio.workbench_services.lock().await;
        if !services.contains_key(&request.project_id) {
            return Err("Project is not open in this workspace.");
        }
    }

    let unresolved_list = studio
        .store
        .unresolved_build_recovery_runs(WORKSPACE)
        .await
        .map_err(|_| "Build recovery state unavailable.")?;
    let recent = studio
        .store
        .list_build_runs(WORKSPACE, BROKER_ACTOR, 16)
        .await
        .map_err(|_| "Build history unavailable.")?;

    let unresolved_recovery = if let Some(r) = unresolved_list.first() {
        let witnesses = studio
            .store
            .list_build_process_witnesses(&r.build_id)
            .await
            .map_err(|_| "Build process witnesses unavailable.")?;
        let quiescence_records = studio
            .store
            .list_build_watchdog_quiescence(&r.build_id)
            .await
            .map_err(|_| "Failed to read build watchdog quiescence evidence.")?;
        let (avail, missing, status) = if witnesses.is_empty() {
            let staging_base = std::env::temp_dir().join("macrovix-stagef1-build");
            let staging_exists = r
                .staging_dir_name
                .as_deref()
                .map(|name| staging_base.join(name).exists())
                .unwrap_or(false);
            if staging_exists {
                (
                    "No process witness recorded".to_string(),
                    "Staging directory exists without recorded worker PID/creation time"
                        .to_string(),
                    "insufficient_evidence".to_string(),
                )
            } else {
                (
                    "Pre-spawn interruption confirmed (0 witnesses, no staging dir)".to_string(),
                    "None".to_string(),
                    "ready_for_verification".to_string(),
                )
            }
        } else {
            let mut any_active = false;
            let mut any_watchdog_active = false;
            let mut any_err = false;
            let mut missing_quiescence = 0usize;
            for w in &witnesses {
                match verify_process_identity_exited(w.root_pid, w.creation_time_100ns) {
                    Ok(ProcessExitVerification::StillActive) => any_active = true,
                    Ok(_) => {}
                    Err(_) => any_err = true,
                }
                if let (Some(wd_pid), Some(wd_ctime)) =
                    (w.watchdog_pid, w.watchdog_creation_time_100ns)
                    && matches!(
                        verify_process_identity_exited(wd_pid, wd_ctime),
                        Ok(ProcessExitVerification::StillActive)
                    )
                {
                    any_watchdog_active = true;
                }
                let matched = w.containment_instance_id.as_deref().is_some_and(|cid| {
                    quiescence_records.iter().any(|q| {
                        q.containment_instance_id == cid
                            && q.quiescence_proven
                            && q.active_processes == 0
                    })
                });
                if !matched {
                    missing_quiescence += 1;
                }
            }
            if any_active || any_watchdog_active {
                (
                    format!("{} process witness(es) recorded", witnesses.len()),
                    if any_active {
                        "Worker process still active in OS".to_string()
                    } else {
                        "Job watchdog is still terminating descendants and proving quiescence"
                            .to_string()
                    },
                    "process_still_active".to_string(),
                )
            } else if any_err {
                (
                    format!("{} process witness(es) recorded", witnesses.len()),
                    "OS kernel query failed for one or more witnesses".to_string(),
                    "insufficient_evidence".to_string(),
                )
            } else if missing_quiescence > 0 {
                (
                    format!("{} process witness(es) recorded", witnesses.len()),
                    format!(
                        "Verified Job Object watchdog quiescence (ActiveProcesses=0) is missing for {missing_quiescence} build step(s); recovery remains fail-closed."
                    ),
                    "insufficient_evidence".to_string(),
                )
            } else {
                (
                    format!(
                        "{} Job Object watchdog quiescence record(s) verified (ActiveProcesses=0)",
                        quiescence_records.len()
                    ),
                    "None".to_string(),
                    "ready_for_verification".to_string(),
                )
            }
        };
        Some(BuildRecoverySummaryDto {
            build_id: r.build_id.clone(),
            project_id: r.project_id.clone(),
            historical_lifecycle: r.lifecycle.clone(),
            error_message: r.error_message.clone(),
            created_at: r.created_at,
            updated_at: r.updated_at,
            witness_count: witnesses.len(),
            available_evidence_summary: avail,
            missing_evidence_summary: missing,
            verification_status: status,
            supported_next_action: "Verify and Resolve Recovery".to_string(),
        })
    } else {
        None
    };

    let recovery_blocked = unresolved_recovery.is_some();
    let supported_next_action = if recovery_blocked {
        "Verify process quiescence and resolve recovery before starting a new build.".to_string()
    } else {
        "Ready for controlled C# build preview.".to_string()
    };

    Ok(BuildWorkspaceStatusOutput {
        recovery_blocked,
        unresolved_recovery,
        recent_builds: recent
            .into_iter()
            .map(|b| BuildRunSummaryDto {
                build_id: b.build_id,
                project_id: b.project_id,
                assembly_name: b.assembly_name,
                lifecycle: b.lifecycle,
                recovery_required: b.recovery_required,
                error_message: b.error_message,
                created_at: b.created_at,
                updated_at: b.updated_at,
            })
            .collect(),
        supported_next_action,
    })
}

#[tauri::command]
pub async fn build_workspace_status(
    studio: tauri::State<'_, Studio>,
    request: BuildWorkspaceStatusInput,
) -> Result<BuildWorkspaceStatusOutput, &'static str> {
    build_workspace_status_inner(&studio, request).await
}

pub(crate) async fn build_workspace_resolve_recovery_inner(
    studio: &Studio,
    request: BuildWorkspaceResolveRecoveryInput,
) -> Result<BuildWorkspaceResolveRecoveryOutput, &'static str> {
    if !request.operator_confirmed {
        return Err("Explicit operator recovery verification action is required.");
    }
    validate_build_identifier(&request.build_id)?;
    let _grant_id = require_trusted_build_grant(studio).await?;
    {
        let services = studio.workbench_services.lock().await;
        if !services.contains_key(&request.project_id) {
            return Err("Project is not open in this workspace.");
        }
    }

    let row = studio
        .store
        .get_build_run(&request.build_id)
        .await
        .map_err(|_| "Build record unavailable.")?
        .ok_or("Build record not found.")?;

    if row.workspace_id != WORKSPACE
        || row.project_id != request.project_id
        || row.actor != BROKER_ACTOR
    {
        return Err("Build does not belong to the active workspace, project, or actor.");
    }
    if !row.recovery_required && row.lifecycle != "unknown" {
        return Err("Build does not require recovery.");
    }
    {
        let st = BUILD_STATE.lock().await;
        if st.cancel_tokens.contains_key(&request.build_id) {
            return Err("Cannot resolve recovery while build task is still active.");
        }
    }
    if studio
        .store
        .get_build_recovery_resolution(&request.build_id)
        .await
        .map_err(|_| "Recovery resolution history unavailable.")?
        .is_some()
    {
        return Err("Build recovery has already been resolved.");
    }

    let witnesses = studio
        .store
        .list_build_process_witnesses(&request.build_id)
        .await
        .map_err(|_| "Build process witnesses unavailable.")?;
    let quiescence_records = studio
        .store
        .list_build_watchdog_quiescence(&request.build_id)
        .await
        .map_err(|_| "Build watchdog quiescence records unavailable.")?;

    let staging_base = std::env::temp_dir().join("macrovix-stagef1-build");
    let resolution_id = generate_unpredictable_token("bres_", 16)?;
    let now = now_ms();

    let evidence = if let Some(last_w) = witnesses.last() {
        for w in &witnesses {
            match verify_process_identity_exited(w.root_pid, w.creation_time_100ns) {
                Ok(ProcessExitVerification::StillActive) => {
                    return Err("Cannot resolve recovery: build worker process is still active.");
                }
                Ok(_) => {}
                Err(_) => {
                    return Err(
                        "Cannot resolve recovery: OS kernel could not verify worker termination.",
                    );
                }
            }
            if let (Some(wd_pid), Some(wd_ctime)) = (w.watchdog_pid, w.watchdog_creation_time_100ns)
                && matches!(
                    verify_process_identity_exited(wd_pid, wd_ctime),
                    Ok(ProcessExitVerification::StillActive)
                )
            {
                return Err(
                    "Cannot resolve recovery: Job Object watchdog is still proving descendant quiescence.",
                );
            }
            let has_quiescence = w.containment_instance_id.as_deref().is_some_and(|cid| {
                quiescence_records.iter().any(|q| {
                    q.containment_instance_id == cid
                        && q.quiescence_proven
                        && q.active_processes == 0
                })
            });
            if !has_quiescence {
                return Err(
                    "Cannot resolve recovery: verified Job Object watchdog quiescence is missing for one or more build steps.",
                );
            }
        }
        if let Some(stg_name) = row.staging_dir_name.as_deref() {
            validate_build_identifier(stg_name)?;
            if !stg_name.starts_with("csb_stg_") {
                return Err("Invalid staging directory identifier on build record.");
            }
            let stg_path = staging_base.join(stg_name);
            if stg_path.exists() {
                safe_cleanup_build_staging(&staging_base, &stg_path, None).map_err(|_| {
                    "Cannot resolve recovery: staging directory cleanup or containment verification failed."
                })?;
            }
        }
        VerifiedBuildRecoveryEvidence::from_watchdog_quiescence(
            resolution_id,
            row.build_id.clone(),
            row.workspace_id.clone(),
            row.project_id.clone(),
            row.consent_id.clone(),
            last_w.root_pid,
            last_w.creation_time_100ns,
            &quiescence_records,
            now,
        )
        .map_err(|_| "Watchdog quiescence evidence failed verification.")?
    } else {
        let staging_exists = row
            .staging_dir_name
            .as_deref()
            .map(|name| staging_base.join(name).exists())
            .unwrap_or(false);
        if staging_exists {
            return Err(
                "Insufficient recovery evidence: staging directory exists without a recorded process witness.",
            );
        }
        VerifiedBuildRecoveryEvidence::from_pre_spawn_absence(
            resolution_id,
            row.build_id.clone(),
            row.workspace_id.clone(),
            row.project_id.clone(),
            row.consent_id.clone(),
            now,
            true,
        )
        .map_err(|_| "Pre-spawn absence verification failed.")?
    };

    studio
        .store
        .record_build_recovery_resolution(&evidence, BROKER_ACTOR, now)
        .await
        .map_err(|_| "Could not persist build recovery resolution.")?;

    {
        let mut st = BUILD_STATE.lock().await;
        st.previews.clear();
        st.preview_order.clear();
    }

    Ok(BuildWorkspaceResolveRecoveryOutput {
        build_id: row.build_id,
        resolved: true,
        historical_lifecycle: row.lifecycle,
        evidence_kind: evidence.evidence_kind().to_string(),
        evidence_digest: evidence.evidence_digest().to_string(),
        resolved_at: now,
    })
}

#[tauri::command]
pub async fn build_workspace_resolve_recovery(
    studio: tauri::State<'_, Studio>,
    request: BuildWorkspaceResolveRecoveryInput,
) -> Result<BuildWorkspaceResolveRecoveryOutput, &'static str> {
    build_workspace_resolve_recovery_inner(&studio, request).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution_commands::ExecutionHostState;
    use crate::execution_commands::tests::{
        TestResources, await_owner_helper_ready, run_disposable_test, spawn_owner_helper,
    };
    use macrovix_platform_core::CapabilityRegistry;
    use macrovix_protocol::CreateProjectRequest;
    use macrovix_workbench::{ProjectService, WorkbenchStore};
    use std::collections::HashMap;
    use std::sync::atomic::AtomicU64;
    use std::time::Duration;

    async fn disposable_build_studio(tag: &str) -> (Studio, PathBuf, String, PathBuf) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("macrovix_build_cmd_{tag}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let store = macrovix_database::Store::open(&dir.join("studio.sqlite3"))
            .await
            .unwrap();
        store.ensure_workspace(WORKSPACE, &dir).await.unwrap();
        store
            .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
            .await
            .unwrap();

        let proj_dir = dir.join("proj_b");
        std::fs::create_dir_all(&proj_dir).unwrap();
        let svc = ProjectService::new(proj_dir.clone());
        let created = svc
            .create_project(&CreateProjectRequest {
                name: "Proj B".to_string(),
                template: "empty".to_string(),
                source_dir: None,
            })
            .unwrap();
        let proj_id = created.project.project_id.clone();
        WorkbenchStore::new(&store)
            .register_project(WORKSPACE, &proj_id, "Proj B", &created.manifest_path)
            .await
            .unwrap();

        let mut services = HashMap::new();
        services.insert(proj_id.clone(), svc);

        let studio = Studio {
            store,
            data_directory: dir.clone(),
            mock: Mutex::new(None),
            capabilities: Mutex::new(CapabilityRegistry::new()),
            workbench_services: Mutex::new(services),
            gate_log: None,
            gate_sequence: AtomicU64::new(0),
            language_indexes: std::sync::Mutex::new(BTreeMap::new()),
            execution_state: Mutex::new(ExecutionHostState::default()),
        };
        (studio, dir, proj_id, proj_dir)
    }

    /// Serializes the tests that drive production code touching the process-global
    /// `BUILD_STATE`.
    ///
    /// Production hosts exactly one workspace per process (`WORKSPACE` and `BROKER_ACTOR` are
    /// compile-time constants and `main` manages a single `Studio`), so clearing every pending
    /// preview on a recovery incident is exactly a workspace-wide invalidation. Tests instead
    /// open an independent `Store` each while sharing the one real `BUILD_STATE`, which
    /// production never does: without this lock one test's incident erases another test's
    /// pending preview. Each such test holds the lock for its whole body, which restores the
    /// 1:1 ownership production assumes. Unrelated tests never take it, so their concurrency is
    /// unchanged. The mutex is not reentrant: acquire it once per test.
    static BUILD_STATE_TEST_LOCK: std::sync::LazyLock<tokio::sync::Mutex<()>> =
        std::sync::LazyLock::new(|| tokio::sync::Mutex::new(()));

    fn clear_build_state(st: &mut BuildWorkspaceState) {
        st.previews.clear();
        st.preview_order.clear();
        st.cancel_tokens.clear();
    }

    /// Restores the shared preview and cancel-token maps. Only called while
    /// `BUILD_STATE_TEST_LOCK` is held; no production path keeps `BUILD_STATE` across an
    /// `.await`, so a test that owns the test lock owns `BUILD_STATE` outright.
    fn reset_build_state() {
        match BUILD_STATE.try_lock() {
            Ok(mut st) => clear_build_state(&mut st),
            Err(_) => {
                // Unreachable while the test lock is held. Restore from a helper thread anyway,
                // because `blocking_lock` may not be called on a runtime thread.
                let _ = std::thread::spawn(|| clear_build_state(&mut BUILD_STATE.blocking_lock()))
                    .join();
            }
        }
    }

    /// Exclusive hold on `BUILD_STATE` for one test body.
    ///
    /// Drops in the order the next test needs: the shared state is restored first, then the
    /// lock is released, including while a panic unwinds. A failing test therefore neither
    /// deadlocks the others nor leaks its previews or cancel tokens into them.
    struct BuildStateTestGuard(Option<tokio::sync::MutexGuard<'static, ()>>);

    impl Drop for BuildStateTestGuard {
        fn drop(&mut self) {
            reset_build_state();
            self.0.take();
        }
    }

    async fn exclusive_build_state() -> BuildStateTestGuard {
        let guard = BUILD_STATE_TEST_LOCK.lock().await;
        reset_build_state();
        BuildStateTestGuard(Some(guard))
    }

    /// Opens an isolated store, takes the shared build state and registers both for cleanup:
    /// the prologue of every single-store test in this module that issues build previews. Tests
    /// that fan work out to their own tasks take the state inside those tasks instead.
    async fn isolated_build_test(
        res: &TestResources,
        tag: &str,
    ) -> (BuildStateTestGuard, Studio, PathBuf, String, PathBuf) {
        let build_state = exclusive_build_state().await;
        let (studio, dir, proj_id, proj_dir) = disposable_build_studio(tag).await;
        res.own_dir(dir.clone());
        res.own_pool(studio.store.pool_handle());
        (build_state, studio, dir, proj_id, proj_dir)
    }

    /// Records a build that was `running` when its owning process died and lets the production
    /// startup reconciliation turn it into an unresolved recovery incident.
    async fn seed_interrupted_build(
        studio: &Studio,
        project_id: &str,
        grant_id: i64,
        build_id: &str,
    ) {
        let consent_id = format!("bcons_{build_id}");
        sqlx::query(
            "INSERT INTO build_consents(consent_id, actor, workspace_id, project_id, grant_id, assembly_name, target_framework, source_revision, csproj_sha256, dotnet_sha256, issued_at, expires_at, consumed_at, consumed_build_id)
             VALUES (?, ?, ?, ?, ?, 'IsoApp', 'net10.0', 'rev', 'csproj', 'dotnet', 1000, 9999999999, 1000, ?)",
        )
        .bind(&consent_id)
        .bind(BROKER_ACTOR)
        .bind(WORKSPACE)
        .bind(project_id)
        .bind(grant_id)
        .bind(build_id)
        .execute(studio.store.pool_handle())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO build_runs(build_id, actor, workspace_id, project_id, grant_id, consent_id, assembly_name, target_framework, source_revision, csproj_sha256, lifecycle, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, 'IsoApp', 'net10.0', 'rev', 'csproj', 'running', 1000, 1000)",
        )
        .bind(build_id)
        .bind(BROKER_ACTOR)
        .bind(WORKSPACE)
        .bind(project_id)
        .bind(grant_id)
        .bind(&consent_id)
        .execute(studio.store.pool_handle())
        .await
        .unwrap();
        let reconciled = studio
            .store
            .reconcile_interrupted_runs_on_startup(now_ms())
            .await
            .unwrap();
        assert!(reconciled >= 1);
    }

    fn preview_request(project_id: &str, build_id: &str) -> BuildWorkspacePreviewInput {
        BuildWorkspacePreviewInput {
            project_id: project_id.to_string(),
            build_id: build_id.to_string(),
            assembly_name: "IsoApp".into(),
            target_framework: "net10.0".into(),
            source_rel_paths: vec!["src/Program.cs".into()],
            timeout_ms: 25_000,
        }
    }

    fn run_request(project_id: &str, build_id: &str, preview_id: &str) -> BuildWorkspaceRunInput {
        BuildWorkspaceRunInput {
            project_id: project_id.to_string(),
            build_id: build_id.to_string(),
            preview_id: preview_id.to_string(),
            operator_confirmed: true,
        }
    }

    #[test]
    fn f1_command_path_fresh_build_escape_durable_outcomes_replay_and_auth() {
        run_disposable_test(|res| async move {
            let (_build_state, studio, dir, proj_id, proj_dir) =
                isolated_build_test(&res, "fresh").await;
            let future = SystemTime::now() + Duration::from_secs(600);
            let grant_id = studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::BuildWorkspace, future)
                .await
                .unwrap();

            std::fs::create_dir_all(proj_dir.join("src")).unwrap();
            let exec_sentinel = dir.join("never_executed.txt");
            let prog = format!(
                "using System;\nusing System.IO;\nFile.WriteAllText(@\"{}\", \"RAN\");\nConsole.WriteLine(\"OK\");\n",
                exec_sentinel.display()
            );
            std::fs::write(proj_dir.join("src/Program.cs"), prog.as_bytes()).unwrap();
            std::fs::write(proj_dir.join("src/Bad.cs"), b"syntax error;\n").unwrap();

            // 1. Escape & prefix tricks refused
            for bad_id in ["../escape", "C:\\Windows\\Temp", "\\\\?\\C:\\temp", "C:rel"] {
                let res = build_workspace_preview_inner(
                    &studio,
                    BuildWorkspacePreviewInput {
                        project_id: proj_id.clone(),
                        build_id: bad_id.to_string(),
                        assembly_name: "CmdApp".into(),
                        target_framework: "net10.0".into(),
                        source_rel_paths: vec!["src/Program.cs".into()],
                        timeout_ms: 25_000,
                    },
                )
                .await;
                assert!(
                    res.is_err(),
                    "expected invalid build_id rejection for {bad_id}"
                );
            }

            // 2. Fresh production build (NO test-prepared staging assets!)
            let bid_ok = format!("cmd_ok_{}", now_ms());
            let prev_ok = build_workspace_preview_inner(
                &studio,
                BuildWorkspacePreviewInput {
                    project_id: proj_id.clone(),
                    build_id: bid_ok.clone(),
                    assembly_name: "CmdApp".into(),
                    target_framework: "net10.0".into(),
                    source_rel_paths: vec!["src/Program.cs".into()],
                    timeout_ms: 25_000,
                },
            )
            .await
            .expect("preview ok");
            assert!(prev_ok.preview_id.starts_with("csb_prev_"));

            let run_ok = build_workspace_run_inner(
                &studio,
                BuildWorkspaceRunInput {
                    project_id: proj_id.clone(),
                    build_id: bid_ok.clone(),
                    preview_id: prev_ok.preview_id.clone(),
                    operator_confirmed: true,
                },
            )
            .await
            .expect("fresh production build succeeds");
            assert_eq!(run_ok.lifecycle, "completed");
            assert!(!run_ok.recovery_required);
            let manifest = run_ok.output_manifest.expect("output manifest");
            assert_eq!(manifest.dll_sha256.len(), 64);
            assert!(!exec_sentinel.exists(), "Build must never auto-execute");

            let db_ok = studio.store.get_build_run(&bid_ok).await.unwrap().unwrap();
            assert_eq!(db_ok.lifecycle, "completed");
            assert!(!db_ok.recovery_required);

            // 3. Replay & duplicate build_id refused
            let replay = build_workspace_run_inner(
                &studio,
                BuildWorkspaceRunInput {
                    project_id: proj_id.clone(),
                    build_id: bid_ok.clone(),
                    preview_id: prev_ok.preview_id.clone(),
                    operator_confirmed: true,
                },
            )
            .await;
            assert!(replay.is_err());

            let dup_id = build_workspace_preview_inner(
                &studio,
                BuildWorkspacePreviewInput {
                    project_id: proj_id.clone(),
                    build_id: bid_ok.clone(),
                    assembly_name: "CmdApp".into(),
                    target_framework: "net10.0".into(),
                    source_rel_paths: vec!["src/Program.cs".into()],
                    timeout_ms: 25_000,
                },
            )
            .await;
            assert!(dup_id.is_err());

            // 4. Source substitution after preview -> Err + durable 'failed' (NOT 'running') + no replay
            let bid_sub = format!("cmd_sub_{}", now_ms());
            let prev_sub = build_workspace_preview_inner(
                &studio,
                BuildWorkspacePreviewInput {
                    project_id: proj_id.clone(),
                    build_id: bid_sub.clone(),
                    assembly_name: "CmdApp".into(),
                    target_framework: "net10.0".into(),
                    source_rel_paths: vec!["src/Program.cs".into()],
                    timeout_ms: 25_000,
                },
            )
            .await
            .unwrap();
            std::fs::write(proj_dir.join("src/Program.cs"), b"// tampered\n").unwrap();
            let run_sub = build_workspace_run_inner(
                &studio,
                BuildWorkspaceRunInput {
                    project_id: proj_id.clone(),
                    build_id: bid_sub.clone(),
                    preview_id: prev_sub.preview_id.clone(),
                    operator_confirmed: true,
                },
            )
            .await;
            assert!(run_sub.is_err());
            let db_sub = studio.store.get_build_run(&bid_sub).await.unwrap().unwrap();
            assert_eq!(db_sub.lifecycle, "failed");
            assert!(!db_sub.recovery_required);

            // 5. Compiler error -> durable 'failed' + diagnostics
            let bid_bad = format!("cmd_bad_{}", now_ms());
            let prev_bad = build_workspace_preview_inner(
                &studio,
                BuildWorkspacePreviewInput {
                    project_id: proj_id.clone(),
                    build_id: bid_bad.clone(),
                    assembly_name: "CmdApp".into(),
                    target_framework: "net10.0".into(),
                    source_rel_paths: vec!["src/Bad.cs".into()],
                    timeout_ms: 25_000,
                },
            )
            .await
            .unwrap();
            let run_bad = build_workspace_run_inner(
                &studio,
                BuildWorkspaceRunInput {
                    project_id: proj_id.clone(),
                    build_id: bid_bad.clone(),
                    preview_id: prev_bad.preview_id.clone(),
                    operator_confirmed: true,
                },
            )
            .await
            .unwrap();
            assert_eq!(run_bad.lifecycle, "failed");
            assert!(!run_bad.diagnostics.is_empty());
            let db_bad = studio.store.get_build_run(&bid_bad).await.unwrap().unwrap();
            assert_eq!(db_bad.lifecycle, "failed");

            // 6. Revoked authorization refused at dispatch
            std::fs::write(proj_dir.join("src/Program.cs"), prog.as_bytes()).unwrap();
            let bid_rev = format!("cmd_rev_{}", now_ms());
            let prev_rev = build_workspace_preview_inner(
                &studio,
                BuildWorkspacePreviewInput {
                    project_id: proj_id.clone(),
                    build_id: bid_rev.clone(),
                    assembly_name: "CmdApp".into(),
                    target_framework: "net10.0".into(),
                    source_rel_paths: vec!["src/Program.cs".into()],
                    timeout_ms: 25_000,
                },
            )
            .await
            .unwrap();
            studio.store.revoke_grant(grant_id).await.unwrap();
            let run_rev = build_workspace_run_inner(
                &studio,
                BuildWorkspaceRunInput {
                    project_id: proj_id.clone(),
                    build_id: bid_rev.clone(),
                    preview_id: prev_rev.preview_id.clone(),
                    operator_confirmed: true,
                },
            )
            .await;
            assert!(run_rev.is_err());
        });
    }

    #[test]
    fn f1_command_path_deadline_and_expired_preview_are_durable() {
        run_disposable_test(|res| async move {
            let (_build_state, studio, _dir, proj_id, proj_dir) =
                isolated_build_test(&res, "deadline").await;
            studio
                .store
                .issue_grant(
                    BROKER_ACTOR,
                    WORKSPACE,
                    Scope::BuildWorkspace,
                    SystemTime::now() + Duration::from_secs(600),
                )
                .await
                .unwrap();
            std::fs::create_dir_all(proj_dir.join("src")).unwrap();
            // Real compiler workload under the source-size limit, with the public minimum deadline.
            let mut source = String::from("System.Console.WriteLine(\"NEVER_EXECUTED\");\n");
            for i in 0..60_000 {
                source.push_str(&format!(
                    "public class C{i} {{ public int Value {{ get; set; }} }}\n"
                ));
            }
            std::fs::write(proj_dir.join("src/Program.cs"), source).unwrap();
            let request = |build_id: String| BuildWorkspacePreviewInput {
                project_id: proj_id.clone(),
                build_id,
                assembly_name: "DeadlineApp".into(),
                target_framework: "net10.0".into(),
                source_rel_paths: vec!["src/Program.cs".into()],
                timeout_ms: 1_000,
            };
            let expired_id = format!("cmd_exp_{}", now_ms());
            let expired = build_workspace_preview_inner(&studio, request(expired_id.clone()))
                .await
                .unwrap();
            BUILD_STATE
                .lock()
                .await
                .previews
                .get_mut(&expired.preview_id)
                .unwrap()
                .expires_at_epoch_ms = now_ms() - 1;
            assert!(
                build_workspace_run_inner(
                    &studio,
                    BuildWorkspaceRunInput {
                        project_id: proj_id.clone(),
                        build_id: expired_id.clone(),
                        preview_id: expired.preview_id,
                        operator_confirmed: true,
                    }
                )
                .await
                .is_err()
            );
            assert!(
                studio
                    .store
                    .get_build_run(&expired_id)
                    .await
                    .unwrap()
                    .is_none()
            );

            let timeout_id = format!("cmd_to_{}", now_ms());
            let preview = build_workspace_preview_inner(&studio, request(timeout_id.clone()))
                .await
                .unwrap();
            let pending_id = format!("cmd_pending_{}", now_ms());
            let pending = build_workspace_preview_inner(&studio, request(pending_id.clone()))
                .await
                .unwrap();
            let outcome = build_workspace_run_inner(
                &studio,
                BuildWorkspaceRunInput {
                    project_id: proj_id.clone(),
                    build_id: timeout_id.clone(),
                    preview_id: preview.preview_id.clone(),
                    operator_confirmed: true,
                },
            )
            .await
            .unwrap();
            assert!(outcome.timed_out);
            assert_eq!(outcome.lifecycle, "unknown");
            assert!(outcome.recovery_required);
            let stored = studio
                .store
                .get_build_run(&timeout_id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(stored.lifecycle, "unknown");
            assert!(stored.recovery_required);
            // Recovery blocks dispatch even for a preview issued before the timeout.
            assert!(
                build_workspace_run_inner(
                    &studio,
                    BuildWorkspaceRunInput {
                        project_id: proj_id.clone(),
                        build_id: pending_id.clone(),
                        preview_id: pending.preview_id,
                        operator_confirmed: true,
                    }
                )
                .await
                .is_err()
            );
            assert!(
                studio
                    .store
                    .get_build_run(&pending_id)
                    .await
                    .unwrap()
                    .is_none()
            );
            assert!(
                build_workspace_run_inner(
                    &studio,
                    BuildWorkspaceRunInput {
                        project_id: proj_id.clone(),
                        build_id: timeout_id,
                        preview_id: preview.preview_id,
                        operator_confirmed: true,
                    }
                )
                .await
                .is_err()
            );
        });
    }

    #[test]
    fn f1_command_path_cancel_restart_reconciliation_and_recovery_blocking() {
        run_disposable_test(|res| async move {
            let (_build_state, studio, _dir, proj_id, proj_dir) =
                isolated_build_test(&res, "rec").await;
            let future = SystemTime::now() + Duration::from_secs(600);
            let grant_id = studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::BuildWorkspace, future)
                .await
                .unwrap();

            std::fs::create_dir_all(proj_dir.join("src")).unwrap();
            std::fs::write(
                proj_dir.join("src/Program.cs"),
                b"using System;\nConsole.WriteLine(\"REC_OK\");\n",
            )
            .unwrap();

            // 1. In-flight cancellation through command path
            let bid_can = format!("cmd_can_{}", now_ms());
            let prev_can = build_workspace_preview_inner(
                &studio,
                BuildWorkspacePreviewInput {
                    project_id: proj_id.clone(),
                    build_id: bid_can.clone(),
                    assembly_name: "RecApp".into(),
                    target_framework: "net10.0".into(),
                    source_rel_paths: vec!["src/Program.cs".into()],
                    timeout_ms: 25_000,
                },
            )
            .await
            .unwrap();

            let bid_can_clone = bid_can.clone();
            let staging_name = BUILD_STATE.lock().await.previews[&prev_can.preview_id]
                .staging_dir_name
                .clone();
            let asset_directory = std::env::temp_dir()
                .join("macrovix-stagef1-build")
                .join(staging_name)
                .join("obj");
            let cancel_task = tokio::spawn(async move {
                // Synchronize with actual asset preparation, not a timing guess before
                // the durable intent/cancel token has been registered.
                let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
                while !asset_directory.is_dir() {
                    assert!(
                        tokio::time::Instant::now() < deadline,
                        "Build never reached asset preparation"
                    );
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                build_workspace_cancel_inner(BuildWorkspaceCancelInput {
                    build_id: bid_can_clone,
                })
                .await
            });

            let run_can = build_workspace_run_inner(
                &studio,
                BuildWorkspaceRunInput {
                    project_id: proj_id.clone(),
                    build_id: bid_can.clone(),
                    preview_id: prev_can.preview_id.clone(),
                    operator_confirmed: true,
                },
            )
            .await
            .unwrap();
            assert!(cancel_task.await.unwrap().unwrap().cancelled);
            assert!(run_can.cancelled);
            assert_eq!(run_can.lifecycle, "cancelled");
            assert!(
                run_can.recovery_required,
                "Cancellation happened after worker dispatch"
            );
            let db_can = studio.store.get_build_run(&bid_can).await.unwrap().unwrap();
            assert_eq!(db_can.lifecycle, "cancelled");

            // If cancellation triggered recovery_required, verify & resolve it via production recovery command
            if db_can.recovery_required {
                assert!(
                    build_workspace_preview_inner(
                        &studio,
                        BuildWorkspacePreviewInput {
                            project_id: proj_id.clone(),
                            build_id: format!("cmd_blk_{}", now_ms()),
                            assembly_name: "RecApp".into(),
                            target_framework: "net10.0".into(),
                            source_rel_paths: vec!["src/Program.cs".into()],
                            timeout_ms: 25_000,
                        },
                    )
                    .await
                    .is_err()
                );
                let rec = build_workspace_resolve_recovery_inner(
                    &studio,
                    BuildWorkspaceResolveRecoveryInput {
                        project_id: proj_id.clone(),
                        build_id: bid_can.clone(),
                        operator_confirmed: true,
                    },
                )
                .await
                .expect("production recovery resolves after verified quiescence");
                assert!(rec.resolved);
                assert_eq!(rec.evidence_digest.len(), 64);
            }

            // 2. Simulate interrupted running build on restart -> reconciled to unknown + recovery_required=1
            let bid_crash = format!("cmd_crash_{}", now_ms());
            let cid_crash = format!("bcons_crash_{}", now_ms());
            sqlx::query(
                "INSERT INTO build_consents(consent_id, actor, workspace_id, project_id, grant_id, assembly_name, target_framework, source_revision, csproj_sha256, dotnet_sha256, issued_at, expires_at, consumed_at, consumed_build_id)
                 VALUES (?, ?, ?, ?, ?, 'RecApp', 'net10.0', 'rev', 'csproj', 'dotnet', 1000, 9999999999, 1000, ?)",
            )
            .bind(&cid_crash)
            .bind(BROKER_ACTOR)
            .bind(WORKSPACE)
            .bind(&proj_id)
            .bind(grant_id)
            .bind(&bid_crash)
            .execute(studio.store.pool_handle())
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO build_runs(build_id, actor, workspace_id, project_id, grant_id, consent_id, assembly_name, target_framework, source_revision, csproj_sha256, lifecycle, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, 'RecApp', 'net10.0', 'rev', 'csproj', 'running', 1000, 1000)",
            )
            .bind(&bid_crash)
            .bind(BROKER_ACTOR)
            .bind(WORKSPACE)
            .bind(&proj_id)
            .bind(grant_id)
            .bind(&cid_crash)
            .execute(studio.store.pool_handle())
            .await
            .unwrap();

            let reconciled = studio
                .store
                .reconcile_interrupted_runs_on_startup(now_ms())
                .await
                .unwrap();
            assert!(reconciled >= 1);
            let db_crash = studio
                .store
                .get_build_run(&bid_crash)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(db_crash.lifecycle, "unknown");
            assert!(db_crash.recovery_required);

            // Blocked while recovery_required=1
            assert!(
                build_workspace_preview_inner(
                    &studio,
                    BuildWorkspacePreviewInput {
                        project_id: proj_id.clone(),
                        build_id: format!("cmd_after_crash_{}", now_ms()),
                        assembly_name: "RecApp".into(),
                        target_framework: "net10.0".into(),
                        source_rel_paths: vec!["src/Program.cs".into()],
                        timeout_ms: 25_000,
                    },
                )
                .await
                .is_err()
            );

            // Resolve recovery via production recovery command -> builds unblocked, historical 'unknown' preserved
            let rec_crash = build_workspace_resolve_recovery_inner(
                &studio,
                BuildWorkspaceResolveRecoveryInput {
                    project_id: proj_id.clone(),
                    build_id: bid_crash.clone(),
                    operator_confirmed: true,
                },
            )
            .await
            .expect("pre-spawn seeded crash resolves cleanly");
            assert!(rec_crash.resolved);
            assert_eq!(rec_crash.historical_lifecycle, "unknown");
            assert_eq!(rec_crash.evidence_kind, "pre_spawn_no_worker_dispatched");
            let db_crash_after = studio
                .store
                .get_build_run(&bid_crash)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(db_crash_after.lifecycle, "unknown");
            assert!(!db_crash_after.recovery_required);
            let prev_after = build_workspace_preview_inner(
                &studio,
                BuildWorkspacePreviewInput {
                    project_id: proj_id.clone(),
                    build_id: format!("cmd_unblk_{}", now_ms()),
                    assembly_name: "RecApp".into(),
                    target_framework: "net10.0".into(),
                    source_rel_paths: vec!["src/Program.cs".into()],
                    timeout_ms: 25_000,
                },
            )
            .await;
            assert!(prev_after.is_ok());
        });
    }

    #[test]
    fn f1_r3_status_auth_cross_workspace_and_recovery_denials() {
        run_disposable_test(|res| async move {
            let (_build_state, studio, _dir, proj_id, _proj_dir) =
                isolated_build_test(&res, "r3auth").await;

            // 1. Unauthorized status access rejected (no grant yet)
            assert!(
                build_workspace_status_inner(
                    &studio,
                    BuildWorkspaceStatusInput {
                        project_id: proj_id.clone(),
                    },
                )
                .await
                .is_err()
            );

            let future = SystemTime::now() + Duration::from_secs(600);
            let _grant_id = studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::BuildWorkspace, future)
                .await
                .unwrap();

            // 2. Cross-workspace / unknown project status access rejected
            assert!(
                build_workspace_status_inner(
                    &studio,
                    BuildWorkspaceStatusInput {
                        project_id: "proj_other_workspace".into(),
                    },
                )
                .await
                .is_err()
            );

            // 3. Valid status returns unblocked initially
            let st0 = build_workspace_status_inner(
                &studio,
                BuildWorkspaceStatusInput {
                    project_id: proj_id.clone(),
                },
            )
            .await
            .unwrap();
            assert!(!st0.recovery_blocked);
            assert!(st0.unresolved_recovery.is_none());

            // 4. Unconfirmed recovery resolution rejected & nonexistent build rejected
            assert!(
                build_workspace_resolve_recovery_inner(
                    &studio,
                    BuildWorkspaceResolveRecoveryInput {
                        project_id: proj_id.clone(),
                        build_id: "nonexistent_build".into(),
                        operator_confirmed: false,
                    },
                )
                .await
                .is_err()
            );
            assert!(
                build_workspace_resolve_recovery_inner(
                    &studio,
                    BuildWorkspaceResolveRecoveryInput {
                        project_id: proj_id.clone(),
                        build_id: "nonexistent_build".into(),
                        operator_confirmed: true,
                    },
                )
                .await
                .is_err()
            );
        });
    }

    #[test]
    fn f1_r4_actual_inflight_os_crash_restart_recovery_and_fresh_rebuild() {
        run_disposable_test(|res| async move {
            let (_build_state, studio, dir, proj_id, proj_dir) =
                isolated_build_test(&res, "r4crash").await;
            let future = SystemTime::now() + Duration::from_secs(600);
            let grant_id = studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::BuildWorkspace, future)
                .await
                .unwrap();

            std::fs::create_dir_all(proj_dir.join("src")).unwrap();
            std::fs::write(
                proj_dir.join("src/Program.cs"),
                b"using System;\nConsole.WriteLine(\"R4_OK\");\n",
            )
            .unwrap();

            let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .to_path_buf();
            let helper_exe = repo_root.join(r"target\debug\examples\f1_crash_owner_helper.exe");
            assert!(
                helper_exe.is_file(),
                "Build f1_crash_owner_helper first: cargo build -p macrovix-studio --example f1_crash_owner_helper"
            );

            let db_path = dir.join("studio.sqlite3");
            let staging_base = std::env::temp_dir().join("macrovix-stagef1-build");
            let bid_crash = format!("r4_crash_{}", now_ms());
            let ready_file = dir.join("r4_ready.json");

            // Drop Studio DB handle before spawning independent OS process against same disposable DB
            drop(studio);

            let mut child = spawn_owner_helper(
                &helper_exe,
                &[
                    &db_path,
                    &proj_dir,
                    &staging_base,
                    std::path::Path::new(&proj_id),
                    std::path::Path::new(&bid_crash),
                    std::path::Path::new(&grant_id.to_string()),
                    &ready_file,
                ],
            );
            let (ready, startup_elapsed) =
                await_owner_helper_ready(&mut child, &ready_file, Duration::from_secs(15)).await;
            assert_eq!(
                ready["buildId"].as_str(),
                Some(bid_crash.as_str()),
                "readiness must be published for the build this test dispatched"
            );
            let root_pid = ready["rootPid"].as_u64().unwrap() as u32;
            let creation_time = ready["creationTime100ns"].as_u64().unwrap();
            assert!(root_pid > 0 && creation_time > 0);
            eprintln!(
                "[f1-r4] crash owner helper ready after {startup_elapsed:?} (root_pid={root_pid})"
            );

            // Abruptly terminate the build-owning OS process mid-flight
            child.kill().expect("kill build owner");
            let _ = child.wait();

            // Wait briefly and verify OS-level termination of worker via Job Object KILL_ON_CLOSE
            let kill_deadline = std::time::Instant::now() + Duration::from_secs(3);
            loop {
                match verify_process_identity_exited(root_pid, creation_time) {
                    Ok(ProcessExitVerification::StillActive) => {
                        if std::time::Instant::now() >= kill_deadline {
                            panic!("worker PID {root_pid} survived owner termination");
                        }
                        tokio::time::sleep(Duration::from_millis(25)).await;
                    }
                    Ok(_) => break,
                    Err(e) => panic!("kernel verification error: {e}"),
                }
            }

            // Restart Studio against the exact same disposable SQLite DB & wait briefly for
            // the out-of-process Job Object watchdog to finish terminating and persist quiescence.
            let restarted_store = macrovix_database::Store::open(&db_path).await.unwrap();
            res.own_pool(restarted_store.pool_handle());
            let q_deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                let q = restarted_store
                    .list_build_watchdog_quiescence(&bid_crash)
                    .await
                    .unwrap();
                if q.iter()
                    .any(|r| r.quiescence_proven && r.active_processes == 0)
                {
                    break;
                }
                if std::time::Instant::now() >= q_deadline {
                    panic!("watchdog did not persist quiescence for {bid_crash}");
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            let reconciled = restarted_store
                .reconcile_interrupted_runs_on_startup(now_ms())
                .await
                .unwrap();
            assert!(reconciled >= 1);

            let svc = ProjectService::new(proj_dir.clone());
            let mut services = HashMap::new();
            services.insert(proj_id.clone(), svc);
            let studio2 = Studio {
                store: restarted_store,
                data_directory: dir.clone(),
                mock: Mutex::new(None),
                capabilities: Mutex::new(CapabilityRegistry::new()),
                workbench_services: Mutex::new(services),
                gate_log: None,
                gate_sequence: AtomicU64::new(0),
                language_indexes: std::sync::Mutex::new(BTreeMap::new()),
                execution_state: Mutex::new(ExecutionHostState::default()),
            };

            let st_blocked = build_workspace_status_inner(
                &studio2,
                BuildWorkspaceStatusInput {
                    project_id: proj_id.clone(),
                },
            )
            .await
            .unwrap();
            assert!(st_blocked.recovery_blocked);
            let unres = st_blocked.unresolved_recovery.unwrap();
            assert_eq!(unres.build_id, bid_crash);
            assert_eq!(unres.historical_lifecycle, "unknown");
            assert!(unres.witness_count >= 1);

            // New preview blocked during unresolved recovery
            assert!(
                build_workspace_preview_inner(
                    &studio2,
                    BuildWorkspacePreviewInput {
                        project_id: proj_id.clone(),
                        build_id: format!("r4_blocked_{}", now_ms()),
                        assembly_name: "CrashApp".into(),
                        target_framework: "net10.0".into(),
                        source_rel_paths: vec!["src/Program.cs".into()],
                        timeout_ms: 25_000,
                    },
                )
                .await
                .is_err()
            );

            // Resolve recovery via production backend verification
            let rec = build_workspace_resolve_recovery_inner(
                &studio2,
                BuildWorkspaceResolveRecoveryInput {
                    project_id: proj_id.clone(),
                    build_id: bid_crash.clone(),
                    operator_confirmed: true,
                },
            )
            .await
            .expect("production recovery succeeds with verified witness");
            assert!(rec.resolved);
            assert_eq!(rec.historical_lifecycle, "unknown");
            assert_eq!(rec.evidence_kind, "job_object_quiescence_witness");

            // Duplicate resolution refused
            assert!(
                build_workspace_resolve_recovery_inner(
                    &studio2,
                    BuildWorkspaceResolveRecoveryInput {
                        project_id: proj_id.clone(),
                        build_id: bid_crash.clone(),
                        operator_confirmed: true,
                    },
                )
                .await
                .is_err()
            );

            // Fresh preview + authorization + build succeeds cleanly
            let bid_fresh = format!("r4_fresh_{}", now_ms());
            let prev_fresh = build_workspace_preview_inner(
                &studio2,
                BuildWorkspacePreviewInput {
                    project_id: proj_id.clone(),
                    build_id: bid_fresh.clone(),
                    assembly_name: "CrashApp".into(),
                    target_framework: "net10.0".into(),
                    source_rel_paths: vec!["src/Program.cs".into()],
                    timeout_ms: 25_000,
                },
            )
            .await
            .unwrap();
            let run_fresh = build_workspace_run_inner(
                &studio2,
                BuildWorkspaceRunInput {
                    project_id: proj_id.clone(),
                    build_id: bid_fresh.clone(),
                    preview_id: prev_fresh.preview_id,
                    operator_confirmed: true,
                },
            )
            .await
            .unwrap();
            assert_eq!(run_fresh.lifecycle, "completed");
        });
    }

    #[test]
    fn f1_r5_dual_process_crash_fails_closed_and_watchdog_binary_matches_pinned_sha256() {
        run_disposable_test(|res| async move {
            // 1. Verify staged macrovix-job-watchdog.exe exists and matches build-time SHA-256 provenance.
            let wd_exe = resolve_watchdog_executable().expect("watchdog companion must be staged");
            let actual_sha =
                macrovix_execution_manager::external_worker::sha256_hex_file(&wd_exe).unwrap();
            assert!(
                actual_sha.eq_ignore_ascii_case(EXPECTED_WATCHDOG_SHA256),
                "watchdog SHA-256 mismatch"
            );

            // 2. Simulate dual-process crash (worker witness persisted, exited, but NO build_watchdog_quiescence row).
            let (_build_state, studio, _dir, proj_id, _proj_dir) =
                isolated_build_test(&res, "r5dual").await;
            let future = SystemTime::now() + Duration::from_secs(600);
            let grant_id = studio
                .store
                .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::BuildWorkspace, future)
                .await
                .unwrap();

            let bid = format!("r5_dual_{}", now_ms());
            let cid = format!("bcons_{bid}");
            let now = now_ms();
            sqlx::query(
                "INSERT INTO build_consents(consent_id, actor, workspace_id, project_id, grant_id, assembly_name, target_framework, source_revision, csproj_sha256, dotnet_sha256, issued_at, expires_at, consumed_at, consumed_build_id)
                 VALUES (?, ?, ?, ?, ?, 'DualApp', 'net10.0', 'rev_1', 'h1', 'h2', ?, ?, ?, ?)",
            )
            .bind(&cid)
            .bind(BROKER_ACTOR)
            .bind(WORKSPACE)
            .bind(&proj_id)
            .bind(grant_id)
            .bind(now)
            .bind(now + 60_000)
            .bind(now)
            .bind(&bid)
            .execute(studio.store.pool_handle())
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO build_runs(build_id, actor, workspace_id, project_id, grant_id, consent_id, assembly_name, target_framework, source_revision, csproj_sha256, staging_dir_name, lifecycle, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, 'DualApp', 'net10.0', 'rev_1', 'h1', 'csb_stg_r5_dual', 'running', ?, ?)",
            )
            .bind(&bid)
            .bind(BROKER_ACTOR)
            .bind(WORKSPACE)
            .bind(&proj_id)
            .bind(grant_id)
            .bind(&cid)
            .bind(now)
            .bind(now)
            .execute(studio.store.pool_handle())
            .await
            .unwrap();
            studio
                .store
                .record_build_process_witness_with_containment(
                    &bid,
                    "compile",
                    999_991,
                    123_456_789,
                    Some("cnt_r5_dual_compile_1"),
                    Some(999_992),
                    Some(123_456_790),
                    now,
                )
                .await
                .unwrap();
            studio
                .store
                .reconcile_interrupted_runs_on_startup(now + 1)
                .await
                .unwrap();

            // Status must report insufficient_evidence (fail-closed)
            let st = build_workspace_status_inner(
                &studio,
                BuildWorkspaceStatusInput {
                    project_id: proj_id.clone(),
                },
            )
            .await
            .unwrap();
            assert!(st.recovery_blocked);
            assert_eq!(
                st.unresolved_recovery.unwrap().verification_status,
                "insufficient_evidence"
            );

            // Resolution must fail closed because build_watchdog_quiescence is missing
            let err = build_workspace_resolve_recovery_inner(
                &studio,
                BuildWorkspaceResolveRecoveryInput {
                    project_id: proj_id.clone(),
                    build_id: bid.clone(),
                    operator_confirmed: true,
                },
            )
            .await
            .expect_err("dual-process crash without quiescence row must fail closed");
            assert!(err.contains("watchdog quiescence is missing"));
        });
    }

    #[test]
    fn build_state_recovery_invalidates_previews_and_previews_stay_single_use() {
        run_disposable_test(|res| async move {
            let (_build_state, studio, _dir, proj_id, proj_dir) =
                isolated_build_test(&res, "iso").await;
            let grant_id = studio
                .store
                .issue_grant(
                    BROKER_ACTOR,
                    WORKSPACE,
                    Scope::BuildWorkspace,
                    SystemTime::now() + Duration::from_secs(600),
                )
                .await
                .unwrap();
            std::fs::create_dir_all(proj_dir.join("src")).unwrap();
            std::fs::write(
                proj_dir.join("src/Program.cs"),
                b"using System;\nConsole.WriteLine(\"ISO_OK\");\n",
            )
            .unwrap();

            // A consumed preview cannot be replayed.
            let bid_ok = format!("iso_ok_{}", now_ms());
            let prev_ok =
                build_workspace_preview_inner(&studio, preview_request(&proj_id, &bid_ok))
                    .await
                    .unwrap();
            let run_ok = build_workspace_run_inner(
                &studio,
                run_request(&proj_id, &bid_ok, &prev_ok.preview_id),
            )
            .await
            .expect("authorized build succeeds");
            assert_eq!(run_ok.lifecycle, "completed");
            assert_eq!(
                build_workspace_run_inner(
                    &studio,
                    run_request(&proj_id, &bid_ok, &prev_ok.preview_id)
                )
                .await
                .err(),
                Some("Build preview missing or already consumed.")
            );

            // An expired preview is refused, stays consumed and never reaches dispatch.
            let bid_exp = format!("iso_exp_{}", now_ms());
            let prev_exp =
                build_workspace_preview_inner(&studio, preview_request(&proj_id, &bid_exp))
                    .await
                    .unwrap();
            BUILD_STATE
                .lock()
                .await
                .previews
                .get_mut(&prev_exp.preview_id)
                .unwrap()
                .expires_at_epoch_ms = now_ms() - 1;
            assert_eq!(
                build_workspace_run_inner(
                    &studio,
                    run_request(&proj_id, &bid_exp, &prev_exp.preview_id)
                )
                .await
                .err(),
                Some("Build authorization/preview has expired.")
            );
            assert_eq!(
                build_workspace_run_inner(
                    &studio,
                    run_request(&proj_id, &bid_exp, &prev_exp.preview_id)
                )
                .await
                .err(),
                Some("Build preview missing or already consumed.")
            );
            assert!(
                studio
                    .store
                    .get_build_run(&bid_exp)
                    .await
                    .unwrap()
                    .is_none(),
                "an expired preview must never be dispatched"
            );

            // An unresolved incident refuses dispatch and drops previews issued before it.
            let bid_old = format!("iso_old_{}", now_ms());
            let prev_old =
                build_workspace_preview_inner(&studio, preview_request(&proj_id, &bid_old))
                    .await
                    .unwrap();
            let bid_crash = format!("iso_crash_{}", now_ms());
            seed_interrupted_build(&studio, &proj_id, grant_id, &bid_crash).await;
            assert_eq!(
                build_workspace_run_inner(
                    &studio,
                    run_request(&proj_id, &bid_old, &prev_old.preview_id)
                )
                .await
                .err(),
                Some("Build blocked until unresolved build recovery is reconciled.")
            );
            assert!(
                studio
                    .store
                    .get_build_run(&bid_old)
                    .await
                    .unwrap()
                    .is_none(),
                "a recovery-blocked build must not be dispatched"
            );
            assert!(BUILD_STATE.lock().await.previews.is_empty());

            // Verified clearance keeps the historical outcome, does not revive the dropped
            // preview and re-enables fresh builds only.
            let rec = build_workspace_resolve_recovery_inner(
                &studio,
                BuildWorkspaceResolveRecoveryInput {
                    project_id: proj_id.clone(),
                    build_id: bid_crash.clone(),
                    operator_confirmed: true,
                },
            )
            .await
            .expect("pre-spawn seeded crash resolves cleanly");
            assert!(rec.resolved);
            assert_eq!(rec.historical_lifecycle, "unknown");
            assert_eq!(rec.evidence_kind, "pre_spawn_no_worker_dispatched");
            let history = studio
                .store
                .get_build_run(&bid_crash)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(history.lifecycle, "unknown");
            assert!(!history.recovery_required);
            assert_eq!(
                build_workspace_run_inner(
                    &studio,
                    run_request(&proj_id, &bid_old, &prev_old.preview_id)
                )
                .await
                .err(),
                Some("Build preview missing or already consumed.")
            );
            let bid_new = format!("iso_new_{}", now_ms());
            let prev_new =
                build_workspace_preview_inner(&studio, preview_request(&proj_id, &bid_new))
                    .await
                    .expect("builds are unblocked after verified clearance");
            let run_new = build_workspace_run_inner(
                &studio,
                run_request(&proj_id, &bid_new, &prev_new.preview_id),
            )
            .await
            .expect("fresh build succeeds after recovery");
            assert_eq!(run_new.lifecycle, "completed");
            assert!(!run_new.recovery_required);
        });
    }

    #[test]
    fn build_state_test_lock_keeps_a_pending_preview_across_another_test_s_incident() {
        run_disposable_test(|res| async move {
            // Two tests, two independent stores, one process-global BUILD_STATE.
            let (studio_a, dir_a, proj_a, proj_dir_a) = disposable_build_studio("locka").await;
            let (studio_b, dir_b, proj_b, _proj_dir_b) = disposable_build_studio("lockb").await;
            for (dir, pool) in [
                (dir_a, studio_a.store.pool_handle()),
                (dir_b, studio_b.store.pool_handle()),
            ] {
                res.own_dir(dir);
                res.own_pool(pool);
            }
            studio_a
                .store
                .issue_grant(
                    BROKER_ACTOR,
                    WORKSPACE,
                    Scope::BuildWorkspace,
                    SystemTime::now() + Duration::from_secs(600),
                )
                .await
                .unwrap();
            let grant_b = studio_b
                .store
                .issue_grant(
                    BROKER_ACTOR,
                    WORKSPACE,
                    Scope::BuildWorkspace,
                    SystemTime::now() + Duration::from_secs(600),
                )
                .await
                .unwrap();
            std::fs::create_dir_all(proj_dir_a.join("src")).unwrap();
            std::fs::write(
                proj_dir_a.join("src/Program.cs"),
                b"using System;\nConsole.WriteLine(\"LOCK_A_OK\");\n",
            )
            .unwrap();

            let studio_a = Arc::new(studio_a);
            let studio_b = Arc::new(studio_b);
            let a_armed = Arc::new(tokio::sync::Notify::new());
            let b_waiting = Arc::new(AtomicBool::new(false));
            let b_done = Arc::new(AtomicBool::new(false));
            let order = Arc::new(std::sync::Mutex::new(Vec::new()));

            // The second test trips a recovery incident in its own store.
            let incident = tokio::spawn({
                let studio_b = Arc::clone(&studio_b);
                let a_armed = Arc::clone(&a_armed);
                let b_waiting = Arc::clone(&b_waiting);
                let b_done = Arc::clone(&b_done);
                let order = Arc::clone(&order);
                async move {
                    a_armed.notified().await;
                    b_waiting.store(true, Ordering::SeqCst);
                    let _build_state = exclusive_build_state().await;
                    order.lock().unwrap().push("b-acquired");
                    seed_interrupted_build(
                        &studio_b,
                        &proj_b,
                        grant_b,
                        &format!("lock_crash_{}", now_ms()),
                    )
                    .await;
                    assert_eq!(
                        build_workspace_preview_inner(
                            &studio_b,
                            preview_request(&proj_b, &format!("lock_blk_{}", now_ms()))
                        )
                        .await
                        .err(),
                        Some("Build blocked until unresolved build recovery is reconciled.")
                    );
                    assert!(BUILD_STATE.lock().await.previews.is_empty());
                    b_done.store(true, Ordering::SeqCst);
                }
            });
            // The first test: its pending preview stays valid until the test itself consumes it.
            let holder = tokio::spawn({
                let studio_a = Arc::clone(&studio_a);
                let a_armed = Arc::clone(&a_armed);
                let b_waiting = Arc::clone(&b_waiting);
                let b_done = Arc::clone(&b_done);
                let order = Arc::clone(&order);
                async move {
                    let _build_state = exclusive_build_state().await;
                    order.lock().unwrap().push("a-acquired");
                    let bid = format!("lock_ok_{}", now_ms());
                    let prev =
                        build_workspace_preview_inner(&studio_a, preview_request(&proj_a, &bid))
                            .await
                            .unwrap();
                    a_armed.notify_one();
                    while !b_waiting.load(Ordering::SeqCst) {
                        tokio::task::yield_now().await;
                    }
                    // The second test is runnable from here on: without exclusion it would
                    // clear this preview immediately.
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    assert!(
                        !b_done.load(Ordering::SeqCst),
                        "another test's recovery incident ran while this test holds BUILD_STATE"
                    );
                    let run = build_workspace_run_inner(
                        &studio_a,
                        run_request(&proj_a, &bid, &prev.preview_id),
                    )
                    .await
                    .expect("pending preview must survive another test's incident");
                    assert_eq!(run.lifecycle, "completed");
                    order.lock().unwrap().push("a-done");
                }
            });
            holder.await.unwrap();
            incident.await.unwrap();
            assert_eq!(
                *order.lock().unwrap(),
                vec!["a-acquired", "a-done", "b-acquired"]
            );

            // The next test starts from pristine state.
            let _build_state = exclusive_build_state().await;
            let st = BUILD_STATE.lock().await;
            assert!(
                st.previews.is_empty()
                    && st.preview_order.is_empty()
                    && st.cancel_tokens.is_empty()
            );
        });
    }

    #[test]
    fn build_state_test_lock_is_released_and_state_restored_after_a_panicking_test() {
        run_disposable_test(|res| async move {
            let (studio, dir, proj_id, proj_dir) = disposable_build_studio("lockpanic").await;
            res.own_dir(dir);
            res.own_pool(studio.store.pool_handle());
            studio
                .store
                .issue_grant(
                    BROKER_ACTOR,
                    WORKSPACE,
                    Scope::BuildWorkspace,
                    SystemTime::now() + Duration::from_secs(600),
                )
                .await
                .unwrap();
            std::fs::create_dir_all(proj_dir.join("src")).unwrap();
            std::fs::write(
                proj_dir.join("src/Program.cs"),
                b"using System;\nConsole.WriteLine(\"PANIC_OK\");\n",
            )
            .unwrap();
            let studio = Arc::new(studio);

            // A failing test must not take the others down with it.
            let failed = tokio::spawn({
                let studio = Arc::clone(&studio);
                let proj_id = proj_id.clone();
                async move {
                    let _build_state = exclusive_build_state().await;
                    let prev = build_workspace_preview_inner(
                        &studio,
                        preview_request(&proj_id, &format!("panic_prev_{}", now_ms())),
                    )
                    .await
                    .unwrap();
                    assert!(
                        BUILD_STATE
                            .lock()
                            .await
                            .previews
                            .contains_key(&prev.preview_id)
                    );
                    BUILD_STATE
                        .lock()
                        .await
                        .cancel_tokens
                        .insert("panic_token".into(), Arc::new(AtomicBool::new(false)));
                    panic!("simulated failing test that holds BUILD_STATE");
                }
            })
            .await;
            assert!(failed.unwrap_err().is_panic());

            // The lock is free again and the failed test left nothing behind.
            let _build_state = exclusive_build_state().await;
            {
                let st = BUILD_STATE.lock().await;
                assert!(
                    st.previews.is_empty()
                        && st.preview_order.is_empty()
                        && st.cancel_tokens.is_empty()
                );
            }
            let bid = format!("panic_after_{}", now_ms());
            let prev = build_workspace_preview_inner(&studio, preview_request(&proj_id, &bid))
                .await
                .expect("production path works for the next test");
            let run =
                build_workspace_run_inner(&studio, run_request(&proj_id, &bid, &prev.preview_id))
                    .await
                    .expect("build after the failed test succeeds");
            assert_eq!(run.lifecycle, "completed");
        });
    }
}
