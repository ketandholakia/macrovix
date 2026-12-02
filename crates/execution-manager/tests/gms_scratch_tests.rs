use macrovix_execution_manager::gms_scratch::{
    GmsManagerPort, GmsScratchError, GmsScratchQualificationManager, LoadedGmsProjectInfo,
    ScratchGmsSpec,
};
use std::path::{Path, PathBuf};

const LAB_SHA: &str = "4389c8eb35b87a2cabfec41fd155ebb340f3502cd17032bd219ff81b5a10a14b";
const SRC_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

struct FakeGmsPort {
    projects: Vec<LoadedGmsProjectInfo>,
    fail_load: bool,
    fail_unload: bool,
    override_loaded: Option<LoadedGmsProjectInfo>,
    deleted_paths: Vec<PathBuf>,
    unloaded_paths: Vec<String>,
    observed_copy_file: Option<bool>,
    observed_for_all_users: Option<bool>,
}

impl FakeGmsPort {
    fn new(initial: Vec<LoadedGmsProjectInfo>) -> Self {
        Self {
            projects: initial,
            fail_load: false,
            fail_unload: false,
            override_loaded: None,
            deleted_paths: Vec::new(),
            unloaded_paths: Vec::new(),
            observed_copy_file: None,
            observed_for_all_users: None,
        }
    }
}

impl GmsManagerPort for FakeGmsPort {
    fn list_projects(&self) -> Result<Vec<LoadedGmsProjectInfo>, String> {
        Ok(self.projects.clone())
    }

    fn load_project(
        &mut self,
        file_name: &str,
        copy_file: bool,
        for_all_users: bool,
    ) -> Result<LoadedGmsProjectInfo, String> {
        self.observed_copy_file = Some(copy_file);
        self.observed_for_all_users = Some(for_all_users);
        if self.fail_load {
            return Err("Simulated GMSProjects.Load COM failure".to_string());
        }
        let info = self
            .override_loaded
            .clone()
            .unwrap_or_else(|| LoadedGmsProjectInfo {
                name: "MacroVixPhase00Lab".to_string(),
                full_file_name: file_name.to_string(),
                locked: false,
                password_protected: false,
                file_sha256: LAB_SHA.to_string(),
            });
        self.projects.push(info.clone());
        Ok(info)
    }

    fn unload_project(&mut self, full_file_name: &str) -> Result<(), String> {
        self.unloaded_paths.push(full_file_name.to_string());
        if self.fail_unload {
            return Err("Simulated GMSProject.Unload COM failure".to_string());
        }
        self.projects
            .retain(|p| !p.full_file_name.eq_ignore_ascii_case(full_file_name));
        Ok(())
    }

    fn delete_scratch_file(&mut self, path: &Path) -> Result<(), String> {
        self.deleted_paths.push(path.to_path_buf());
        Ok(())
    }
}

fn base_spec() -> ScratchGmsSpec {
    ScratchGmsSpec {
        scratch_root: PathBuf::from(r"D:\ketan\github\macrovix\tmp\scratch-gms"),
        auto_load_dirs: vec![
            PathBuf::from(r"C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Draw\GMS"),
            PathBuf::from(
                r"C:\Users\Ketan\AppData\Roaming\Corel\CorelDRAW Graphics Suite 2021\Draw\GMS",
            ),
        ],
        global_macros_path: PathBuf::from(
            r"C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Draw\GlobalMacros.gms",
        ),
        scratch_gms_path: PathBuf::from(
            r"D:\ketan\github\macrovix\tmp\scratch-gms\MacroVixPhase00Lab.gms",
        ),
        expected_project_name: "MacroVixPhase00Lab".to_string(),
        expected_artifact_sha256: LAB_SHA.to_string(),
        actual_artifact_sha256: LAB_SHA.to_string(),
        expected_source_sha256: SRC_SHA.to_string(),
        startup_code_verified: true,
    }
}

fn user_global_project() -> LoadedGmsProjectInfo {
    LoadedGmsProjectInfo {
        name: "GlobalMacros".to_string(),
        full_file_name:
            r"C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Draw\GlobalMacros.gms"
                .to_string(),
        locked: false,
        password_protected: false,
        file_sha256: "04ba5056d62b567faa8fe60de0672188f836edfd6e99e20232e1811e6b1d6fdd".to_string(),
    }
}

