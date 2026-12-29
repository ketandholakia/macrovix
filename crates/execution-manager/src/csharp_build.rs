//! Controlled C# workspace build service (gated behind `CSHARP_WORKSPACE_BUILD_ENABLED`).
//!
//! Uses backend-generated minimal SDK `.csproj`/`.vbproj` files, backend-generated unpredictable
//! staging directory names, immutable staged source snapshots with Windows handle locks,
//! controlled offline asset preparation (`--configfile` with cleared `<packageSources>`),
//! pinned `dotnet.exe` (`EXPECTED_DOTNET_SHA256`), Job Object containment, bounded diagnostics,
//! and verified output artifact manifests without executing the compiled assembly.

use crate::external_worker::{
    ContainedWorker, EXPECTED_DOTNET_EXE, EXPECTED_DOTNET_SHA256, WatchdogBinding, WatchdogConfig,
    WorkerTerminationWitness, sha256_hex_bytes, sha256_hex_file,
};
use crate::runtime_consent::{
    BuildLanguage, CSHARP_WORKSPACE_BUILD_ENABLED, generate_restricted_sdk_project,
    generate_unpredictable_token, lock_ancestor_directories, open_directory_no_delete_lock,
    open_share_read_lock, read_verified_regular_file, reject_hard_links, reject_reparse_ancestors,
    validate_restricted_sdk_csproj_text,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub const MAX_BUILD_DIAGNOSTICS: usize = 200;
const BUILD_OWNER_FILE: &str = ".macrovix-build-owner";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSharpBuildPreviewRequest {
    pub actor: String,
    pub workspace_id: String,
    pub project_id: String,
    pub build_id: String,
    pub assembly_name: String,
    pub target_framework: String,
    pub source_rel_paths: Vec<String>,
    pub timeout_ms: u32,
    pub now_epoch_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSharpBuildPreview {
    pub preview_id: String,
    pub staging_dir_name: String,
    pub actor: String,
    pub workspace_id: String,
    pub project_id: String,
    pub build_id: String,
    pub assembly_name: String,
    pub target_framework: String,
    pub language: BuildLanguage,
    pub source_hashes: BTreeMap<String, String>,
    pub source_revision: String,
    pub generated_csproj: String,
    pub csproj_sha256: String,
    pub dotnet_exe: String,
    pub dotnet_sha256: String,
    pub timeout_ms: u32,
    pub expires_at_epoch_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSharpBuildDiagnostic {
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub severity: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSharpBuildOutputManifest {
    pub dll_path: PathBuf,
    pub dll_sha256: String,
    pub runtimeconfig_path: PathBuf,
    pub runtimeconfig_sha256: String,
    pub deps_path: PathBuf,
    pub deps_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSharpBuildResult {
    pub build_id: String,
    pub lifecycle: String,
    pub diagnostics: Vec<CSharpBuildDiagnostic>,
    pub output_manifest: Option<CSharpBuildOutputManifest>,
    pub cancelled: bool,
    pub timed_out: bool,
    pub quiescence_proven: bool,
    pub error_message: String,
}

/// Validate a build or staging identifier (ASCII alphanumeric, `-`, `_`, max 64 chars).
/// Rejects path separators, traversal, colons, drive prefixes, and NUL bytes.
pub fn validate_build_identifier(id: &str) -> Result<(), &'static str> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("Invalid build identifier.");
    }
    Ok(())
}

fn validate_project_identifier(id: &str) -> Result<(), &'static str> {
    if id.trim().is_empty()
        || id.len() > 128
        || id.contains('/')
        || id.contains('\\')
        || id.contains("..")
        || id.contains(':')
        || id.contains('\0')
    {
        return Err("Invalid project identifier.");
    }
    Ok(())
}

fn strip_verbatim_prefix(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        p.to_path_buf()
    }
}

fn validate_staging_base(staging_base: &Path) -> Result<PathBuf, &'static str> {
    if !staging_base.is_absolute() {
        return Err("Build staging base must be an absolute path.");
    }
    reject_reparse_ancestors(staging_base)
        .map_err(|_| "Unsafe reparse point in build staging base.")?;
    std::fs::create_dir_all(staging_base).map_err(|_| "Failed to create build staging base.")?;
    reject_reparse_ancestors(staging_base)
        .map_err(|_| "Unsafe reparse point in build staging base.")?;
    std::fs::canonicalize(staging_base).map_err(|_| "Failed to resolve build staging base.")
}

