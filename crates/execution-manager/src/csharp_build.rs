//! Controlled C# workspace build service (gated behind `CSHARP_WORKSPACE_BUILD_ENABLED = false`).
//!
//! Uses backend-generated minimal SDK `.csproj` files, immutable staged source snapshots,
//! pinned `dotnet.exe` (`EXPECTED_DOTNET_SHA256`), Job Object containment, bounded diagnostics,
//! and verified output artifact manifests without executing the compiled assembly.

use crate::external_worker::{
    ContainedWorker, EXPECTED_DOTNET_EXE, EXPECTED_DOTNET_SHA256, sha256_hex_bytes, sha256_hex_file,
};
use crate::runtime_consent::{
    CSHARP_WORKSPACE_BUILD_ENABLED, generate_restricted_sdk_csproj,
    validate_restricted_sdk_csproj_text,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

pub const MAX_BUILD_DIAGNOSTICS: usize = 200;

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
    pub actor: String,
    pub workspace_id: String,
    pub project_id: String,
    pub build_id: String,
    pub assembly_name: String,
    pub target_framework: String,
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
        if req.target_framework != "net10.0" {
            return Err("Only net10.0 target framework is qualified.");
        }
        for forbidden in [
            "Directory.Build.props",
            "Directory.Build.targets",
            "Directory.Packages.props",
            "NuGet.Config",
            "nuget.config",
        ] {
            if project_root.join(forbidden).exists() {
                return Err(
                    "Inherited Directory.Build.props/targets, Directory.Packages.props, or NuGet.Config is not permitted.",
                );
            }
        }
        let rel_refs: Vec<&str> = req.source_rel_paths.iter().map(|s| s.as_str()).collect();
        let generated_csproj = generate_restricted_sdk_csproj(&req.assembly_name, &rel_refs)?;
        validate_restricted_sdk_csproj_text(project_root, &generated_csproj)?;

        let mut source_hashes = BTreeMap::new();
        let mut rev_buf = String::new();
        for rel in &req.source_rel_paths {
            let norm = rel.replace('\\', "/");
            let full = project_root.join(norm.replace('/', "\\"));
            if !full.is_file() {
                return Err("C# source file does not exist.");
            }
            let sha = sha256_hex_file(&full).map_err(|_| "Failed to hash C# source file.")?;
            rev_buf.push_str(&norm);
            rev_buf.push(':');
            rev_buf.push_str(&sha);
            rev_buf.push('\n');
            source_hashes.insert(norm, sha);
        }
        let source_revision = sha256_hex_bytes(rev_buf.as_bytes());
        let csproj_sha256 = sha256_hex_bytes(generated_csproj.as_bytes());

        let dotnet_exe = PathBuf::from(EXPECTED_DOTNET_EXE);
        let actual_dotnet_sha =
            sha256_hex_file(&dotnet_exe).map_err(|_| "Pinned dotnet.exe unavailable.")?;
        if !actual_dotnet_sha.eq_ignore_ascii_case(EXPECTED_DOTNET_SHA256) {
            return Err("dotnet.exe SHA-256 mismatch.");
        }

        Ok(CSharpBuildPreview {
            preview_id: format!("csb_prev_{}_{}", req.build_id, req.now_epoch_ms),
            actor: req.actor.clone(),
            workspace_id: req.workspace_id.clone(),
            project_id: req.project_id.clone(),
            build_id: req.build_id.clone(),
            assembly_name: req.assembly_name.clone(),
            target_framework: req.target_framework.clone(),
            source_hashes,
            source_revision,
            generated_csproj,
            csproj_sha256,
            dotnet_exe: EXPECTED_DOTNET_EXE.to_string(),
            dotnet_sha256: actual_dotnet_sha,
            timeout_ms: req.timeout_ms,
            expires_at_epoch_ms: req.now_epoch_ms.saturating_add(120_000),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_build(
        &self,
        project_root: &Path,
        staging_root: &Path,
        preview: &CSharpBuildPreview,
        actor: &str,
        workspace_id: &str,
        operator_confirmed: bool,
        now_epoch_ms: i64,
        cancel: &AtomicBool,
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
        for forbidden in [
            "Directory.Build.props",
            "Directory.Build.targets",
            "Directory.Packages.props",
            "NuGet.Config",
            "nuget.config",
        ] {
            if project_root.join(forbidden).exists() {
                return Err("Inherited MSBuild/NuGet configuration detected.");
            }
        }

        if staging_root.exists()
            && !staging_root
                .join("obj")
                .join("project.assets.json")
                .exists()
        {
            let _ = std::fs::remove_dir_all(staging_root);
        }
        std::fs::create_dir_all(staging_root).map_err(|_| "Failed to create build staging dir.")?;

        // Stage immutable source snapshot & verify against preview hashes
        for (rel, expected_sha) in &preview.source_hashes {
            let src = project_root.join(rel.replace('/', "\\"));
            let dst = staging_root.join(rel.replace('/', "\\"));
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent).map_err(|_| "Failed to create staging subdir.")?;
            }
            if dst.exists() {
                if let Ok(meta) = std::fs::metadata(&dst) {
                    let mut perms = meta.permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    perms.set_readonly(false);
                    let _ = std::fs::set_permissions(&dst, perms);
                }
                let _ = std::fs::remove_file(&dst);
            }
            std::fs::copy(&src, &dst).map_err(|_| "Failed to stage C# source file.")?;
            let actual_sha =
                sha256_hex_file(&dst).map_err(|_| "Failed to hash staged C# source.")?;
            if !actual_sha.eq_ignore_ascii_case(expected_sha) {
                return Err("C# source file modified after build preview.");
            }
            let mut perms = std::fs::metadata(&dst)
                .map_err(|_| "Failed to stat staged source.")?
                .permissions();
            perms.set_readonly(true);
            let _ = std::fs::set_permissions(&dst, perms);
        }

        let csproj_path = staging_root.join(format!("{}.csproj", preview.assembly_name));
        std::fs::write(&csproj_path, &preview.generated_csproj)
            .map_err(|_| "Failed to write generated .csproj.")?;

        let dotnet_exe = PathBuf::from(&preview.dotnet_exe);
        let dotnet_home = staging_root.join(".dotnet-home");
        let _ = std::fs::create_dir_all(&dotnet_home);
        let mut build_env = vec![
            "DOTNET_SKIP_FIRST_TIME_EXPERIENCE=1".to_string(),
            "DOTNET_CLI_TELEMETRY_OPTOUT=1".to_string(),
            "DOTNET_MULTILEVEL_LOOKUP=0".to_string(),
            format!("DOTNET_CLI_HOME={}", dotnet_home.display()),
            format!("TEMP={}", dotnet_home.display()),
            format!("TMP={}", dotnet_home.display()),
        ];
        for key in ["USERPROFILE", "LOCALAPPDATA", "APPDATA"] {
            if let Ok(val) = std::env::var(key) {
                build_env.push(format!("{key}={val}"));
            }
        }
        let cmd = format!(
            "\"{}\" build \"{}\" --no-restore --nologo --disable-build-servers -p:UseSharedCompilation=false -v:minimal",
            dotnet_exe.display(),
            csproj_path.display()
        );

        self.spawn_attempts.fetch_add(1, Ordering::AcqRel);
        let worker = ContainedWorker::spawn_verified_with_extra_env(
            &dotnet_exe,
            EXPECTED_DOTNET_SHA256,
            &csproj_path,
            None,
            &cmd,
            staging_root,
            16,
            1024 * 1024 * 1024,
            &build_env,
        )
        .map_err(|_| "Failed to spawn contained dotnet build worker.")?;

        let outcome = worker
            .wait_and_collect_output(Duration::from_millis(u64::from(preview.timeout_ms)), cancel);

        let mut diagnostics = Vec::new();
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

        if outcome.cancelled {
            return Ok(CSharpBuildResult {
                build_id: preview.build_id.clone(),
                lifecycle: "cancelled".to_string(),
                diagnostics,
                output_manifest: None,
                cancelled: true,
                timed_out: false,
                quiescence_proven: outcome.witness.quiescence_proven,
                error_message: "C# build cancelled; Job Object terminated.".to_string(),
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
        let out_dir = staging_root.join("bin").join("Debug").join("net10.0");
        let dll_path = out_dir.join(format!("{}.dll", preview.assembly_name));
        let runtimeconfig_path =
            out_dir.join(format!("{}.runtimeconfig.json", preview.assembly_name));
        let deps_path = out_dir.join(format!("{}.deps.json", preview.assembly_name));

        let dll_sha256 = sha256_hex_file(&dll_path).map_err(|_| "Compiled .dll missing.")?;
        let runtimeconfig_sha256 = sha256_hex_file(&runtimeconfig_path)
            .map_err(|_| "Compiled .runtimeconfig.json missing.")?;
        let deps_sha256 =
            sha256_hex_file(&deps_path).map_err(|_| "Compiled .deps.json missing.")?;

        Ok(CSharpBuildResult {
            build_id: preview.build_id.clone(),
            lifecycle: "completed".to_string(),
            diagnostics,
            output_manifest: Some(CSharpBuildOutputManifest {
                dll_path,
                dll_sha256,
                runtimeconfig_path,
                runtimeconfig_sha256,
                deps_path,
                deps_sha256,
            }),
            cancelled: false,
            timed_out: false,
            quiescence_proven: outcome.witness.quiescence_proven,
            error_message: String::new(),
        })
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
