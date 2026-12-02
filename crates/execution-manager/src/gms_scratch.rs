//! Offline policy & qualification state machine for independent `GMSManager`
//! scratch `Load`/`Unload` (`NQ-03b`, zero `Application.VBE` access).
//!
//! Offline tests use synthetic/mocked `GmsManagerPort` implementations and
//! NEVER claim live CorelDRAW `GMSManager` qualification.

use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedGmsProjectInfo {
    pub name: String,
    pub full_file_name: String,
    pub locked: bool,
    pub password_protected: bool,
    pub file_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScratchGmsSpec {
    pub scratch_root: PathBuf,
    pub auto_load_dirs: Vec<PathBuf>,
    pub global_macros_path: PathBuf,
    pub scratch_gms_path: PathBuf,
    pub expected_project_name: String,
    pub expected_artifact_sha256: String,
    pub actual_artifact_sha256: String,
    pub expected_source_sha256: String,
    pub startup_code_verified: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GmsScratchError {
    RecoveryRequiredBlocked,
    InvalidScratchOwnership,
    StartupCodeUnverified,
    ArtifactFingerprintMismatch,
    ProjectNameCollision,
    ProtectedProjectRefused,
    AmbiguousProjectIdentity,
    LoadFailed,
    UnloadFailed,
    InventoryMismatchAfterUnload,
}

pub trait GmsManagerPort {
    fn list_projects(&self) -> Result<Vec<LoadedGmsProjectInfo>, String>;
    fn load_project(
        &mut self,
        file_name: &str,
        copy_file: bool,
        for_all_users: bool,
    ) -> Result<LoadedGmsProjectInfo, String>;
    fn unload_project(&mut self, full_file_name: &str) -> Result<(), String>;
    fn delete_scratch_file(&mut self, path: &Path) -> Result<(), String>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GmsScratchReport {
    pub initial_project_count: usize,
    pub loaded_project: LoadedGmsProjectInfo,
    pub final_project_count: usize,
    pub scratch_file_deleted: bool,
}

#[derive(Debug, Default)]
pub struct GmsScratchQualificationManager {
    recovery_required: bool,
}

impl GmsScratchQualificationManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn recovery_required(&self) -> bool {
        self.recovery_required
    }

    pub fn qualify_scratch_load_unload<P: GmsManagerPort>(
        &mut self,
        port: &mut P,
        spec: &ScratchGmsSpec,
    ) -> Result<GmsScratchReport, GmsScratchError> {
        if self.recovery_required {
            return Err(GmsScratchError::RecoveryRequiredBlocked);
        }
        if !spec.startup_code_verified {
            return Err(GmsScratchError::StartupCodeUnverified);
        }
        if !is_valid_sha256(&spec.expected_artifact_sha256)
            || !is_valid_sha256(&spec.expected_source_sha256)
            || !spec
                .actual_artifact_sha256
                .eq_ignore_ascii_case(&spec.expected_artifact_sha256)
        {
            return Err(GmsScratchError::ArtifactFingerprintMismatch);
        }

        validate_scratch_ownership(spec)?;

        let initial_projects = port
            .list_projects()
            .map_err(|_| GmsScratchError::LoadFailed)?;
        let initial_count = initial_projects.len();

        let scratch_norm = normalize_path(&spec.scratch_gms_path)?;
        for existing in &initial_projects {
            if existing
                .name
                .eq_ignore_ascii_case(&spec.expected_project_name)
                || normalize_str_path(&existing.full_file_name) == Some(scratch_norm.clone())
            {
                return Err(GmsScratchError::ProjectNameCollision);
            }
        }

        let loaded = port
            .load_project(&spec.scratch_gms_path.to_string_lossy(), false, false)
            .map_err(|_| GmsScratchError::LoadFailed)?;

        if loaded.locked || loaded.password_protected {
            if port.unload_project(&loaded.full_file_name).is_err() {
                self.recovery_required = true;
            }
            return Err(GmsScratchError::ProtectedProjectRefused);
        }

        let loaded_norm = normalize_str_path(&loaded.full_file_name);
        if !loaded
            .name
            .eq_ignore_ascii_case(&spec.expected_project_name)
            || loaded_norm.as_deref() != Some(scratch_norm.as_str())
            || !loaded
                .file_sha256
                .eq_ignore_ascii_case(&spec.expected_artifact_sha256)
        {
            if port.unload_project(&loaded.full_file_name).is_err() {
                self.recovery_required = true;
            }
            return Err(GmsScratchError::AmbiguousProjectIdentity);
        }

        if port.unload_project(&loaded.full_file_name).is_err() {
            self.recovery_required = true;
            return Err(GmsScratchError::UnloadFailed);
        }

        let after_projects = port
            .list_projects()
            .map_err(|_| GmsScratchError::InventoryMismatchAfterUnload)?;
        if after_projects.len() != initial_count {
            self.recovery_required = true;
            return Err(GmsScratchError::InventoryMismatchAfterUnload);
        }

        let scratch_file_deleted = port.delete_scratch_file(&spec.scratch_gms_path).is_ok();

        Ok(GmsScratchReport {
            initial_project_count: initial_count,
            loaded_project: loaded,
            final_project_count: after_projects.len(),
            scratch_file_deleted,
        })
    }
}

fn validate_scratch_ownership(spec: &ScratchGmsSpec) -> Result<(), GmsScratchError> {
    let root = normalize_path(&spec.scratch_root)?;
    let target = normalize_path(&spec.scratch_gms_path)?;
    let global = normalize_path(&spec.global_macros_path)?;

    if target == global || !target.ends_with(".gms") {
        return Err(GmsScratchError::InvalidScratchOwnership);
    }
    let root_prefix = format!("{root}/");
    if !target.starts_with(&root_prefix) {
        return Err(GmsScratchError::InvalidScratchOwnership);
    }
    for dir in &spec.auto_load_dirs {
        let auto = normalize_path(dir)?;
        let auto_prefix = format!("{auto}/");
        if target == auto || target.starts_with(&auto_prefix) {
            return Err(GmsScratchError::InvalidScratchOwnership);
        }
    }
    Ok(())
}

fn normalize_str_path(raw: &str) -> Option<String> {
    normalize_path(Path::new(raw)).ok()
}

fn normalize_path(path: &Path) -> Result<String, GmsScratchError> {
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => return Err(GmsScratchError::InvalidScratchOwnership),
            Component::CurDir => {}
            Component::Prefix(p) => {
                parts.push(p.as_os_str().to_string_lossy().to_ascii_lowercase())
            }
            Component::RootDir => {}
            Component::Normal(s) => parts.push(s.to_string_lossy().to_ascii_lowercase()),
        }
    }
    if parts.is_empty() {
        return Err(GmsScratchError::InvalidScratchOwnership);
    }
    Ok(parts.join("/"))
}

fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