fn clear_readonly_contained(dir: &Path) -> Result<(), &'static str> {
    reject_reparse_ancestors(dir).map_err(|_| "Unsafe reparse point during staging cleanup.")?;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let meta = std::fs::symlink_metadata(&p)
                .map_err(|_| "Failed to inspect staged file during cleanup.")?;
            if meta.file_type().is_symlink() {
                return Err("Refusing to traverse symlink during staging cleanup.");
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
                if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                    return Err("Refusing to traverse reparse point during staging cleanup.");
                }
            }
            if meta.is_dir() {
                clear_readonly_contained(&p)?;
            } else {
                #[allow(clippy::permissions_set_readonly_false)]
                {
                    let mut perms = meta.permissions();
                    perms.set_readonly(false);
                    let _ = std::fs::set_permissions(&p, perms);
                }
            }
        }
    }
    Ok(())
}

/// Safely clean up a backend-owned build staging directory after verifying strict containment
/// inside `staging_base`, absence of reparse points, and optional owner token match.
pub fn safe_cleanup_build_staging(
    staging_base: &Path,
    staging_root: &Path,
    expected_owner_token: Option<&str>,
) -> Result<(), &'static str> {
    if !staging_base.is_absolute() || !staging_root.is_absolute() {
        return Err("Staging cleanup requires absolute paths.");
    }
    reject_reparse_ancestors(staging_base).map_err(|_| "Unsafe reparse point in staging base.")?;
    let canonical_base =
        std::fs::canonicalize(staging_base).map_err(|_| "Staging base does not exist.")?;
    if !staging_root.exists() {
        return Ok(());
    }
    reject_reparse_ancestors(staging_root).map_err(|_| "Unsafe reparse point in staging root.")?;
    let canonical_staging =
        std::fs::canonicalize(staging_root).map_err(|_| "Staging root cannot be resolved.")?;
    if canonical_staging == canonical_base
        || canonical_staging.parent() != Some(canonical_base.as_path())
        || !canonical_staging.starts_with(&canonical_base)
    {
        return Err("Refusing to delete staging directory outside staging base containment.");
    }
    if let Some(expected_owner) = expected_owner_token {
        let owner_path = canonical_staging.join(BUILD_OWNER_FILE);
        let actual_owner = std::fs::read_to_string(&owner_path)
            .map_err(|_| "Refusing to delete staging directory without matching owner marker.")?;
        if actual_owner.trim() != expected_owner {
            return Err("Refusing to delete staging directory owned by another build.");
        }
    }
    clear_readonly_contained(&canonical_staging)?;
    std::fs::remove_dir_all(&canonical_staging)
        .map_err(|_| "Failed to remove contained build staging directory.")
}

fn write_readonly_locked_file(path: &Path, bytes: &[u8]) -> Result<File, &'static str> {
    {
        let mut f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)
            .map_err(|_| "Failed to create staged build file.")?;
        f.write_all(bytes)
            .map_err(|_| "Failed to write staged build file.")?;
        f.sync_all()
            .map_err(|_| "Failed to flush staged build file.")?;
    }
    let mut perms = std::fs::metadata(path)
        .map_err(|_| "Failed to stat staged build file.")?
        .permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(path, perms)
        .map_err(|_| "Failed to lock staged build file permissions.")?;
    reject_reparse_ancestors(path).map_err(|_| "Unsafe reparse point in staged build file.")?;
    reject_hard_links(path).map_err(|_| "Hard-linked staged build file is not permitted.")?;
    open_share_read_lock(path).map_err(|_| "Failed to acquire read lock on staged build file.")
}

pub trait BuildProcessObserver {
    fn watchdog_config_for_step(&self, _step: &str) -> Result<Option<WatchdogConfig>, String> {
        Ok(None)
    }
    fn on_worker_spawned(
        &mut self,
        step: &str,
        root_pid: u32,
        creation_time_100ns: u64,
    ) -> Result<(), String>;
    fn on_worker_spawned_with_watchdog(
        &mut self,
        step: &str,
        root_pid: u32,
        creation_time_100ns: u64,
        _watchdog: Option<&WatchdogBinding>,
    ) -> Result<(), String> {
        self.on_worker_spawned(step, root_pid, creation_time_100ns)
    }
    fn on_worker_exited(&mut self, step: &str, witness: &WorkerTerminationWitness);
}