#[test]
fn synthetic_scratch_load_unload_enforces_copy_false_and_preserves_user_projects() {
    let mut mgr = GmsScratchQualificationManager::new();
    let mut port = FakeGmsPort::new(vec![user_global_project()]);
    let spec = base_spec();

    let report = mgr
        .qualify_scratch_load_unload(&mut port, &spec)
        .expect("synthetic load/unload");
    assert_eq!(report.initial_project_count, 1);
    assert_eq!(report.final_project_count, 1);
    assert!(report.scratch_file_deleted);
    assert_eq!(port.observed_copy_file, Some(false));
    assert_eq!(port.observed_for_all_users, Some(false));
    assert_eq!(port.unloaded_paths.len(), 1);
    assert_eq!(port.deleted_paths, vec![spec.scratch_gms_path]);
    assert!(!mgr.recovery_required());
}

#[test]
fn refuses_unowned_autoload_and_global_macros_paths() {
    let mut mgr = GmsScratchQualificationManager::new();
    let mut port = FakeGmsPort::new(vec![]);

    let mut autoload = base_spec();
    autoload.scratch_gms_path = PathBuf::from(
        r"C:\Users\Ketan\AppData\Roaming\Corel\CorelDRAW Graphics Suite 2021\Draw\GMS\MacroVixPhase00Lab.gms",
    );
    assert_eq!(
        mgr.qualify_scratch_load_unload(&mut port, &autoload),
        Err(GmsScratchError::InvalidScratchOwnership)
    );

    let mut traversal = base_spec();
    traversal.scratch_gms_path =
        PathBuf::from(r"D:\ketan\github\macrovix\tmp\scratch-gms\..\other\Lab.gms");
    assert_eq!(
        mgr.qualify_scratch_load_unload(&mut port, &traversal),
        Err(GmsScratchError::InvalidScratchOwnership)
    );
    assert!(port.deleted_paths.is_empty());
}

#[test]
fn refuses_collision_fingerprint_mismatch_protected_and_ambiguous_identity() {
    let mut mgr = GmsScratchQualificationManager::new();

    let mut collision_port = FakeGmsPort::new(vec![LoadedGmsProjectInfo {
        name: "MacroVixPhase00Lab".to_string(),
        full_file_name: r"C:\Other\MacroVixPhase00Lab.gms".to_string(),
        locked: false,
        password_protected: false,
        file_sha256: LAB_SHA.to_string(),
    }]);
    assert_eq!(
        mgr.qualify_scratch_load_unload(&mut collision_port, &base_spec()),
        Err(GmsScratchError::ProjectNameCollision)
    );

    let mut bad_hash = base_spec();
    bad_hash.actual_artifact_sha256 = "0".repeat(64);
    let mut port = FakeGmsPort::new(vec![]);
    assert_eq!(
        mgr.qualify_scratch_load_unload(&mut port, &bad_hash),
        Err(GmsScratchError::ArtifactFingerprintMismatch)
    );

    port.override_loaded = Some(LoadedGmsProjectInfo {
        name: "MacroVixPhase00Lab".to_string(),
        full_file_name: base_spec().scratch_gms_path.to_string_lossy().to_string(),
        locked: false,
        password_protected: true,
        file_sha256: LAB_SHA.to_string(),
    });
    assert_eq!(
        mgr.qualify_scratch_load_unload(&mut port, &base_spec()),
        Err(GmsScratchError::ProtectedProjectRefused)
    );

    port.override_loaded = Some(LoadedGmsProjectInfo {
        name: "DifferentProject".to_string(),
        full_file_name: base_spec().scratch_gms_path.to_string_lossy().to_string(),
        locked: false,
        password_protected: false,
        file_sha256: LAB_SHA.to_string(),
    });
    assert_eq!(
        mgr.qualify_scratch_load_unload(&mut port, &base_spec()),
        Err(GmsScratchError::AmbiguousProjectIdentity)
    );
}

#[test]
fn load_failure_and_unload_failure_preserve_recovery_gate_and_cleanup_limits() {
    let mut mgr = GmsScratchQualificationManager::new();
    let mut port = FakeGmsPort::new(vec![user_global_project()]);
    port.fail_load = true;
    assert_eq!(
        mgr.qualify_scratch_load_unload(&mut port, &base_spec()),
        Err(GmsScratchError::LoadFailed)
    );
    assert!(!mgr.recovery_required());
    assert!(port.deleted_paths.is_empty());

    port.fail_load = false;
    port.fail_unload = true;
    assert_eq!(
        mgr.qualify_scratch_load_unload(&mut port, &base_spec()),
        Err(GmsScratchError::UnloadFailed)
    );
    assert!(mgr.recovery_required());
    assert!(port.deleted_paths.is_empty());

    port.fail_unload = false;
    assert_eq!(
        mgr.qualify_scratch_load_unload(&mut port, &base_spec()),
        Err(GmsScratchError::RecoveryRequiredBlocked)
    );
}