struct NoopBuildObserver;
impl BuildProcessObserver for NoopBuildObserver {
    fn on_worker_spawned(&mut self, _: &str, _: u32, _: u64) -> Result<(), String> {
        Ok(())
    }
    fn on_worker_exited(&mut self, _: &str, _: &WorkerTerminationWitness) {}
}

pub struct CSharpBuildService {
    pub spawn_attempts: Arc<AtomicUsize>,
}

impl Default for CSharpBuildService {
    fn default() -> Self {
        Self {
            spawn_attempts: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl CSharpBuildService {
    pub fn is_production_enabled() -> bool {
        CSHARP_WORKSPACE_BUILD_ENABLED
    }

    pub fn prepare_preview(
        &self,
        project_root: &Path,
        req: &CSharpBuildPreviewRequest,
    ) -> Result<CSharpBuildPreview, &'static str> {
        validate_build_identifier(&req.build_id)?;
        validate_project_identifier(&req.project_id)?;
        if req.target_framework != "net10.0" {
            return Err("Only net10.0 target framework is qualified.");
        }
        if !project_root.is_absolute() {
            return Err("Project root must be an absolute path.");
        }
        reject_reparse_ancestors(project_root)
            .map_err(|_| "Unsafe reparse point in project root.")?;
        let canonical_project_root =
            std::fs::canonicalize(project_root).map_err(|_| "Project root does not exist.")?;

        let language = BuildLanguage::from_source_rel_paths(&req.source_rel_paths)?;
        let norm_paths: Vec<String> = req
            .source_rel_paths
            .iter()
            .map(|s| language.normalize_rel(s))
            .collect::<Result<Vec<_>, _>>()?;
        let rel_refs: Vec<&str> = norm_paths.iter().map(|s| s.as_str()).collect();
        let generated_csproj =
            generate_restricted_sdk_project(&req.assembly_name, &rel_refs, language)?;
        validate_restricted_sdk_csproj_text(&canonical_project_root, &generated_csproj)?;

        let mut source_hashes = BTreeMap::new();
        let mut rev_buf = String::new();
        let mut total_bytes: usize = 0;
        for norm in &norm_paths {
            let full = canonical_project_root.join(norm.replace('/', "\\"));
            let (_abs, _bytes, sha) =
                read_verified_regular_file(&canonical_project_root, &full, &mut total_bytes)?;
            rev_buf.push_str(norm);
            rev_buf.push(':');
            rev_buf.push_str(&sha);
            rev_buf.push('\n');
            source_hashes.insert(norm.clone(), sha);
        }
        let source_revision = sha256_hex_bytes(rev_buf.as_bytes());
        let csproj_sha256 = sha256_hex_bytes(generated_csproj.as_bytes());

        let dotnet_exe = PathBuf::from(EXPECTED_DOTNET_EXE);
        reject_reparse_ancestors(&dotnet_exe)
            .map_err(|_| "Unsafe reparse point in dotnet.exe path.")?;
        reject_hard_links(&dotnet_exe).map_err(|_| "Hard-linked dotnet.exe is not permitted.")?;
        let actual_dotnet_sha =
            sha256_hex_file(&dotnet_exe).map_err(|_| "Pinned dotnet.exe unavailable.")?;
        if !actual_dotnet_sha.eq_ignore_ascii_case(EXPECTED_DOTNET_SHA256) {
            return Err("dotnet.exe SHA-256 mismatch.");
        }

        let preview_id = generate_unpredictable_token("csb_prev_", 32)?;
        let staging_dir_name = generate_unpredictable_token("csb_stg_", 16)?;

        Ok(CSharpBuildPreview {
            preview_id,
            staging_dir_name,
            actor: req.actor.clone(),
            workspace_id: req.workspace_id.clone(),
            project_id: req.project_id.clone(),
            build_id: req.build_id.clone(),
            assembly_name: req.assembly_name.clone(),
            target_framework: req.target_framework.clone(),
            language,
            source_hashes,
            source_revision,
            generated_csproj,
            csproj_sha256,
            dotnet_exe: EXPECTED_DOTNET_EXE.to_string(),
            dotnet_sha256: actual_dotnet_sha,
            timeout_ms: req.timeout_ms.clamp(1_000, 60_000),
            expires_at_epoch_ms: req.now_epoch_ms.saturating_add(120_000),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_build(
        &self,
        project_root: &Path,
        staging_base: &Path,
        preview: &CSharpBuildPreview,
        actor: &str,
        workspace_id: &str,
        operator_confirmed: bool,
        now_epoch_ms: i64,
        cancel: &AtomicBool,
    ) -> Result<CSharpBuildResult, &'static str> {
        let mut noop = NoopBuildObserver;
        self.execute_build_with_observer(
            project_root,
            staging_base,
            preview,
            actor,
            workspace_id,
            operator_confirmed,
            now_epoch_ms,
            cancel,
            &mut noop,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_build_with_observer(
        &self,
        project_root: &Path,
        staging_base: &Path,
        preview: &CSharpBuildPreview,
        actor: &str,
        workspace_id: &str,
        operator_confirmed: bool,
        now_epoch_ms: i64,
        cancel: &AtomicBool,
        observer: &mut dyn BuildProcessObserver,
    ) -> Result<CSharpBuildResult, &'static str> {
        if !operator_confirmed {
            return Err("Explicit build confirmation is required.");
        }
        if preview.actor != actor || preview.workspace_id != workspace_id {
            return Err("Build preview actor/workspace mismatch.");
        }
        if now_epoch_ms > preview.expires_at_epoch_ms {
            return Err("Build authorization/preview has expired.");
        }
        validate_build_identifier(&preview.build_id)?;
        validate_build_identifier(&preview.staging_dir_name)?;
        if !preview.staging_dir_name.starts_with("csb_stg_") {
            return Err("Invalid backend staging directory token.");
        }
        if cancel.load(Ordering::Acquire) {
            return Ok(CSharpBuildResult {
                build_id: preview.build_id.clone(),
                lifecycle: "cancelled".to_string(),
                diagnostics: Vec::new(),
                output_manifest: None,
                cancelled: true,
                timed_out: false,
                quiescence_proven: true,
                error_message: "C# build cancelled before spawn.".to_string(),
            });
        }

        reject_reparse_ancestors(project_root)
            .map_err(|_| "Unsafe reparse point in project root.")?;
        let canonical_project_root =
            std::fs::canonicalize(project_root).map_err(|_| "Project root does not exist.")?;
        validate_restricted_sdk_csproj_text(&canonical_project_root, &preview.generated_csproj)?;

        let canonical_base = validate_staging_base(staging_base)?;
        let staging_root = canonical_base.join(&preview.staging_dir_name);
        if staging_root.exists() {
            return Err("Build staging directory already exists.");
        }
        std::fs::create_dir(&staging_root)
            .map_err(|_| "Failed to create build staging directory.")?;
        reject_reparse_ancestors(&staging_root)
            .map_err(|_| "Unsafe reparse point in created staging directory.")?;
        let canonical_staging = std::fs::canonicalize(&staging_root)
            .map_err(|_| "Failed to resolve build staging directory.")?;
        if canonical_staging.parent() != Some(canonical_base.as_path())
            || !canonical_staging.starts_with(&canonical_base)
        {
            return Err("Created build staging directory escaped staging base.");
        }

        let res = self.execute_build_in_contained_staging(
            &canonical_project_root,
            &canonical_staging,
            preview,
            cancel,
            observer,
        );

        let should_cleanup = match &res {
            Ok(r) => r.lifecycle != "completed",
            Err(_) => true,
        };
        if should_cleanup {
            let _ = safe_cleanup_build_staging(
                &canonical_base,
                &canonical_staging,
                Some(&preview.preview_id),
            );
        }
        res
    }

    fn execute_build_in_contained_staging(
        &self,
        canonical_project_root: &Path,
        canonical_staging: &Path,
        preview: &CSharpBuildPreview,
        cancel: &AtomicBool,
        observer: &mut dyn BuildProcessObserver,
    ) -> Result<CSharpBuildResult, &'static str> {
        let mut file_locks: Vec<File> = Vec::new();
        let mut dir_set: BTreeSet<PathBuf> = BTreeSet::new();
        dir_set.insert(canonical_staging.to_path_buf());

        let owner_lock = write_readonly_locked_file(
            &canonical_staging.join(BUILD_OWNER_FILE),
            preview.preview_id.as_bytes(),
        )?;
        file_locks.push(owner_lock);

        let mut total_bytes: usize = 0;
        for (rel, expected_sha) in &preview.source_hashes {
            let norm = preview.language.normalize_rel(rel)?;
            let src = canonical_project_root.join(norm.replace('/', "\\"));
            let (_abs, bytes, actual_sha) =
                read_verified_regular_file(canonical_project_root, &src, &mut total_bytes)?;
            if !actual_sha.eq_ignore_ascii_case(expected_sha) {
                return Err("C# source file modified after build preview.");
            }
            let dst = canonical_staging.join(norm.replace('/', "\\"));
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent).map_err(|_| "Failed to create staging subdir.")?;
                reject_reparse_ancestors(parent)
                    .map_err(|_| "Unsafe reparse point in staging subdir.")?;
                dir_set.insert(parent.to_path_buf());
            }
            let lock = write_readonly_locked_file(&dst, &bytes)?;
            let staged_sha =
                sha256_hex_file(&dst).map_err(|_| "Failed to hash staged C# source.")?;
            if !staged_sha.eq_ignore_ascii_case(expected_sha) {
                return Err("Staged C# source hash mismatch.");
            }
            file_locks.push(lock);
        }

        let csproj_path = canonical_staging.join(format!(
            "{}.{}",
            preview.assembly_name,
            preview.language.project_file_ext()
        ));
        let csproj_lock =
            write_readonly_locked_file(&csproj_path, preview.generated_csproj.as_bytes())?;
        let staged_csproj_sha =
            sha256_hex_file(&csproj_path).map_err(|_| "Failed to hash staged project file.")?;
        if !staged_csproj_sha.eq_ignore_ascii_case(&preview.csproj_sha256) {
            return Err("Staged project file hash mismatch.");
        }
        file_locks.push(csproj_lock);

        // SDK selection must not inherit a global.json from a staging ancestor.
        let sdk_lock = write_readonly_locked_file(
            &canonical_staging.join("global.json"),
            br#"{"sdk":{"version":"10.0.404","rollForward":"disable","allowPrerelease":false}}"#,
        )?;
        file_locks.push(sdk_lock);

        let dotnet_home = canonical_staging.join(".dotnet-home");
        let nuget_empty = canonical_staging.join(".nuget-empty");
        std::fs::create_dir_all(&dotnet_home).map_err(|_| "Failed to create .dotnet-home.")?;
        std::fs::create_dir_all(&nuget_empty).map_err(|_| "Failed to create .nuget-empty.")?;
        dir_set.insert(dotnet_home.clone());
        dir_set.insert(nuget_empty.clone());

        let nuget_config = dotnet_home.join("NuGet.Config");
        let nuget_config_xml = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<configuration>\n  <packageSources>\n    <clear />\n  </packageSources>\n</configuration>\n";
        let nuget_lock = write_readonly_locked_file(&nuget_config, nuget_config_xml.as_bytes())?;
        file_locks.push(nuget_lock);

        let mut dir_locks: Vec<File> = Vec::new();
        for d in dir_set {
            dir_locks.push(
                open_directory_no_delete_lock(&d)
                    .map_err(|_| "Failed to lock build staging directory.")?,
            );
        }
        dir_locks.extend(lock_ancestor_directories(canonical_staging));

        let dotnet_exe = PathBuf::from(&preview.dotnet_exe);
        reject_reparse_ancestors(&dotnet_exe)
            .map_err(|_| "Unsafe reparse point in dotnet.exe path.")?;
        reject_hard_links(&dotnet_exe).map_err(|_| "Hard-linked dotnet.exe is not permitted.")?;
        let dotnet_lock =
            open_share_read_lock(&dotnet_exe).map_err(|_| "Failed to lock pinned dotnet.exe.")?;
        file_locks.push(dotnet_lock);

        let msbuild_staging = strip_verbatim_prefix(canonical_staging);
        let msbuild_csproj = msbuild_staging.join(format!(
            "{}.{}",
            preview.assembly_name,
            preview.language.project_file_ext()
        ));
        let msbuild_nuget_config = msbuild_staging.join(".dotnet-home").join("NuGet.Config");
        let msbuild_dotnet_home = msbuild_staging.join(".dotnet-home");
        let msbuild_nuget_empty = msbuild_staging.join(".nuget-empty");

        let mut build_env = vec![
            "DOTNET_SKIP_FIRST_TIME_EXPERIENCE=1".to_string(),
            "DOTNET_CLI_TELEMETRY_OPTOUT=1".to_string(),
            "DOTNET_MULTILEVEL_LOOKUP=0".to_string(),
            format!("DOTNET_CLI_HOME={}", msbuild_dotnet_home.display()),
            format!("TEMP={}", msbuild_dotnet_home.display()),
            format!("TMP={}", msbuild_dotnet_home.display()),
            format!("USERPROFILE={}", msbuild_dotnet_home.display()),
            format!("LOCALAPPDATA={}", msbuild_dotnet_home.display()),
            format!("APPDATA={}", msbuild_dotnet_home.display()),
            format!("NUGET_PACKAGES={}", msbuild_nuget_empty.display()),
        ];
        for key in ["ProgramFiles", "ProgramFiles(x86)", "ProgramData"] {
            if let Ok(val) = std::env::var(key) {
                build_env.push(format!("{key}={val}"));
            }
        }

        let total_budget = Duration::from_millis(u64::from(preview.timeout_ms));
        let started_at = Instant::now();
        let mut diagnostics = Vec::new();

        // Step 1: Controlled offline asset preparation (cleared packageSources, zero NuGet downloads)
        let restore_cmd = format!(
            "\"{}\" restore \"{}\" --configfile \"{}\" --ignore-failed-sources -p:NuGetAudit=false -p:RestorePackagesWithLockFile=false -p:ImportDirectoryBuildProps=false -p:ImportDirectoryBuildTargets=false -p:ImportDirectoryPackagesProps=false -m:1 --disable-build-servers -v:minimal",
            dotnet_exe.display(),
            msbuild_csproj.display(),
            msbuild_nuget_config.display()
        );
        let restore_wd = observer
            .watchdog_config_for_step("restore")
            .map_err(|_| "Failed to configure Job Object watchdog for asset preparation.")?;
        self.spawn_attempts.fetch_add(1, Ordering::AcqRel);
        let restore_worker = ContainedWorker::spawn_verified_with_watchdog(
            &dotnet_exe,
            EXPECTED_DOTNET_SHA256,
            &csproj_path,
            None,
            &restore_cmd,
            &msbuild_staging,
            16,
            1024 * 1024 * 1024,
            &build_env,
            restore_wd.as_ref(),
            |pid, ctime, wd| observer.on_worker_spawned_with_watchdog("restore", pid, ctime, wd),
        )
        .map_err(|_| "Failed to spawn contained dotnet restore worker.")?;

        let mut restore_outcome = restore_worker.wait_and_collect_output(total_budget, cancel);
        observer.on_worker_exited("restore", &restore_outcome.witness);
        if let Some(wd) = restore_outcome.watchdog_shutdown.take() {
            wd.shutdown_gracefully();
        }
        collect_diagnostics(&restore_outcome, &mut diagnostics);

        if restore_outcome.watchdog_failed {
            return Ok(CSharpBuildResult {
                build_id: preview.build_id.clone(),
                lifecycle: if restore_outcome.witness.quiescence_proven {
                    "failed"
                } else {
                    "unknown"
                }
                .to_string(),
                diagnostics,
                output_manifest: None,
                cancelled: false,
                timed_out: false,
                quiescence_proven: restore_outcome.witness.quiescence_proven,
                error_message:
                    "Job watchdog terminated unexpectedly during asset preparation; containment aborted."
                        .to_string(),
            });
        }

        if restore_outcome.cancelled {
            return Ok(CSharpBuildResult {
                build_id: preview.build_id.clone(),
                lifecycle: if restore_outcome.witness.quiescence_proven {
                    "cancelled"
                } else {
                    "unknown"
                }.to_string(),
                diagnostics,
                output_manifest: None,
                cancelled: true,
                timed_out: false,
                quiescence_proven: restore_outcome.witness.quiescence_proven,
                error_message:
                    "Cancellation requested during asset preparation; consult recovery state for confirmed termination."
                        .to_string(),
            });
        }
        if restore_outcome.timed_out || !restore_outcome.witness.quiescence_proven {
            return Ok(CSharpBuildResult {
                build_id: preview.build_id.clone(),
                lifecycle: "unknown".to_string(),
                diagnostics,
                output_manifest: None,
                cancelled: false,
                timed_out: true,
                quiescence_proven: restore_outcome.witness.quiescence_proven,
                error_message:
                    "C# build timed out during asset preparation; Job Object terminated."
                        .to_string(),
            });
        }
        if restore_outcome.exit_code != Some(0) {
            return Ok(CSharpBuildResult {
                build_id: preview.build_id.clone(),
                lifecycle: "failed".to_string(),
                diagnostics,
                output_manifest: None,
                cancelled: false,
                timed_out: false,
                quiescence_proven: restore_outcome.witness.quiescence_proven,
                error_message: format!(
                    "Offline dotnet asset preparation exited with code {}.",
                    restore_outcome.exit_code.unwrap_or(1)
                ),
            });
        }
        let assets_path = canonical_staging.join("obj").join("project.assets.json");
        if !assets_path.is_file() {
            return Err("Offline asset preparation did not produce obj/project.assets.json.");
        }

        // Step 2: Controlled offline `--no-restore` build inside Job Object containment
        let elapsed = started_at.elapsed();
        let remaining_budget = total_budget
            .checked_sub(elapsed)
            .filter(|d| !d.is_zero())
            .unwrap_or(Duration::from_millis(1));
        if elapsed >= total_budget {
            return Ok(CSharpBuildResult {
                build_id: preview.build_id.clone(),
                lifecycle: "unknown".to_string(),
                diagnostics,
                output_manifest: None,
                cancelled: false,
                timed_out: true,
                quiescence_proven: true,
                error_message: "C# build exceeded timeout budget before compile step.".to_string(),
            });
        }

        let build_cmd = format!(
            "\"{}\" build \"{}\" --no-restore --nologo --disable-build-servers -c Debug -m:1 -p:UseSharedCompilation=false -p:RestorePackagesConfig=false -p:ImportDirectoryBuildProps=false -p:ImportDirectoryBuildTargets=false -p:ImportDirectoryPackagesProps=false -v:minimal",
            dotnet_exe.display(),
            msbuild_csproj.display()
        );
        let compile_wd = observer
            .watchdog_config_for_step("compile")
            .map_err(|_| "Failed to configure Job Object watchdog for compilation.")?;
        self.spawn_attempts.fetch_add(1, Ordering::AcqRel);
        let worker = ContainedWorker::spawn_verified_with_watchdog(
            &dotnet_exe,
            EXPECTED_DOTNET_SHA256,
            &csproj_path,
            None,
            &build_cmd,
            &msbuild_staging,
            16,
            1024 * 1024 * 1024,
            &build_env,
            compile_wd.as_ref(),
            |pid, ctime, wd| observer.on_worker_spawned_with_watchdog("compile", pid, ctime, wd),
        )
        .map_err(|_| "Failed to spawn contained dotnet build worker.")?;

        let mut outcome = worker.wait_and_collect_output(remaining_budget, cancel);
        observer.on_worker_exited("compile", &outcome.witness);
        if let Some(wd) = outcome.watchdog_shutdown.take() {
            wd.shutdown_gracefully();
        }
        collect_diagnostics(&outcome, &mut diagnostics);

        if outcome.watchdog_failed {
            return Ok(CSharpBuildResult {
                build_id: preview.build_id.clone(),
                lifecycle: if outcome.witness.quiescence_proven {
                    "failed"
                } else {
                    "unknown"
                }
                .to_string(),
                diagnostics,
                output_manifest: None,
                cancelled: false,
                timed_out: false,
                quiescence_proven: outcome.witness.quiescence_proven,
                error_message:
                    "Job watchdog terminated unexpectedly during compilation; containment aborted."
                        .to_string(),
            });
        }

        if outcome.cancelled {
            return Ok(CSharpBuildResult {
                build_id: preview.build_id.clone(),
                lifecycle: if outcome.witness.quiescence_proven {
                    "cancelled"
                } else {
                    "unknown"
                }
                .to_string(),
                diagnostics,
                output_manifest: None,
                cancelled: true,
                timed_out: false,
                quiescence_proven: outcome.witness.quiescence_proven,
                error_message:
                    "Cancellation requested; consult recovery state for confirmed termination."
                        .to_string(),
            });
        }
        if outcome.timed_out || !outcome.witness.quiescence_proven {
            return Ok(CSharpBuildResult {
                build_id: preview.build_id.clone(),
                lifecycle: "unknown".to_string(),
                diagnostics,
                output_manifest: None,
                cancelled: false,
                timed_out: true,
                quiescence_proven: outcome.witness.quiescence_proven,
                error_message: "C# build timed out; Job Object terminated.".to_string(),
            });
        }
        if outcome.exit_code != Some(0) {
            return Ok(CSharpBuildResult {
                build_id: preview.build_id.clone(),
                lifecycle: "failed".to_string(),
                diagnostics,
                output_manifest: None,
                cancelled: false,
                timed_out: false,
                quiescence_proven: outcome.witness.quiescence_proven,
                error_message: format!(
                    "dotnet build exited with code {}.",
                    outcome.exit_code.unwrap_or(1)
                ),
            });
        }

        // Verify output artifacts & build manifest (never auto-executes)
        let out_dir = canonical_staging.join("bin").join("Debug").join("net10.0");
        let dll_path = out_dir.join(format!("{}.dll", preview.assembly_name));
        let runtimeconfig_path =
            out_dir.join(format!("{}.runtimeconfig.json", preview.assembly_name));
        let deps_path = out_dir.join(format!("{}.deps.json", preview.assembly_name));

        let mut out_bytes = 0usize;
        let (dll_abs, _, dll_sha256) =
            read_verified_regular_file(canonical_staging, &dll_path, &mut out_bytes)
                .map_err(|_| "Compiled .dll missing or escaped staging.")?;
        let (rc_abs, _, runtimeconfig_sha256) =
            read_verified_regular_file(canonical_staging, &runtimeconfig_path, &mut out_bytes)
                .map_err(|_| "Compiled .runtimeconfig.json missing or escaped staging.")?;
        let (deps_abs, _, deps_sha256) =
            read_verified_regular_file(canonical_staging, &deps_path, &mut out_bytes)
                .map_err(|_| "Compiled .deps.json missing or escaped staging.")?;

        drop(dir_locks);
        drop(file_locks);

        Ok(CSharpBuildResult {
            build_id: preview.build_id.clone(),
            lifecycle: "completed".to_string(),
            diagnostics,
            output_manifest: Some(CSharpBuildOutputManifest {
                dll_path: dll_abs,
                dll_sha256,
                runtimeconfig_path: rc_abs,
                runtimeconfig_sha256,
                deps_path: deps_abs,
                deps_sha256,
            }),
            cancelled: false,
            timed_out: false,
            quiescence_proven: outcome.witness.quiescence_proven,
            error_message: String::new(),
        })
    }
}

fn collect_diagnostics(
    outcome: &crate::external_worker::WorkspaceScriptOutcome,
    diagnostics: &mut Vec<CSharpBuildDiagnostic>,
) {
    for line in outcome
        .stdout_lines
        .iter()
        .chain(outcome.stderr_lines.iter())
    {
        if diagnostics.len() >= MAX_BUILD_DIAGNOSTICS {
            break;
        }
        if let Some(diag) = parse_msbuild_diagnostic(line) {
            diagnostics.push(diag);
        }
    }
}

fn parse_msbuild_diagnostic(line: &str) -> Option<CSharpBuildDiagnostic> {
    // Example: Program.cs(3,10): error CS1002: ; expected [C:\...\SafeApp.csproj]
    let paren_open = line.find('(')?;
    let paren_close = line[paren_open..].find("): ")? + paren_open;
    let file = line[..paren_open].trim().to_string();
    let coords: Vec<&str> = line[paren_open + 1..paren_close].split(',').collect();
    let line_num = coords
        .first()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let col_num = coords
        .get(1)
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let rest = &line[paren_close + 3..];
    let (severity, code_and_msg) = if let Some(r) = rest.strip_prefix("error ") {
        ("error", r)
    } else {
        let r = rest.strip_prefix("warning ")?;
        ("warning", r)
    };
    let colon = code_and_msg.find(':')?;
    let code = code_and_msg[..colon].trim().to_string();
    let msg_raw = code_and_msg[colon + 1..].trim();
    let msg = msg_raw
        .rfind(" [")
        .map(|i| msg_raw[..i].trim())
        .unwrap_or(msg_raw)
        .to_string();
    Some(CSharpBuildDiagnostic {
        file,
        line: line_num,
        column: col_num,
        severity: severity.to_string(),
        code,
        message: msg,
    })
}
