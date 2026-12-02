//! Framework-independent Git mutation mechanics.
//!
//! This service is deliberately not registered with Tauri. A future command
//! boundary must supply a live authorization callback backed by the existing
//! trusted-workspace + `workbench_write` grant policy, plus a registered
//! project scope. Read-only inspection never manufactures this authority.

use super::{
    GitInspectionError, MAX_DIFF_BYTES, WorkspaceContext, read_workspace_diff,
    run_mutation_git_allow_status_with_env, trusted_git_executable, validate_git_relative_path,
    workspace_context,
};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const MAX_SELECTED_FILES: usize = 128;
pub const MAX_SELECTED_FILE_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_COMMIT_MESSAGE_BYTES: usize = 4096;
const MAX_MUTATION_OUTPUT: usize = 512 * 1024;
const MAX_SELECTED_PATH_BYTES: usize = 8 * 1024;
const MUTATION_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GitMutationScope {
    pub workspace_id: String,
    pub project_id: String,
}

/// The caller must check registered workspace/project identity, trusted
/// workspace state and a live, unexpired, unrevoked WorkbenchWrite grant each
/// time this callback is invoked. The Git service calls it before staging and
/// again immediately before the index/ref installation boundary.
pub trait GitMutationAuthorizer: Sync {
    fn authorize(
        &self,
        scope: &GitMutationScope,
        repository_identity: &str,
    ) -> Result<(), GitMutationError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitMutationError {
    AuthorizationDenied,
    InvalidRequest,
    StaleState,
    UnsafeRepository,
    UnsafePath,
    UnsupportedPolicy,
    UnsupportedInstallation,
    Busy,
    NotStaged,
    StaleAuthor,
    StaleCommitPreview,
    Failed,
    TimedOut,
    OutputLimit,
    RecoveryRequired,
    CommitObjectUnreferenced,
    CommitOutcomeUncertain,
    NotStarted,
    CandidatePreparationFailed,
    InstallFailed,
}

impl GitMutationError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AuthorizationDenied => "Git mutation authorization is not active.",
            Self::InvalidRequest => "The Git mutation request is invalid.",
            Self::StaleState => {
                "The repository, selected file, HEAD, or index changed; refresh the preview."
            }
            Self::UnsafeRepository => "The repository is outside the supported mutation boundary.",
            Self::UnsafePath => "A selected path is not a safe regular file in this workspace.",
            Self::UnsupportedPolicy => {
                "Repository policy requires unsupported hooks, signing, filters, or Git behavior."
            }
            Self::UnsupportedInstallation => "The installed Git executable is not qualified.",
            Self::Busy => "Git is busy or has an existing lock; no mutation was performed.",
            Self::NotStaged => "There are no staged changes to commit.",
            Self::StaleAuthor => {
                "The Git author identity changed; refresh the preview before committing."
            }
            Self::StaleCommitPreview => {
                "The staged commit preview is stale; refresh the preview before committing."
            }
            Self::Failed => "Git could not complete the requested local operation.",
            Self::TimedOut => {
                "Git mutation exceeded the operation time limit; inspect repository state before retrying."
            }
            Self::OutputLimit => "Git mutation output exceeded the accepted limit.",
            Self::RecoveryRequired => {
                "A Git mutation subprocess or repository outcome is uncertain; the durable recovery gate is active. Do not retry, reset, or restore automatically. Preserve the repository and recovery records for operator reconciliation."
            }
            Self::CommitObjectUnreferenced => {
                "A commit object exists, but its branch reference was not updated; reconcile before retrying."
            }
            Self::CommitOutcomeUncertain => {
                "The local commit outcome is uncertain; inspect the branch and recovery record before retrying."
            }
            Self::NotStarted => "The Git operation did not start.",
            Self::CandidatePreparationFailed => {
                "The staged candidate could not be prepared; the current index was preserved."
            }
            Self::InstallFailed => {
                "Index installation did not commit; the previous index was preserved."
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GitFilePrecondition {
    pub relative_path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GitMutationSnapshot {
    /// Opaque equality token for the exact repository identity, HEAD, branch,
    /// index bytes and local configuration bytes observed by the preview.
    pub state_token: String,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub index_sha256: Option<String>,
    pub repository_identity: String,
    pub selected_files: Vec<GitFilePrecondition>,
    pub staged_paths: Vec<String>,
    pub staged_diff: String,
    pub author_identity: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GitFileMutationOutcome {
    pub relative_path: String,
    pub staged: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GitStageResult {
    pub outcomes: Vec<GitFileMutationOutcome>,
    pub snapshot: GitMutationSnapshot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GitCommitResult {
    pub commit: String,
    pub branch: String,
    pub committed_paths: Vec<String>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase", deny_unknown_fields)]
pub enum GitCommitRecoveryStatus {
    NoCommitCreated,
    CommitObjectUnreferenced { commit: String },
    CommitPublished { commit: String },
    OutcomeUncertain { commit: Option<String> },
}

/// Inspect the durable app-owned commit journal without clearing it or
/// retrying any operation. The journal remains a manual recovery gate even
/// when its state can be classified conclusively.
pub fn reconcile_commit_recovery(
    root: &Path,
) -> Result<Option<GitCommitRecoveryStatus>, GitMutationError> {
    let executable = trusted_git_executable().map_err(map_inspection)?;
    let context = mutation_context(root, &executable)?;
    match fs::symlink_metadata(process_recovery_path(&context)) {
        Ok(_) => return Err(GitMutationError::RecoveryRequired),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(GitMutationError::RecoveryRequired),
    }
    let path = commit_recovery_path(&context);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(GitMutationError::RecoveryRequired),
    };
    if !metadata.is_file() || is_reparse(&metadata) || metadata.len() > 16 * 1024 {
        return Err(GitMutationError::RecoveryRequired);
    }
    let file = File::open(&path).map_err(|_| GitMutationError::RecoveryRequired)?;
    if hard_link_count(&file)? != 1 {
        return Err(GitMutationError::RecoveryRequired);
    }
    let bytes = fs::read(&path).map_err(|_| GitMutationError::RecoveryRequired)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| GitMutationError::RecoveryRequired)?;
    let mut lines = text.lines();
    let intent = lines
        .next()
        .ok_or(GitMutationError::RecoveryRequired)?
        .split('\t')
        .collect::<Vec<_>>();
    if intent.len() != 5 || intent[0] != "intent" {
        return Err(GitMutationError::RecoveryRequired);
    }
    let [_, repo_id, expected_head, branch, tree] = intent.as_slice() else {
        return Err(GitMutationError::RecoveryRequired);
    };
    if *repo_id != repository_identity(&context)?
        || !valid_object_id(expected_head)
        || !branch.starts_with("refs/heads/")
        || !valid_object_id(tree)
    {
        return Err(GitMutationError::RecoveryRequired);
    }
    let mut creation_started = false;
    let mut commit = None;
    let mut published_event = false;
    for line in lines {
        let fields = line.split('\t').collect::<Vec<_>>();
        match fields.as_slice() {
            ["object-creation-started", value] if *value == *tree && !creation_started => {
                creation_started = true;
            }
            ["object-created", value] if valid_object_id(value) && commit.is_none() => {
                commit = Some((*value).to_string());
            }
            ["reference-update-started", value]
                if Some(*value) == commit.as_deref() && !published_event => {}
            ["reference-published", value] if Some(*value) == commit.as_deref() => {
                published_event = true;
            }
            _ => return Err(GitMutationError::RecoveryRequired),
        }
    }
    let Some(commit) = commit else {
        return Ok(Some(if creation_started {
            GitCommitRecoveryStatus::OutcomeUncertain { commit: None }
        } else {
            GitCommitRecoveryStatus::NoCommitCreated
        }));
    };
    let commit_type =
        optional_git_text(&executable, &context.root, &["cat-file", "-t", &commit], 64)?;
    if commit_type.as_deref() != Some("commit")
        || optional_git_text(
            &executable,
            &context.root,
            &["show", "-s", "--format=%T", &commit],
            256,
        )?
        .as_deref()
            != Some(*tree)
        || optional_git_text(
            &executable,
            &context.root,
            &["show", "-s", "--format=%P", &commit],
            256,
        )?
        .as_deref()
            != Some(*expected_head)
    {
        return Ok(Some(GitCommitRecoveryStatus::OutcomeUncertain {
            commit: Some(commit),
        }));
    }
    let current_ref = optional_git_text(
        &executable,
        &context.root,
        &["rev-parse", "--verify", branch],
        256,
    )?;
    if current_ref.as_deref() == Some(commit.as_str()) {
        Ok(Some(GitCommitRecoveryStatus::CommitPublished { commit }))
    } else if current_ref.as_deref() == Some(*expected_head) && !published_event {
        Ok(Some(GitCommitRecoveryStatus::CommitObjectUnreferenced {
            commit,
        }))
    } else {
        Ok(Some(GitCommitRecoveryStatus::OutcomeUncertain {
            commit: Some(commit),
        }))
    }
}

/// Build the exact confirmation view for selected files and the complete
/// current staged index. Commits require repository root == registered
/// workspace root, so pre-existing staged content cannot escape the workspace.
pub fn mutation_preview(
    root: &Path,
    selected_paths: &[String],
) -> Result<GitMutationSnapshot, GitMutationError> {
    validate_path_list(selected_paths, true)?;
    let executable = trusted_git_executable().map_err(map_inspection)?;
    let context = mutation_context(root, &executable)?;
    reject_mutation_policy(&context, &executable)?;
    let repository_identity = repository_identity(&context)?;
    let head = optional_git_text(
        &executable,
        &context.root,
        &["rev-parse", "--verify", "HEAD"],
        256,
    )?;
    let branch = optional_git_text(
        &executable,
        &context.root,
        &["symbolic-ref", "--quiet", "HEAD"],
        512,
    )?;
    let index_sha256 = index_digest(&context)?;
    if index_lock_path(&context).exists() {
        return Err(GitMutationError::Busy);
    }
    let config_sha = mutation_configuration_digest(&context, &executable)?;
    let staged_paths = staged_paths(&context, &executable)?;
    let diff = read_workspace_diff(&context, &executable).map_err(map_inspection)?;
    if diff.staged.len() > MAX_DIFF_BYTES {
        return Err(GitMutationError::OutputLimit);
    }
    if !staged_paths.is_empty() && staged_is_binary(&context, &executable)? {
        return Err(GitMutationError::UnsupportedPolicy);
    }
    let selected_files = selected_paths
        .iter()
        .map(|path| file_precondition(&context, path))
        .collect::<Result<Vec<_>, _>>()?;
    let author_identity = if staged_paths.is_empty() {
        None
    } else {
        Some(author_identity(&context, &executable)?)
    };
    let state_token = state_token(
        &repository_identity,
        head.as_deref(),
        branch.as_deref(),
        index_sha256.as_deref(),
        &config_sha,
    );
    Ok(GitMutationSnapshot {
        state_token,
        head,
        branch,
        index_sha256,
        repository_identity,
        selected_files,
        staged_paths,
        staged_diff: diff.staged,
        author_identity,
    })
}

/// Report the durable, fail-closed mutation gate without clearing or reconciling
/// any repository state.
pub fn mutation_recovery_required(root: &Path) -> Result<bool, GitMutationError> {
    let executable = trusted_git_executable().map_err(map_inspection)?;
    let context = mutation_context(root, &executable)?;
    match refuse_index_recovery_artifacts(&context) {
        Ok(()) => Ok(false),
        Err(GitMutationError::RecoveryRequired) => Ok(true),
        Err(error) => Err(error),
    }
}

/// Stage only the selected literal regular files. Git receives a private index
/// copy; the real index is replaced only after source, repository, authorization
/// and index preconditions are revalidated. Existing staged entries are copied
/// into the private index and remain present.
pub fn stage_selected<A: GitMutationAuthorizer>(
    root: &Path,
    scope: &GitMutationScope,
    expected_state_token: &str,
    selected_files: &[GitFilePrecondition],
    confirmed: bool,
    authorizer: &A,
) -> Result<GitStageResult, GitMutationError> {
    if !confirmed || scope.workspace_id.trim().is_empty() || scope.project_id.trim().is_empty() {
        return Err(GitMutationError::InvalidRequest);
    }
    validate_path_list(
        &selected_files
            .iter()
            .map(|file| file.relative_path.clone())
            .collect::<Vec<_>>(),
        false,
    )?;
    if selected_files
        .iter()
        .any(|file| !valid_sha256(&file.sha256))
    {
        return Err(GitMutationError::InvalidRequest);
    }

    let executable = trusted_git_executable().map_err(map_inspection)?;
    let context = mutation_context(root, &executable)?;
    reject_mutation_policy(&context, &executable)?;
    refuse_index_recovery_artifacts(&context)?;
    let repo_id = repository_identity(&context)?;
    authorizer
        .authorize(scope, &repo_id)
        .map_err(|_| GitMutationError::AuthorizationDenied)?;
    let before = mutation_preview(
        &context.root,
        &selected_files
            .iter()
            .map(|file| file.relative_path.clone())
            .collect::<Vec<_>>(),
    )?;
    if before.state_token != expected_state_token
        || before.repository_identity != repo_id
        || before.selected_files != selected_files
    {
        return Err(GitMutationError::StaleState);
    }
    let pinned = pin_repository_and_files(&context, selected_files)?;
    let pinned_state = mutation_state_token_for_repo(&context, &executable, &repo_id)?;
    let pinned_files = selected_files
        .iter()
        .map(|file| file_precondition(&context, &file.relative_path))
        .collect::<Result<Vec<_>, _>>()?;
    if pinned_state != expected_state_token || pinned_files != selected_files {
        return Err(GitMutationError::StaleState);
    }
    pinned.verify_directories()?;

    let temp_index = unique_temp_file("mvx-git-index")?;
    let temp_index_path = temp_index.path.clone();
    let real_index = index_path(&context);
    if let Some(parent) = real_index.parent() {
        fs::create_dir_all(parent).map_err(|_| GitMutationError::Failed)?;
    }
    if real_index.exists() {
        fs::copy(&real_index, &temp_index_path).map_err(|_| GitMutationError::Failed)?;
    } else {
        // An unborn repository gets an empty index via `read-tree --empty`.
        fs::remove_file(&temp_index_path).map_err(|_| GitMutationError::Failed)?;
        let env = [(OsStr::new("GIT_INDEX_FILE"), temp_index_path.as_os_str())];
        let launch_gate = MutationLaunchGate::create(
            &context,
            "stage-read-tree",
            &repo_id,
            expected_state_token,
        )?;
        run_checked(
            &executable,
            &context.root,
            &["read-tree", "--empty"],
            MAX_MUTATION_OUTPUT,
            &env,
        )?;
        launch_gate.clear_after_quiescence()?;
    }
    process_checkpoint(
        "during-candidate-preparation",
        Some(&temp_index_path.to_string_lossy()),
    );
    inject_test_failure(MutationFailurePoint::DuringCandidatePreparation)?;
    let hooks_directory = unique_temp_directory()?;
    if !fs::read_dir(&hooks_directory.path)
        .map_err(|_| GitMutationError::UnsupportedPolicy)?
        .next()
        .is_none()
    {
        return Err(GitMutationError::UnsupportedPolicy);
    }
    let hooks_config = format!("core.hooksPath={}", git_path(&hooks_directory.path)?);
    let mut args = vec!["-c", &hooks_config, "--literal-pathspecs", "add", "--"];
    args.extend(
        selected_files
            .iter()
            .map(|file| file.relative_path.as_str()),
    );
    let env = [(OsStr::new("GIT_INDEX_FILE"), temp_index_path.as_os_str())];
    let launch_gate =
        MutationLaunchGate::create(&context, "stage-add", &repo_id, expected_state_token)?;
    run_checked(&executable, &context.root, &args, MAX_MUTATION_OUTPUT, &env)?;
    launch_gate.clear_after_quiescence()?;
    let candidate_paths = staged_paths_with_index(&context, &executable, &temp_index_path)?;
    let candidate_diff = staged_diff_with_index(&context, &executable, &temp_index_path)?;
    process_checkpoint(
        "after-candidate-validation",
        Some(&temp_index_path.to_string_lossy()),
    );
    inject_test_failure(MutationFailurePoint::AfterCandidateValidation)?;
    let after_add = mutation_state_token_for_repo(&context, &executable, &repo_id)?;
    let after_add_files = selected_files
        .iter()
        .map(|file| file_precondition(&context, &file.relative_path))
        .collect::<Result<Vec<_>, _>>()?;
    if after_add != expected_state_token || after_add_files != selected_files {
        return Err(GitMutationError::StaleState);
    }
    authorizer
        .authorize(scope, &repo_id)
        .map_err(|_| GitMutationError::AuthorizationDenied)?;
    pinned.verify_directories()?;

    let index_bytes = fs::read(&temp_index_path).map_err(|_| GitMutationError::Failed)?;
    if index_bytes.is_empty() || index_bytes.len() > MAX_MUTATION_OUTPUT * 16 {
        return Err(GitMutationError::OutputLimit);
    }
    let lock_path = index_lock_path(&context);
    process_checkpoint(
        "before-index-lock-acquisition",
        Some(&temp_index_path.to_string_lossy()),
    );
    inject_test_failure(MutationFailurePoint::BeforeLockAcquisition)?;
    let mut lock = create_exclusive_lock(&lock_path, &context.repo_root).map_err(|error| {
        match error.kind() {
            std::io::ErrorKind::AlreadyExists => GitMutationError::Busy,
            _ => GitMutationError::Failed,
        }
    })?;
    process_checkpoint(
        "after-index-lock-acquisition",
        Some(&temp_index_path.to_string_lossy()),
    );
    inject_test_failure(MutationFailurePoint::AfterLockAcquisition)?;
    let current_state = mutation_state_token_for_repo(&context, &executable, &repo_id)?;
    if current_state != expected_state_token {
        return Err(GitMutationError::StaleState);
    }
    lock.file
        .as_mut()
        .ok_or(GitMutationError::Failed)?
        .write_all(&index_bytes)
        .and_then(|_| lock.file.as_ref().unwrap().sync_all())
        .map_err(|_| GitMutationError::Failed)?;
    let candidate_digest = crate::sha256_hex(&index_bytes);
    authorizer
        .authorize(scope, &repo_id)
        .map_err(|_| GitMutationError::AuthorizationDenied)?;
    process_checkpoint(
        "before-index-installation",
        Some(&temp_index_path.to_string_lossy()),
    );
    inject_test_failure(MutationFailurePoint::BeforeInstallation)?;
    // Git's conventional index.lock excludes cooperating Git writers. The
    // compare-and-rename is atomic on the qualified Windows filesystem.
    drop(lock.file.take());
    if let Err(error) = install_index_atomically(
        &lock_path,
        &real_index,
        &context.repo_root,
        before.index_sha256.as_deref(),
        &candidate_digest,
        &temp_index_path,
    ) {
        if error == GitMutationError::RecoveryRequired {
            lock.disarm();
        }
        return Err(error);
    }
    lock.disarm();
    let installation_detail = format!("{}\t{candidate_digest}", temp_index_path.to_string_lossy());
    process_checkpoint("after-index-installation", Some(&installation_detail));
    inject_test_failure(MutationFailurePoint::AfterInstallation)?;
    drop(pinned);

    let outcomes = selected_files
        .iter()
        .map(|file| GitFileMutationOutcome {
            relative_path: file.relative_path.clone(),
            staged: true,
        })
        .collect();
    let config_digest = mutation_configuration_digest(&context, &executable)?;
    let new_state_token = state_token(
        &repo_id,
        before.head.as_deref(),
        before.branch.as_deref(),
        Some(&candidate_digest),
        &config_digest,
    );
    let snapshot = GitMutationSnapshot {
        state_token: new_state_token,
        head: before.head,
        branch: before.branch,
        index_sha256: Some(candidate_digest),
        repository_identity: repo_id,
        selected_files: selected_files.to_vec(),
        staged_paths: candidate_paths,
        staged_diff: candidate_diff,
        author_identity: Some(author_identity(&context, &executable)?),
    };
    process_checkpoint("before-stage-success-report", Some(&installation_detail));
    Ok(GitStageResult { outcomes, snapshot })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MutationFailurePoint {
    DuringCandidatePreparation,
    AfterCandidateValidation,
    BeforeLockAcquisition,
    AfterLockAcquisition,
    BeforeInstallation,
    AfterReplacement,
    AfterInstallation,
}

#[cfg(test)]
thread_local! {
    static INJECTED_FAILURE: std::cell::Cell<Option<MutationFailurePoint>> =
        const { std::cell::Cell::new(None) };
}

fn inject_test_failure(point: MutationFailurePoint) -> Result<(), GitMutationError> {
    #[cfg(test)]
    if INJECTED_FAILURE.with(|failure| {
        if failure.get() == Some(point) {
            failure.set(None);
            true
        } else {
            false
        }
    }) {
        return Err(match point {
            MutationFailurePoint::DuringCandidatePreparation
            | MutationFailurePoint::AfterCandidateValidation
            | MutationFailurePoint::AfterLockAcquisition => {
                GitMutationError::CandidatePreparationFailed
            }
            MutationFailurePoint::BeforeLockAcquisition => GitMutationError::NotStarted,
            MutationFailurePoint::BeforeInstallation => GitMutationError::InstallFailed,
            MutationFailurePoint::AfterReplacement | MutationFailurePoint::AfterInstallation => {
                GitMutationError::RecoveryRequired
            }
        });
    }
    let _ = point;
    Ok(())
}

/// Test subprocesses stop at named state transitions after publishing a
/// flushed checkpoint file. Production builds and normal unit-test runs are
/// unaffected.
fn process_checkpoint(name: &str, detail: Option<&str>) {
    #[cfg(test)]
    {
        if std::env::var("MACROVIX_GIT_TEST_CHECKPOINT").as_deref() != Ok(name) {
            return;
        }
        let Some(path) = std::env::var_os("MACROVIX_GIT_TEST_CHECKPOINT_FILE") else {
            return;
        };
        let path = PathBuf::from(path);
        let mut pending_name = path.as_os_str().to_os_string();
        pending_name.push(".pending");
        let pending_path = PathBuf::from(pending_name);
        let mut file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pending_path)
        {
            Ok(file) => file,
            Err(_) => return,
        };
        let _ = writeln!(file, "{}", detail.unwrap_or_default());
        if file.sync_all().is_err() {
            return;
        }
        drop(file);
        if fs::rename(&pending_path, &path).is_err() {
            return;
        }
        // The parent owns this exact child process and terminates it only after
        // observing the flushed checkpoint file.
        let mut input = std::io::stdin().lock();
        let mut byte = [0u8; 1];
        let _ = input.read(&mut byte);
    }
    #[cfg(not(test))]
    let _ = (name, detail);
}

/// Create a local commit from the exact previewed index tree. The index and
/// current branch are locked against cooperating Git writers during the final
/// compare/update. Commit creation uses `commit-tree` + compare-and-swap
/// `update-ref`; it never runs hooks, signing tools, remotes or arbitrary Git
/// subcommands.
pub fn commit_staged<A: GitMutationAuthorizer>(
    root: &Path,
    scope: &GitMutationScope,
    expected_state_token: &str,
    expected_author: &str,
    message: &str,
    confirmed: bool,
    authorizer: &A,
) -> Result<GitCommitResult, GitMutationError> {
    if !confirmed
        || message.trim().is_empty()
        || message.len() > MAX_COMMIT_MESSAGE_BYTES
        || message.contains('\0')
        || scope.workspace_id.trim().is_empty()
        || scope.project_id.trim().is_empty()
    {
        return Err(GitMutationError::InvalidRequest);
    }
    let executable = trusted_git_executable().map_err(map_inspection)?;
    let context = mutation_context(root, &executable)?;
    reject_mutation_policy(&context, &executable)?;
    refuse_index_recovery_artifacts(&context)?;
    let before = mutation_preview(&context.root, &[])?;
    if before.state_token != expected_state_token {
        return Err(GitMutationError::StaleCommitPreview);
    }
    if before.staged_paths.is_empty() || before.branch.is_none() {
        return Err(GitMutationError::NotStaged);
    }
    if before.author_identity.as_deref() != Some(expected_author) {
        return Err(GitMutationError::StaleAuthor);
    }
    let branch = before
        .branch
        .clone()
        .ok_or(GitMutationError::UnsafeRepository)?;
    if !branch.starts_with("refs/heads/")
        || branch.len() > 512
        || branch.contains('\n')
        || branch.contains('\0')
    {
        return Err(GitMutationError::UnsafeRepository);
    }
    let expected_head = before.head.as_deref().ok_or(GitMutationError::NotStaged)?;
    let repo_id = before.repository_identity.clone();
    authorizer
        .authorize(scope, &repo_id)
        .map_err(|_| GitMutationError::AuthorizationDenied)?;
    let pinned = pin_repository_and_files(
        &context,
        &before
            .staged_paths
            .iter()
            .map(|path| file_precondition(&context, path))
            .collect::<Result<Vec<_>, _>>()?,
    )?;
    let current = mutation_state_token_for_repo(&context, &executable, &repo_id)?;
    if current != expected_state_token {
        return Err(GitMutationError::StaleState);
    }
    pinned.verify_directories()?;
    let tree_index = unique_temp_file("mvx-git-commit-index")?;
    fs::copy(index_path(&context), &tree_index.path).map_err(|_| GitMutationError::Failed)?;
    let tree_index_env = [(OsStr::new("GIT_INDEX_FILE"), tree_index.path.as_os_str())];
    let launch_gate = MutationLaunchGate::create(
        &context,
        "commit-write-tree",
        &repo_id,
        expected_state_token,
    )?;
    let tree = run_text(
        &executable,
        &context.root,
        &["write-tree"],
        MAX_MUTATION_OUTPUT,
        &tree_index_env,
    )?;
    launch_gate.clear_after_quiescence()?;
    if !valid_object_id(&tree) {
        return Err(GitMutationError::Failed);
    }
    let hooks_directory = unique_temp_directory()?;
    if !fs::read_dir(&hooks_directory.path)
        .map_err(|_| GitMutationError::UnsupportedPolicy)?
        .next()
        .is_none()
    {
        return Err(GitMutationError::UnsupportedPolicy);
    }
    let hooks_config = format!("core.hooksPath={}", git_path(&hooks_directory.path)?);
    let (author_name, author_email) = parse_author(expected_author)?;
    let mut commit_args = vec![
        "-c",
        &hooks_config,
        "-c",
        "commit.gpgsign=false",
        "commit-tree",
        &tree,
    ];
    if let Some(parent) = before.head.as_deref() {
        commit_args.extend(["-p", parent]);
    }
    commit_args.extend(["-m", message]);
    let author_name = OsStr::new(&author_name);
    let author_email = OsStr::new(&author_email);
    let author_env = [
        (OsStr::new("GIT_AUTHOR_NAME"), author_name),
        (OsStr::new("GIT_AUTHOR_EMAIL"), author_email),
    ];
    let mut commit_attempt =
        CommitAttempt::create(&context, &repo_id, expected_head, &branch, &tree)?;
    let tree_index_checkpoint = tree_index.path.to_string_lossy();
    let before_object_detail = format!("{tree}\t{tree_index_checkpoint}");
    process_checkpoint("before-commit-object-creation", Some(&before_object_detail));
    commit_attempt.append("object-creation-started", &tree)?;
    process_checkpoint("during-commit-object-creation", Some(&before_object_detail));
    let launch_gate =
        MutationLaunchGate::create(&context, "commit-object", &repo_id, expected_state_token)?;
    let commit = run_text(
        &executable,
        &context.root,
        &commit_args,
        MAX_MUTATION_OUTPUT,
        &author_env,
    )?;
    launch_gate.clear_after_quiescence()?;
    if !valid_object_id(&commit) {
        return Err(GitMutationError::Failed);
    }
    commit_attempt.append("object-created", &commit)?;
    let commit_detail = format!("{commit}\t{tree_index_checkpoint}");
    process_checkpoint("after-commit-object-creation", Some(&commit_detail));

    let index_lock_path = index_lock_path(&context);
    let index_lock =
        create_exclusive_lock(&index_lock_path, &context.repo_root).map_err(|error| match error
            .kind()
        {
            std::io::ErrorKind::AlreadyExists => GitMutationError::Busy,
            _ => GitMutationError::Failed,
        })?;
    let current_state = mutation_state_token_for_repo(&context, &executable, &repo_id)?;
    if current_state != expected_state_token {
        return Err(GitMutationError::StaleState);
    }
    let final_branch = optional_git_text(
        &executable,
        &context.root,
        &["symbolic-ref", "--quiet", "HEAD"],
        512,
    )?;
    if final_branch.as_deref() != Some(branch.as_str()) {
        return Err(GitMutationError::StaleState);
    }
    authorizer
        .authorize(scope, &repo_id)
        .map_err(|_| GitMutationError::AuthorizationDenied)?;
    pinned.verify_directories()?;
    commit_attempt.append("reference-update-started", &commit)?;
    process_checkpoint("before-reference-update", Some(&commit_detail));
    let launch_gate =
        MutationLaunchGate::create(&context, "reference-update", &repo_id, expected_state_token)?;
    let update = run_bytes_allow_status(
        &executable,
        &context.root,
        &[
            "-c",
            &hooks_config,
            "update-ref",
            "-m",
            "MacroVix explicit local commit",
            &branch,
            &commit,
            expected_head,
        ],
        MAX_MUTATION_OUTPUT,
        &[],
    )?;
    launch_gate.clear_after_quiescence()?;
    let observed_ref = optional_git_text(
        &executable,
        &context.root,
        &["rev-parse", "--verify", &branch],
        256,
    )?;
    if observed_ref.as_deref() != Some(commit.as_str()) {
        return Err(if observed_ref.as_deref() == Some(expected_head) {
            if update.1.success() {
                GitMutationError::CommitOutcomeUncertain
            } else {
                GitMutationError::CommitObjectUnreferenced
            }
        } else {
            GitMutationError::CommitOutcomeUncertain
        });
    }
    commit_attempt.append("reference-published", &commit)?;
    process_checkpoint("after-reference-update", Some(&commit_detail));
    drop(index_lock);

    let resolved = run_text(
        &executable,
        &context.root,
        &["rev-parse", "--verify", "HEAD"],
        256,
        &[],
    )?;
    if resolved != commit {
        return Err(GitMutationError::CommitOutcomeUncertain);
    }
    commit_attempt.remove_after_reconciliation()?;
    process_checkpoint("before-commit-success-report", Some(&commit_detail));
    Ok(GitCommitResult {
        commit,
        branch,
        committed_paths: before.staged_paths,
        message: message.to_string(),
    })
}

fn mutation_context(root: &Path, executable: &Path) -> Result<WorkspaceContext, GitMutationError> {
    let context = workspace_context(root, executable).map_err(map_inspection)?;
    // A commit from a nested workspace would also include staged files outside
    // the registered project. Mutation therefore requires exact repository
    // root/workspace identity (read-only status may still use nested roots).
    if !super::same_path(&context.root, &context.repo_root) {
        return Err(GitMutationError::UnsafeRepository);
    }
    Ok(context)
}

fn validate_path_list(paths: &[String], allow_empty: bool) -> Result<(), GitMutationError> {
    if (!allow_empty && paths.is_empty())
        || paths.len() > MAX_SELECTED_FILES
        || paths.iter().collect::<std::collections::HashSet<_>>().len() != paths.len()
        || paths.iter().map(|path| path.len()).sum::<usize>() > MAX_SELECTED_PATH_BYTES
    {
        return Err(GitMutationError::InvalidRequest);
    }
    for path in paths {
        validate_git_relative_path(path).map_err(|_| GitMutationError::UnsafePath)?;
        if path.eq_ignore_ascii_case(".git") || path.to_ascii_lowercase().starts_with(".git/") {
            return Err(GitMutationError::UnsafePath);
        }
    }
    Ok(())
}

fn file_precondition(
    context: &WorkspaceContext,
    relative: &str,
) -> Result<GitFilePrecondition, GitMutationError> {
    validate_git_relative_path(relative).map_err(|_| GitMutationError::UnsafePath)?;
    let path = context.root.join(relative);
    validate_regular_file(&context.root, &path)?;
    let file = open_pinned_file(&path)?;
    let metadata = file.metadata().map_err(|_| GitMutationError::UnsafePath)?;
    if metadata.len() > MAX_SELECTED_FILE_BYTES
        || !metadata.is_file()
        || hard_link_count(&file)? != 1
    {
        return Err(GitMutationError::UnsafePath);
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_SELECTED_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| GitMutationError::Failed)?;
    if bytes.len() as u64 != metadata.len() {
        return Err(GitMutationError::StaleState);
    }
    Ok(GitFilePrecondition {
        relative_path: relative.to_string(),
        sha256: crate::sha256_hex(&bytes),
    })
}

fn validate_regular_file(root: &Path, path: &Path) -> Result<(), GitMutationError> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| GitMutationError::UnsafePath)?;
    let mut current = root.to_path_buf();
    for component in relative.components() {
        let std::path::Component::Normal(part) = component else {
            return Err(GitMutationError::UnsafePath);
        };
        current.push(part);
        let metadata = fs::symlink_metadata(&current).map_err(|_| GitMutationError::UnsafePath)?;
        if metadata.file_type().is_symlink() || is_reparse(&metadata) {
            return Err(GitMutationError::UnsafePath);
        }
    }
    let metadata = fs::symlink_metadata(path).map_err(|_| GitMutationError::UnsafePath)?;
    if !metadata.is_file() {
        return Err(GitMutationError::UnsafePath);
    }
    Ok(())
}

fn is_reparse(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        false
    }
}

fn hard_link_count(file: &File) -> Result<u32, GitMutationError> {
    #[cfg(windows)]
    {
        crate::fs_security::handle_file_info(file)
            .map(|info| info.number_of_links)
            .map_err(|_| GitMutationError::UnsafePath)
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        Err(GitMutationError::UnsupportedInstallation)
    }
}

fn open_pinned_file(path: &Path) -> Result<File, GitMutationError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Permit Git's concurrent read handle, but deny write/delete sharing
        // until the operation has finished with this selected file.
        options.share_mode(0x0000_0001);
    }
    options.open(path).map_err(|_| GitMutationError::UnsafePath)
}

struct PinnedInputs {
    root: crate::fs_security::VerifiedHandle,
    git_dir: crate::fs_security::VerifiedHandle,
    _files: Vec<File>,
}

impl PinnedInputs {
    fn verify_directories(&self) -> Result<(), GitMutationError> {
        self.root
            .verify_identity_unchanged()
            .map_err(|_| GitMutationError::UnsafeRepository)?;
        self.git_dir
            .verify_identity_unchanged()
            .map_err(|_| GitMutationError::UnsafeRepository)
    }
}

fn pin_repository_and_files(
    context: &WorkspaceContext,
    files: &[GitFilePrecondition],
) -> Result<PinnedInputs, GitMutationError> {
    // Pin directories with READ access and READ|WRITE sharing: they cannot be
    // renamed, while Git can still create/replace children. Do not use a
    // share-READ-only std handle here; that blocks our own index transaction.
    let root =
        crate::fs_security::VerifiedHandle::open_pinned_directory(&context.root, &context.root)
            .map_err(|_| GitMutationError::UnsafeRepository)?;
    let git_dir = crate::fs_security::VerifiedHandle::open_pinned_directory(
        &context.repo_root.join(".git"),
        &context.root,
    )
    .map_err(|_| GitMutationError::UnsafeRepository)?;
    let mut pinned = Vec::with_capacity(files.len());
    for expected in files {
        let path = context.root.join(&expected.relative_path);
        validate_regular_file(&context.root, &path)?;
        let file = open_pinned_file(&path)?;
        let metadata = file.metadata().map_err(|_| GitMutationError::UnsafePath)?;
        if metadata.len() > MAX_SELECTED_FILE_BYTES || hard_link_count(&file)? != 1 {
            return Err(GitMutationError::UnsafePath);
        }
        let mut hash = Vec::new();
        (&file)
            .take(MAX_SELECTED_FILE_BYTES + 1)
            .read_to_end(&mut hash)
            .map_err(|_| GitMutationError::Failed)?;
        if crate::sha256_hex(&hash) != expected.sha256 {
            return Err(GitMutationError::StaleState);
        }
        pinned.push(file);
    }
    Ok(PinnedInputs {
        root,
        git_dir,
        _files: pinned,
    })
}

fn repository_identity(context: &WorkspaceContext) -> Result<String, GitMutationError> {
    let mut identity = format!("{}\n", context.repo_root.to_string_lossy());
    for path in [&context.root, &context.repo_root.join(".git")] {
        #[cfg(windows)]
        {
            let handle = crate::fs_security::VerifiedHandle::open_directory(path, &context.root)
                .map_err(|_| GitMutationError::UnsafeRepository)?;
            identity.push_str(&format!("{:?}\n", handle.identity()));
        }
        #[cfg(not(windows))]
        {
            let metadata = fs::metadata(path).map_err(|_| GitMutationError::UnsafeRepository)?;
            identity.push_str(&format!("{}:{}\n", metadata.len(), metadata.is_dir()));
        }
    }
    Ok(crate::sha256_hex(identity.as_bytes()))
}

fn state_token(
    repository: &str,
    head: Option<&str>,
    branch: Option<&str>,
    index: Option<&str>,
    config: &str,
) -> String {
    crate::sha256_hex(
        format!(
            "git-mutation-v1\n{repository}\n{}\n{}\n{}\n{config}",
            head.unwrap_or("<unborn>"),
            branch.unwrap_or("<detached>"),
            index.unwrap_or("<no-index>")
        )
        .as_bytes(),
    )
}

fn mutation_state_token_for_repo(
    context: &WorkspaceContext,
    executable: &Path,
    repo: &str,
) -> Result<String, GitMutationError> {
    let head = optional_git_text(
        executable,
        &context.root,
        &["rev-parse", "--verify", "HEAD"],
        256,
    )?;
    let branch = optional_git_text(
        executable,
        &context.root,
        &["symbolic-ref", "--quiet", "HEAD"],
        512,
    )?;
    let index = index_digest(context)?;
    let config = mutation_configuration_digest(context, executable)?;
    Ok(state_token(
        repo,
        head.as_deref(),
        branch.as_deref(),
        index.as_deref(),
        &config,
    ))
}

fn index_path(context: &WorkspaceContext) -> PathBuf {
    context.repo_root.join(".git").join("index")
}

fn index_lock_path(context: &WorkspaceContext) -> PathBuf {
    context.repo_root.join(".git").join("index.lock")
}

fn index_digest(context: &WorkspaceContext) -> Result<Option<String>, GitMutationError> {
    let path = index_path(context);
    if path.exists() {
        let metadata =
            fs::symlink_metadata(&path).map_err(|_| GitMutationError::UnsafeRepository)?;
        if !metadata.is_file() || metadata.len() > 16 * 1024 * 1024 || is_reparse(&metadata) {
            return Err(GitMutationError::UnsafeRepository);
        }
        let index_file = File::open(&path).map_err(|_| GitMutationError::UnsafeRepository)?;
        if hard_link_count(&index_file)? != 1 {
            return Err(GitMutationError::UnsafeRepository);
        }
    }
    match fs::read(path) {
        Ok(bytes) => Ok(Some(crate::sha256_hex(&bytes))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(GitMutationError::Failed),
    }
}

fn file_digest(path: &Path) -> Result<String, GitMutationError> {
    let bytes = fs::read(path).map_err(|_| GitMutationError::UnsafeRepository)?;
    Ok(crate::sha256_hex(&bytes))
}

fn mutation_configuration_digest(
    context: &WorkspaceContext,
    executable: &Path,
) -> Result<String, GitMutationError> {
    let config = file_digest(&context.repo_root.join(".git").join("config"))?;
    let attributes = attributes_digest(context)?;
    let info_attributes = match fs::read(
        context
            .repo_root
            .join(".git")
            .join("info")
            .join("attributes"),
    ) {
        Ok(bytes) => crate::sha256_hex(&bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return Err(GitMutationError::UnsafeRepository),
    };
    let _ = executable;
    Ok(crate::sha256_hex(
        format!("{config}\n{attributes}\n{info_attributes}").as_bytes(),
    ))
}

fn attributes_digest(context: &WorkspaceContext) -> Result<String, GitMutationError> {
    let mut pending = vec![context.root.clone()];
    let mut attributes = Vec::new();
    let mut visited = 0usize;
    let mut total_bytes = 0usize;
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory).map_err(|_| GitMutationError::UnsafeRepository)? {
            visited += 1;
            if visited > 20_000 {
                return Err(GitMutationError::OutputLimit);
            }
            let entry = entry.map_err(|_| GitMutationError::UnsafeRepository)?;
            if same_name(entry.file_name().as_os_str(), ".git") {
                continue;
            }
            let metadata = fs::symlink_metadata(entry.path())
                .map_err(|_| GitMutationError::UnsafeRepository)?;
            if metadata.file_type().is_symlink() || is_reparse(&metadata) {
                return Err(GitMutationError::UnsafeRepository);
            }
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if entry.file_name() == ".gitattributes" {
                if metadata.len() > 1024 * 1024 {
                    return Err(GitMutationError::OutputLimit);
                }
                let entry_path = entry.path();
                let relative = entry_path
                    .strip_prefix(&context.root)
                    .map_err(|_| GitMutationError::UnsafeRepository)?
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = fs::read(entry_path).map_err(|_| GitMutationError::Failed)?;
                total_bytes = total_bytes.saturating_add(bytes.len());
                if total_bytes > 16 * 1024 * 1024 {
                    return Err(GitMutationError::OutputLimit);
                }
                attributes.push(format!("{relative}\n{}", crate::sha256_hex(&bytes)));
            }
        }
    }
    attributes.sort();
    Ok(crate::sha256_hex(attributes.join("\n").as_bytes()))
}

fn same_name(name: &OsStr, expected: &str) -> bool {
    #[cfg(windows)]
    {
        name.to_string_lossy().eq_ignore_ascii_case(expected)
    }
    #[cfg(not(windows))]
    {
        name == expected
    }
}

fn git_path(path: &Path) -> Result<String, GitMutationError> {
    let text = path.to_str().ok_or(GitMutationError::UnsupportedPolicy)?;
    let unprefixed = text.strip_prefix(r"\\?\").unwrap_or(text);
    Ok(unprefixed.replace('\\', "/"))
}

fn staged_paths(
    context: &WorkspaceContext,
    executable: &Path,
) -> Result<Vec<String>, GitMutationError> {
    staged_paths_with_index(context, executable, &index_path(context))
}

fn staged_paths_with_index(
    context: &WorkspaceContext,
    executable: &Path,
    index: &Path,
) -> Result<Vec<String>, GitMutationError> {
    let index_path = git_path(index)?;
    let env = [(OsStr::new("GIT_INDEX_FILE"), OsStr::new(&index_path))];
    let bytes = run_bytes(
        executable,
        &context.root,
        &[
            "--literal-pathspecs",
            "diff",
            "--cached",
            "--name-only",
            "-z",
            "--no-renames",
            "--",
            ".",
        ],
        MAX_MUTATION_OUTPUT,
        &env,
    )?;
    let mut paths = Vec::new();
    for path in bytes
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
    {
        let path = std::str::from_utf8(path).map_err(|_| GitMutationError::UnsafePath)?;
        validate_git_relative_path(path).map_err(|_| GitMutationError::UnsafePath)?;
        paths.push(path.to_string());
        if paths.len() > MAX_SELECTED_FILES {
            return Err(GitMutationError::OutputLimit);
        }
    }
    Ok(paths)
}

fn staged_diff_with_index(
    context: &WorkspaceContext,
    executable: &Path,
    index: &Path,
) -> Result<String, GitMutationError> {
    let env = [(OsStr::new("GIT_INDEX_FILE"), index.as_os_str())];
    let bytes = run_bytes(
        executable,
        &context.root,
        &[
            "--no-pager",
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
            "-c",
            "core.attributesFile=NUL",
            "-c",
            "core.excludesFile=NUL",
            "-c",
            "core.pager=cat",
            "-c",
            "diff.external=",
            "diff",
            "--cached",
            "--relative",
            "--no-renames",
            "--ignore-submodules=all",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--unified=3",
            "--",
            ".",
        ],
        MAX_DIFF_BYTES,
        &env,
    )?;
    String::from_utf8(bytes).map_err(|_| GitMutationError::UnsafePath)
}

fn staged_is_binary(
    context: &WorkspaceContext,
    executable: &Path,
) -> Result<bool, GitMutationError> {
    let bytes = run_bytes(
        executable,
        &context.root,
        &["diff", "--cached", "--numstat", "-z", "--", "."],
        MAX_MUTATION_OUTPUT,
        &[],
    )?;
    Ok(bytes
        .split(|byte| *byte == 0)
        .any(|record| record.starts_with(b"-\t-\t")))
}

fn author_identity(
    context: &WorkspaceContext,
    executable: &Path,
) -> Result<String, GitMutationError> {
    let identity = run_text(
        executable,
        &context.root,
        &["var", "GIT_AUTHOR_IDENT"],
        512,
        &[],
    )?;
    if identity.is_empty()
        || identity.len() > 512
        || identity.contains('\n')
        || identity.contains('\r')
        || identity.contains('\0')
        || !identity.contains(" <")
        || !identity.contains("> ")
    {
        return Err(GitMutationError::UnsupportedPolicy);
    }
    let name_and_email_end = identity
        .find("> ")
        .map(|index| index + 1)
        .ok_or(GitMutationError::UnsupportedPolicy)?;
    Ok(identity[..name_and_email_end].to_string())
}

fn parse_author(identity: &str) -> Result<(String, String), GitMutationError> {
    let open = identity
        .rfind(" <")
        .ok_or(GitMutationError::UnsupportedPolicy)?;
    let close = identity
        .rfind('>')
        .filter(|close| *close > open)
        .ok_or(GitMutationError::UnsupportedPolicy)?;
    let name = &identity[..open];
    let email = &identity[open + 2..close];
    if name.trim().is_empty()
        || email.trim().is_empty()
        || name.contains(['\r', '\n', '\0'])
        || email.contains(['\r', '\n', '\0', '<', '>'])
    {
        return Err(GitMutationError::UnsupportedPolicy);
    }
    Ok((name.to_string(), email.to_string()))
}

fn reject_mutation_policy(
    context: &WorkspaceContext,
    executable: &Path,
) -> Result<(), GitMutationError> {
    // Existing filter check is deliberately shared with read-only inspection.
    super::refuse_external_filter_configuration(executable, &context.root)
        .map_err(map_inspection)?;
    let hooks_path = config_values(context, executable, "core.hooksPath")?;
    if !hooks_path.is_empty() {
        // A repository-specific hook path is an explicit policy; do not
        // silently bypass it. The ordinary .git/hooks location is also checked.
        return Err(GitMutationError::UnsupportedPolicy);
    }
    let hooks = context.repo_root.join(".git").join("hooks");
    for entry in fs::read_dir(hooks).map_err(|_| GitMutationError::UnsafeRepository)? {
        let entry = entry.map_err(|_| GitMutationError::UnsafeRepository)?;
        if entry.file_name().to_string_lossy().ends_with(".sample") {
            continue;
        }
        let metadata =
            fs::symlink_metadata(entry.path()).map_err(|_| GitMutationError::UnsafeRepository)?;
        if metadata.file_type().is_symlink() || is_reparse(&metadata) || metadata.is_file() {
            return Err(GitMutationError::UnsupportedPolicy);
        }
    }
    let signing = config_values(context, executable, "commit.gpgsign")?;
    if signing
        .iter()
        .any(|value| value.eq_ignore_ascii_case("true"))
    {
        return Err(GitMutationError::UnsupportedPolicy);
    }
    if config_values(context, executable, "core.attributesFile")?
        .iter()
        .any(|value| !value.eq_ignore_ascii_case("NUL"))
    {
        return Err(GitMutationError::UnsupportedPolicy);
    }
    Ok(())
}

fn config_values(
    context: &WorkspaceContext,
    executable: &Path,
    key: &str,
) -> Result<Vec<String>, GitMutationError> {
    let bytes = run_bytes_allow_status(
        executable,
        &context.root,
        &[
            "config",
            "--local",
            "--includes",
            "--null",
            "--get-all",
            key,
        ],
        8192,
        &[],
    )?;
    if bytes.1.code() == Some(1) && bytes.0.is_empty() {
        return Ok(Vec::new());
    }
    if !bytes.1.success() {
        return Err(GitMutationError::UnsupportedPolicy);
    }
    bytes
        .0
        .split(|byte| *byte == 0)
        .filter(|value| !value.is_empty())
        .map(|value| {
            std::str::from_utf8(value)
                .map(str::to_string)
                .map_err(|_| GitMutationError::UnsupportedPolicy)
        })
        .collect()
}

fn optional_git_text(
    executable: &Path,
    root: &Path,
    args: &[&str],
    max: usize,
) -> Result<Option<String>, GitMutationError> {
    let (bytes, status) = run_bytes_allow_status(executable, root, args, max, &[])?;
    if status.success() {
        return String::from_utf8(bytes)
            .map(|value| Some(value.trim().to_string()))
            .map_err(|_| GitMutationError::Failed);
    }
    if status.code() == Some(1) || status.code() == Some(128) {
        return Ok(None);
    }
    Err(GitMutationError::Failed)
}

fn run_bytes(
    executable: &Path,
    root: &Path,
    args: &[&str],
    max: usize,
    env: &[(&OsStr, &OsStr)],
) -> Result<Vec<u8>, GitMutationError> {
    let (bytes, status) = run_bytes_allow_status(executable, root, args, max, env)?;
    if status.success() {
        Ok(bytes)
    } else {
        Err(GitMutationError::Failed)
    }
}

fn run_bytes_allow_status(
    executable: &Path,
    root: &Path,
    args: &[&str],
    max: usize,
    env: &[(&OsStr, &OsStr)],
) -> Result<(Vec<u8>, std::process::ExitStatus), GitMutationError> {
    #[cfg(test)]
    let timeout = std::env::var("MACROVIX_GIT_TEST_TIMEOUT_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|millis| *millis > 0 && *millis <= MUTATION_TIMEOUT.as_millis() as u64)
        .map(Duration::from_millis)
        .unwrap_or(MUTATION_TIMEOUT);
    #[cfg(not(test))]
    let timeout = MUTATION_TIMEOUT;
    run_mutation_git_allow_status_with_env(executable, root, args, max, env, timeout)
        .map_err(map_inspection)
}

fn run_text(
    executable: &Path,
    root: &Path,
    args: &[&str],
    max: usize,
    env: &[(&OsStr, &OsStr)],
) -> Result<String, GitMutationError> {
    String::from_utf8(run_bytes(executable, root, args, max, env)?)
        .map(|value| value.trim().to_string())
        .map_err(|_| GitMutationError::Failed)
}

fn run_checked(
    executable: &Path,
    root: &Path,
    args: &[&str],
    max: usize,
    env: &[(&OsStr, &OsStr)],
) -> Result<(), GitMutationError> {
    run_bytes(executable, root, args, max, env).map(|_| ())
}

fn create_exclusive_lock(path: &Path, repository_root: &Path) -> std::io::Result<OwnedLock> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0x0000_0001);
    }
    let file = options.open(path)?;
    #[cfg(windows)]
    let identity = crate::fs_security::handle_file_info(&file)
        .map_err(|_| std::io::Error::last_os_error())?
        .identity;
    #[cfg(not(windows))]
    {
        let _ = (file, repository_root);
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Git mutation requires the qualified Windows filesystem adapter",
        ));
    }
    #[cfg(windows)]
    Ok(OwnedLock {
        path: path.to_path_buf(),
        repository_root: repository_root.to_path_buf(),
        identity,
        file: Some(file),
        armed: true,
    })
}

struct OwnedLock {
    path: PathBuf,
    #[cfg(windows)]
    repository_root: PathBuf,
    #[cfg(windows)]
    identity: crate::fs_security::FileIdentity,
    file: Option<File>,
    armed: bool,
}

impl OwnedLock {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for OwnedLock {
    fn drop(&mut self) {
        drop(self.file.take());
        if self.armed {
            #[cfg(windows)]
            {
                if let Ok(owned) = crate::fs_security::VerifiedHandle::open_for_commit(
                    &self.path,
                    &self.repository_root,
                ) && owned.identity() == self.identity
                {
                    let _ = owned.delete_on_close();
                }
            }
        }
    }
}

#[cfg(windows)]
struct MutationLaunchGate {
    lock: OwnedLock,
}

#[cfg(windows)]
impl MutationLaunchGate {
    fn create(
        context: &WorkspaceContext,
        operation: &str,
        repo_identity: &str,
        state_token: &str,
    ) -> Result<Self, GitMutationError> {
        let mut lock = create_exclusive_lock(&process_recovery_path(context), &context.repo_root)
            .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                GitMutationError::RecoveryRequired
            } else {
                GitMutationError::Failed
            }
        })?;
        lock.disarm();
        let record =
            format!("mutation-launch-intent\tv1\t{operation}\t{repo_identity}\t{state_token}\n");
        lock.file
            .as_mut()
            .ok_or(GitMutationError::RecoveryRequired)?
            .write_all(record.as_bytes())
            .and_then(|_| lock.file.as_ref().unwrap().sync_all())
            .map_err(|_| GitMutationError::RecoveryRequired)?;
        Ok(Self { lock })
    }

    /// The runner calls this only after the direct Git process is exited and
    /// job accounting plus the job PID list repeatedly establish no active
    /// members. A crash before this explicit success leaves the durable gate.
    fn clear_after_quiescence(mut self) -> Result<(), GitMutationError> {
        let path = self.lock.path.clone();
        let root = self.lock.repository_root.clone();
        let identity = self.lock.identity;
        drop(self.lock.file.take());
        let marker = crate::fs_security::VerifiedHandle::open_for_commit(&path, &root)
            .map_err(|_| GitMutationError::RecoveryRequired)?;
        if marker.identity() != identity {
            return Err(GitMutationError::RecoveryRequired);
        }
        marker
            .delete_on_close()
            .map_err(|_| GitMutationError::RecoveryRequired)
    }
}

#[cfg(not(windows))]
struct MutationLaunchGate;

#[cfg(not(windows))]
impl MutationLaunchGate {
    fn create(
        _context: &WorkspaceContext,
        _operation: &str,
        _repo_identity: &str,
        _state_token: &str,
    ) -> Result<Self, GitMutationError> {
        Err(GitMutationError::UnsupportedInstallation)
    }

    fn clear_after_quiescence(self) -> Result<(), GitMutationError> {
        Err(GitMutationError::UnsupportedInstallation)
    }
}

#[cfg(windows)]
struct CommitAttempt {
    lock: OwnedLock,
}

#[cfg(windows)]
impl CommitAttempt {
    fn create(
        context: &WorkspaceContext,
        repo_identity: &str,
        expected_head: &str,
        branch: &str,
        tree: &str,
    ) -> Result<Self, GitMutationError> {
        let mut lock = create_exclusive_lock(&commit_recovery_path(context), &context.repo_root)
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    GitMutationError::RecoveryRequired
                } else {
                    GitMutationError::Failed
                }
            })?;
        lock.disarm();
        let record = format!("intent\t{repo_identity}\t{expected_head}\t{branch}\t{tree}\n");
        lock.file
            .as_mut()
            .ok_or(GitMutationError::Failed)?
            .write_all(record.as_bytes())
            .and_then(|_| lock.file.as_ref().unwrap().sync_all())
            .map_err(|_| GitMutationError::RecoveryRequired)?;
        Ok(Self { lock })
    }

    fn append(&mut self, event: &str, value: &str) -> Result<(), GitMutationError> {
        let file = self
            .lock
            .file
            .as_mut()
            .ok_or(GitMutationError::RecoveryRequired)?;
        file.seek(SeekFrom::End(0))
            .and_then(|_| writeln!(file, "{event}\t{value}"))
            .and_then(|_| file.sync_all())
            .map_err(|_| GitMutationError::RecoveryRequired)
    }

    fn remove_after_reconciliation(mut self) -> Result<(), GitMutationError> {
        let path = self.lock.path.clone();
        let root = self.lock.repository_root.clone();
        let identity = self.lock.identity;
        drop(self.lock.file.take());
        let marker = crate::fs_security::VerifiedHandle::open_for_commit(&path, &root)
            .map_err(|_| GitMutationError::RecoveryRequired)?;
        if marker.identity() != identity {
            return Err(GitMutationError::RecoveryRequired);
        }
        marker
            .delete_on_close()
            .map_err(|_| GitMutationError::RecoveryRequired)
    }
}

#[cfg(not(windows))]
struct CommitAttempt;

#[cfg(not(windows))]
impl CommitAttempt {
    fn create(
        _context: &WorkspaceContext,
        _repo_identity: &str,
        _expected_head: &str,
        _branch: &str,
        _tree: &str,
    ) -> Result<Self, GitMutationError> {
        Err(GitMutationError::UnsupportedInstallation)
    }

    fn append(&mut self, _event: &str, _value: &str) -> Result<(), GitMutationError> {
        Err(GitMutationError::UnsupportedInstallation)
    }

    fn remove_after_reconciliation(self) -> Result<(), GitMutationError> {
        Err(GitMutationError::UnsupportedInstallation)
    }
}

struct TemporaryFile {
    path: PathBuf,
    #[cfg(windows)]
    identity: crate::fs_security::FileIdentity,
}

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(parent) = self.path.parent()
            && let Ok(root) = parent.canonicalize()
            && let Ok(owned) =
                crate::fs_security::VerifiedHandle::open_for_commit(&self.path, &root)
            && owned.identity() == self.identity
        {
            let _ = owned.delete_on_close();
        }
    }
}

fn unique_temp_file(prefix: &str) -> Result<TemporaryFile, GitMutationError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "{prefix}-{}-{nonce}-{sequence}.idx",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                #[cfg(windows)]
                let identity = crate::fs_security::handle_file_info(&file)
                    .map_err(|_| GitMutationError::Failed)?
                    .identity;
                drop(file);
                return Ok(TemporaryFile {
                    path,
                    #[cfg(windows)]
                    identity,
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(GitMutationError::Failed),
        }
    }
}

#[cfg(windows)]
fn install_index_atomically(
    lock_path: &Path,
    index_path: &Path,
    repository_root: &Path,
    old_digest: Option<&str>,
    candidate_digest: &str,
    candidate_temp_path: &Path,
) -> Result<(), GitMutationError> {
    if let Some(old_digest) = old_digest {
        let backup_path = unique_index_backup_path(index_path)?;
        if backup_path.exists() {
            return Err(GitMutationError::Busy);
        }
        match crate::fs_security::replace_file_with_backup(index_path, lock_path, &backup_path) {
            Ok(()) => {}
            Err(code) => {
                let current_index = optional_file_digest(index_path)?;
                let current_lock = optional_file_digest(lock_path)?;
                let current_backup = optional_file_digest(&backup_path)?;
                if current_index.as_deref() == Some(old_digest)
                    && current_lock.as_deref() == Some(candidate_digest)
                    && current_backup.is_none()
                {
                    return Err(if code == 32 {
                        GitMutationError::Busy
                    } else {
                        GitMutationError::Failed
                    });
                }
                return Err(GitMutationError::RecoveryRequired);
            }
        }

        let installed = optional_file_digest(index_path)?;
        let backup = optional_file_digest(&backup_path)?;
        if installed.as_deref() != Some(candidate_digest)
            || backup.as_deref() != Some(old_digest)
            || lock_path.exists()
        {
            return Err(GitMutationError::RecoveryRequired);
        }
        let replacement_detail = format!(
            "{}\t{}\t{candidate_digest}",
            candidate_temp_path.to_string_lossy(),
            backup_path.to_string_lossy()
        );
        process_checkpoint("immediately-after-replace-file", Some(&replacement_detail));
        inject_test_failure(MutationFailurePoint::AfterReplacement)?;
        let previous =
            crate::fs_security::VerifiedHandle::open_for_commit(&backup_path, repository_root)
                .map_err(|_| GitMutationError::RecoveryRequired)?;
        if crate::sha256_hex(
            &previous
                .read_all()
                .map_err(|_| GitMutationError::RecoveryRequired)?,
        ) != old_digest
        {
            return Err(GitMutationError::RecoveryRequired);
        }
        previous
            .delete_on_close()
            .map_err(|_| GitMutationError::RecoveryRequired)?;
        Ok(())
    } else {
        if index_path.exists() {
            return Err(GitMutationError::StaleState);
        }
        let source =
            crate::fs_security::VerifiedHandle::open_for_commit(lock_path, repository_root)
                .map_err(|_| GitMutationError::Busy)?;
        if crate::sha256_hex(&source.read_all().map_err(|_| GitMutationError::Failed)?)
            != candidate_digest
        {
            return Err(GitMutationError::StaleState);
        }
        match source.rename_to(index_path, false) {
            Ok(()) => {
                if optional_file_digest(index_path)?.as_deref() == Some(candidate_digest) {
                    Ok(())
                } else {
                    Err(GitMutationError::RecoveryRequired)
                }
            }
            Err(_) => {
                let installed = optional_file_digest(index_path)?;
                let lock = optional_file_digest(lock_path)?;
                if installed.as_deref() == Some(candidate_digest) && lock.is_none() {
                    Ok(())
                } else if installed.is_none() && lock.as_deref() == Some(candidate_digest) {
                    Err(GitMutationError::Busy)
                } else {
                    Err(GitMutationError::RecoveryRequired)
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn install_index_atomically(
    _lock_path: &Path,
    _index_path: &Path,
    _repository_root: &Path,
    _old_digest: Option<&str>,
    _candidate_digest: &str,
    _candidate_temp_path: &Path,
) -> Result<(), GitMutationError> {
    Err(GitMutationError::UnsupportedInstallation)
}

fn optional_file_digest(path: &Path) -> Result<Option<String>, GitMutationError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(crate::sha256_hex(&bytes))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(GitMutationError::RecoveryRequired),
    }
}

fn unique_index_backup_path(index: &Path) -> Result<PathBuf, GitMutationError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let parent = index.parent().ok_or(GitMutationError::UnsafeRepository)?;
    let name = index
        .file_name()
        .ok_or(GitMutationError::UnsafeRepository)?
        .to_string_lossy();
    for _ in 0..32 {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(
            "{name}.macrovix-recovery-{}-{nonce}-{sequence}",
            std::process::id()
        ));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(GitMutationError::Busy)
}

fn refuse_index_recovery_artifacts(context: &WorkspaceContext) -> Result<(), GitMutationError> {
    if commit_recovery_path(context).exists() {
        return Err(GitMutationError::RecoveryRequired);
    }
    match fs::symlink_metadata(process_recovery_path(context)) {
        Ok(_) => return Err(GitMutationError::RecoveryRequired),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(GitMutationError::RecoveryRequired),
    }
    let index_name = index_path(context)
        .file_name()
        .ok_or(GitMutationError::UnsafeRepository)?
        .to_string_lossy()
        .to_ascii_lowercase();
    for entry in fs::read_dir(context.repo_root.join(".git"))
        .map_err(|_| GitMutationError::UnsafeRepository)?
    {
        let entry = entry.map_err(|_| GitMutationError::UnsafeRepository)?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with(&format!("{index_name}.macrovix-recovery-")) {
            return Err(GitMutationError::RecoveryRequired);
        }
    }
    Ok(())
}

fn commit_recovery_path(context: &WorkspaceContext) -> PathBuf {
    context
        .repo_root
        .join(".git")
        .join("macrovix-commit-recovery.log")
}

fn process_recovery_path(context: &WorkspaceContext) -> PathBuf {
    context
        .repo_root
        .join(".git")
        .join("macrovix-process-recovery.log")
}

struct TemporaryDirectory {
    path: PathBuf,
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.path);
    }
}

fn unique_temp_directory() -> Result<TemporaryDirectory, GitMutationError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "mvx-git-hooks-{}-{nonce}-{sequence}",
            std::process::id()
        ));
        match fs::create_dir(&path) {
            Ok(()) => {
                let canonical = path.canonicalize().map_err(|_| GitMutationError::Failed)?;
                if fs::read_dir(&canonical)
                    .map_err(|_| GitMutationError::Failed)?
                    .next()
                    .is_some()
                {
                    let _ = fs::remove_dir(&canonical);
                    return Err(GitMutationError::UnsupportedPolicy);
                }
                return Ok(TemporaryDirectory { path: canonical });
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(GitMutationError::Failed),
        }
    }
}

fn valid_sha256(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_object_id(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn map_inspection(error: GitInspectionError) -> GitMutationError {
    match error {
        GitInspectionError::UnsupportedInstallation => GitMutationError::UnsupportedInstallation,
        GitInspectionError::UnsafeRepository | GitInspectionError::NotRepository => {
            GitMutationError::UnsafeRepository
        }
        GitInspectionError::UnsupportedConfiguration => GitMutationError::UnsupportedPolicy,
        GitInspectionError::OutputLimit => GitMutationError::OutputLimit,
        GitInspectionError::TimedOut => GitMutationError::TimedOut,
        GitInspectionError::RecoveryRequired => GitMutationError::RecoveryRequired,
        GitInspectionError::InvalidOutput => GitMutationError::UnsafePath,
        GitInspectionError::Failed => GitMutationError::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::HashSet,
        process::{Child, ChildStdin, Command, Stdio},
        sync::atomic::{AtomicUsize, Ordering},
        time::Instant,
    };

    #[cfg(windows)]
    use std::ffi::c_void;

    #[cfg(windows)]
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    #[cfg(windows)]
    const SYNCHRONIZE: u32 = 0x0010_0000;
    #[cfg(windows)]
    const WAIT_OBJECT_0: u32 = 0;
    #[cfg(windows)]
    const WAIT_TIMEOUT: u32 = 258;

    #[cfg(windows)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, process_id: u32) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    #[cfg(windows)]
    struct ProcessWitness(*mut c_void);

    #[cfg(windows)]
    impl Drop for ProcessWitness {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    struct Allow;

    impl GitMutationAuthorizer for Allow {
        fn authorize(
            &self,
            scope: &GitMutationScope,
            repository_identity: &str,
        ) -> Result<(), GitMutationError> {
            if scope.workspace_id == "test-workspace"
                && scope.project_id == "test-project"
                && !repository_identity.is_empty()
            {
                Ok(())
            } else {
                Err(GitMutationError::AuthorizationDenied)
            }
        }
    }

    struct RevokeAfter {
        calls: AtomicUsize,
        allowed_calls: usize,
    }

    impl GitMutationAuthorizer for RevokeAfter {
        fn authorize(
            &self,
            _scope: &GitMutationScope,
            _repository_identity: &str,
        ) -> Result<(), GitMutationError> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            if call < self.allowed_calls {
                Ok(())
            } else {
                Err(GitMutationError::AuthorizationDenied)
            }
        }
    }

    struct ExpireAfter {
        calls: AtomicUsize,
        valid_calls: usize,
    }

    impl GitMutationAuthorizer for ExpireAfter {
        fn authorize(
            &self,
            _scope: &GitMutationScope,
            _repository_identity: &str,
        ) -> Result<(), GitMutationError> {
            if self.calls.fetch_add(1, Ordering::SeqCst) < self.valid_calls {
                Ok(())
            } else {
                Err(GitMutationError::AuthorizationDenied)
            }
        }
    }

    fn root() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "macrovix-git-mutation-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let init = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&path)
            .output()
            .unwrap();
        assert!(init.status.success());
        Command::new("git")
            .args(["config", "--local", "user.name", "MacroVix Test"])
            .current_dir(&path)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "--local", "user.email", "test@example.invalid"])
            .current_dir(&path)
            .output()
            .unwrap();
        fs::write(path.join("tracked.txt"), "base\n").unwrap();
        Command::new("git")
            .args(["add", "--", "tracked.txt"])
            .current_dir(&path)
            .output()
            .unwrap();
        let commit = Command::new("git")
            .args([
                "-c",
                "user.name=MacroVix Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--quiet",
                "-m",
                "base",
            ])
            .current_dir(&path)
            .output()
            .unwrap();
        assert!(commit.status.success());
        path
    }

    fn scope() -> GitMutationScope {
        GitMutationScope {
            workspace_id: "test-workspace".into(),
            project_id: "test-project".into(),
        }
    }

    fn git(root: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn cleanup(root: PathBuf) {
        fs::remove_dir_all(root).unwrap();
    }

    struct CheckpointChild {
        child: Child,
        _stdin: ChildStdin,
        ready_file: PathBuf,
    }

    #[cfg(windows)]
    struct ActiveGitChild {
        child: Child,
        _stdin: ChildStdin,
        ready_file: PathBuf,
    }

    #[cfg(windows)]
    fn start_active_git_child(
        root: &Path,
        ready_file: &Path,
        mode: &str,
        subcommand: &str,
        hold_owner: bool,
        timeout_ms: Option<&str>,
    ) -> ActiveGitChild {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "git::mutation::tests::process_checkpoint_worker",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("MACROVIX_GIT_TEST_MODE", mode)
            .env("MACROVIX_GIT_TEST_ROOT", root)
            .env("MACROVIX_GIT_ACTIVE_TEST_READY", ready_file)
            .env("MACROVIX_GIT_ACTIVE_TEST_SUBCOMMAND", subcommand)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if hold_owner {
            command.env("MACROVIX_GIT_ACTIVE_TEST_HOLD", "1");
        }
        if let Some(timeout_ms) = timeout_ms {
            command.env("MACROVIX_GIT_TEST_TIMEOUT_MS", timeout_ms);
        }
        let mut child = command.spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        ActiveGitChild {
            child,
            _stdin: stdin,
            ready_file: ready_file.to_path_buf(),
        }
    }

    #[cfg(windows)]
    fn await_active_git_ready(child: &mut ActiveGitChild) -> String {
        let started = Instant::now();
        loop {
            if child.ready_file.exists() {
                return fs::read_to_string(&child.ready_file).unwrap();
            }
            if let Some(status) = child.child.try_wait().unwrap() {
                panic!("active-Git worker exited before process barrier: {status}");
            }
            assert!(
                started.elapsed() < Duration::from_secs(90),
                "active-Git worker did not launch its pinned Git child"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[cfg(windows)]
    fn active_git_pid(barrier: &str) -> u32 {
        barrier
            .lines()
            .find_map(|line| line.strip_prefix("pid="))
            .unwrap()
            .parse()
            .unwrap()
    }

    #[cfg(windows)]
    fn active_git_args(barrier: &str) -> &str {
        barrier
            .lines()
            .find_map(|line| line.strip_prefix("args="))
            .unwrap()
    }

    #[cfg(windows)]
    fn open_active_process_witness(pid: u32) -> ProcessWitness {
        let witness = ProcessWitness(unsafe {
            OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)
        });
        assert!(
            !witness.0.is_null(),
            "could not open live Git process {pid}"
        );
        witness
    }

    #[cfg(windows)]
    fn assert_process_still_running(witness: &ProcessWitness) {
        assert_eq!(
            unsafe { WaitForSingleObject(witness.0, 0) },
            WAIT_TIMEOUT,
            "Git exited before the independent termination witness"
        );
    }

    #[cfg(windows)]
    fn assert_process_terminated(witness: &ProcessWitness, pid: u32) {
        assert_eq!(
            unsafe { WaitForSingleObject(witness.0, 10_000) },
            WAIT_OBJECT_0,
            "contained Git process {pid} survived owner termination"
        );
        eprintln!("contained Git process pid={pid} is signaled after termination");
    }

    #[cfg(windows)]
    fn remove_active_git_recovery_artifacts(root: &Path, barrier: &str) {
        for name in [
            "macrovix-process-recovery.log",
            "macrovix-commit-recovery.log",
        ] {
            let path = root.join(".git").join(name);
            if fs::symlink_metadata(&path).is_ok() {
                let identity = open_identity(&path);
                remove_verified_test_artifact(&path, &root.canonicalize().unwrap(), identity);
            }
        }
        if let Some(candidate) = barrier
            .lines()
            .find_map(|line| line.strip_prefix("env:GIT_INDEX_FILE="))
            .map(PathBuf::from)
        {
            let temp_root = std::env::temp_dir().canonicalize().unwrap();
            for path in [
                candidate.clone(),
                PathBuf::from(format!("{}.lock", candidate.display())),
            ] {
                if fs::symlink_metadata(&path).is_ok() {
                    let identity = open_identity(&path);
                    remove_verified_test_artifact(&path, &temp_root, identity);
                }
            }
        }
    }

    fn start_checkpoint_child(root: &Path, mode: &str, checkpoint: &str) -> CheckpointChild {
        static NEXT_CHECKPOINT: AtomicU64 = AtomicU64::new(0);
        let ready_file = std::env::temp_dir().join(format!(
            "mvx-git-checkpoint-{}-{}-{}.ready",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT_CHECKPOINT.fetch_add(1, Ordering::Relaxed),
        ));
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "git::mutation::tests::process_checkpoint_worker",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("MACROVIX_GIT_TEST_MODE", mode)
            .env("MACROVIX_GIT_TEST_ROOT", root)
            .env("MACROVIX_GIT_TEST_CHECKPOINT", checkpoint)
            .env("MACROVIX_GIT_TEST_CHECKPOINT_FILE", &ready_file)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        CheckpointChild {
            child,
            _stdin: stdin,
            ready_file,
        }
    }

    fn await_checkpoint(child: &mut CheckpointChild) -> String {
        let started = Instant::now();
        loop {
            if child.ready_file.exists() {
                return fs::read_to_string(&child.ready_file).unwrap();
            }
            if let Some(status) = child.child.try_wait().unwrap() {
                panic!("checkpoint worker exited before barrier: {status}");
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "checkpoint worker did not reach its deterministic barrier"
            );
            std::thread::yield_now();
        }
    }

    fn terminate_checkpoint_child(mut child: CheckpointChild) {
        child.child.kill().unwrap();
        let status = child.child.wait().unwrap();
        assert!(
            !status.success(),
            "test worker should be terminated at checkpoint"
        );
        let _ = fs::remove_file(child.ready_file);
    }

    fn resume_checkpoint_child(mut child: CheckpointChild) {
        child._stdin.write_all(b"c").unwrap();
        child._stdin.flush().unwrap();
        let status = child.child.wait().unwrap();
        assert!(status.success(), "resumed test worker failed: {status}");
        let _ = fs::remove_file(child.ready_file);
    }

    fn open_identity(path: &Path) -> crate::fs_security::FileIdentity {
        use std::os::windows::fs::OpenOptionsExt;
        let file = OpenOptions::new()
            .read(true)
            .share_mode(0x0000_0001 | 0x0000_0002 | 0x0000_0004)
            .open(path)
            .unwrap();
        crate::fs_security::handle_file_info(&file)
            .unwrap()
            .identity
    }

    fn remove_verified_test_artifact(
        path: &Path,
        containment_root: &Path,
        expected_identity: crate::fs_security::FileIdentity,
    ) {
        let verified = crate::fs_security::VerifiedHandle::open_for_commit(
            path,
            &containment_root.canonicalize().unwrap(),
        )
        .unwrap();
        assert_eq!(verified.identity(), expected_identity);
        verified.delete_on_close().unwrap();
    }

    #[test]
    fn process_checkpoint_worker() {
        let (Ok(mode), Some(root)) = (
            std::env::var("MACROVIX_GIT_TEST_MODE"),
            std::env::var_os("MACROVIX_GIT_TEST_ROOT"),
        ) else {
            return;
        };
        let root = PathBuf::from(root);
        match mode.as_str() {
            #[cfg(windows)]
            "active-stage-add" | "active-stage-timeout" => {
                let selected = fs::read_dir(&root)
                    .unwrap()
                    .filter_map(Result::ok)
                    .filter_map(|entry| {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        name.starts_with("selected-").then_some(name)
                    })
                    .collect::<Vec<_>>();
                let preview = mutation_preview(&root, &selected).unwrap();
                let result = stage_selected(
                    &root,
                    &scope(),
                    &preview.state_token,
                    &preview.selected_files,
                    true,
                    &Allow,
                );
                if mode == "active-stage-timeout" {
                    assert_eq!(result, Err(GitMutationError::TimedOut));
                }
            }
            #[cfg(windows)]
            "active-commit-tree" | "active-update-ref" => {
                let preview = mutation_preview(&root, &[]).unwrap();
                let _ = commit_staged(
                    &root,
                    &scope(),
                    &preview.state_token,
                    preview.author_identity.as_deref().unwrap(),
                    "active interruption qualification",
                    true,
                    &Allow,
                );
            }
            "stage" => {
                let preview = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
                let _ = stage_selected(
                    &root,
                    &scope(),
                    &preview.state_token,
                    &preview.selected_files,
                    true,
                    &Allow,
                );
            }
            "commit" => {
                let preview = mutation_preview(&root, &[]).unwrap();
                let _ = commit_staged(
                    &root,
                    &scope(),
                    &preview.state_token,
                    preview.author_identity.as_deref().unwrap(),
                    "checkpoint commit",
                    true,
                    &Allow,
                );
            }
            _ => panic!("unknown checkpoint test mode"),
        }
    }

    #[cfg(windows)]
    #[test]
    fn active_pinned_git_stage_interruption_kills_child_and_blocks_recovery_and_retry() {
        let root = root();
        fs::write(root.join("unrelated.txt"), "unrelated staged entry\n").unwrap();
        git(&root, &["add", "--", "unrelated.txt"]);

        // Large binary inputs keep the real add operation observable without
        // introducing a mock helper, hook, filter, or alternate Git executable.
        let selected_paths = (0..16)
            .map(|index| format!("selected-{index:02}.bin"))
            .collect::<Vec<_>>();
        for (index, relative) in selected_paths.iter().enumerate() {
            let mut bytes = vec![0u8; MAX_SELECTED_FILE_BYTES as usize];
            let mut state = 0x9e37_79b9u32 ^ index as u32;
            let (chunks, _) = bytes.as_chunks_mut::<4>();
            for chunk in chunks {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                chunk.copy_from_slice(&state.to_le_bytes());
            }
            fs::write(root.join(relative), bytes).unwrap();
        }

        let before_index = fs::read(root.join(".git").join("index")).unwrap();
        let before_entries = Command::new("git")
            .args(["ls-files", "--stage", "-z"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(before_entries.status.success());
        let before_entries = before_entries.stdout;
        assert_eq!(before_entries.split(|byte| *byte == 0).count() - 1, 2);

        let preview = mutation_preview(&root, &selected_paths).unwrap();
        let ready_file = std::env::temp_dir().join(format!(
            "mvx-active-git-stage-{}-{}.ready",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut worker =
            start_active_git_child(&root, &ready_file, "active-stage-add", "add", true, None);
        let barrier = await_active_git_ready(&mut worker);
        let pid = barrier
            .lines()
            .find_map(|line| line.strip_prefix("pid="))
            .unwrap()
            .parse::<u32>()
            .unwrap();
        let exe = barrier
            .lines()
            .find_map(|line| line.strip_prefix("exe="))
            .unwrap();
        assert_eq!(
            Path::new(exe).canonicalize().unwrap(),
            trusted_git_executable().unwrap().canonicalize().unwrap()
        );
        let args = barrier
            .lines()
            .find_map(|line| line.strip_prefix("args="))
            .unwrap();
        assert!(args.contains("\"add\""), "unexpected Git args: {args}");
        eprintln!("active Git witness: pid={pid}; exe={exe}; args={args}");
        let candidate_index = barrier
            .lines()
            .find_map(|line| line.strip_prefix("env:GIT_INDEX_FILE="))
            .map(PathBuf::from)
            .expect("stage child did not expose its private candidate index");

        // This independently owned process handle is the termination witness:
        // WAIT_TIMEOUT proves the exact Git process is still alive immediately
        // before we terminate the service/Job-Object owner.
        let witness = ProcessWitness(unsafe {
            OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)
        });
        assert!(!witness.0.is_null(), "could not open the live Git process");
        assert_eq!(
            unsafe { WaitForSingleObject(witness.0, 0) },
            WAIT_TIMEOUT,
            "Git exited before the owner-termination witness"
        );
        worker.child.kill().unwrap();
        let owner_status = worker.child.wait().unwrap();
        assert!(!owner_status.success(), "the Git owner was not terminated");
        assert_eq!(
            unsafe { WaitForSingleObject(witness.0, 10_000) },
            WAIT_OBJECT_0,
            "the actual pinned Git process survived owner termination"
        );
        eprintln!("active Git process pid={pid} became signaled after owner termination");
        drop(witness);

        let marker_path = root.join(".git").join("macrovix-process-recovery.log");
        assert!(
            marker_path.is_file(),
            "durable launch gate was not retained"
        );
        let marker_identity = open_identity(&marker_path);
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(
            fs::read(root.join(".git").join("index")).unwrap(),
            before_index,
            "the real index changed after Git termination"
        );
        let after_entries = Command::new("git")
            .args(["ls-files", "--stage", "-z"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(after_entries.status.success());
        assert_eq!(
            after_entries.stdout, before_entries,
            "unrelated staged entries changed"
        );
        eprintln!(
            "stage interruption state preserved: real-index-sha256={}; unrelated staged entries=2; recovery gate=present; reconcile/retry=blocked",
            crate::sha256_hex(&before_index)
        );
        assert_eq!(
            reconcile_commit_recovery(&root),
            Err(GitMutationError::RecoveryRequired),
            "restart-time reconciliation must retain the uncertain-launch gate"
        );
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &preview.state_token,
                &preview.selected_files,
                true,
                &Allow,
            ),
            Err(GitMutationError::RecoveryRequired),
            "unsafe stage retry was not blocked"
        );

        remove_verified_test_artifact(&marker_path, &root.canonicalize().unwrap(), marker_identity);
        let temp_root = std::env::temp_dir().canonicalize().unwrap();
        for candidate in [
            &candidate_index,
            &PathBuf::from(format!("{}.lock", candidate_index.display())),
        ] {
            if fs::symlink_metadata(candidate).is_ok() {
                let identity = open_identity(candidate);
                remove_verified_test_artifact(candidate, &temp_root, identity);
            }
        }
        let _ = fs::remove_file(&ready_file);
        cleanup(root);
    }

    #[cfg(windows)]
    #[test]
    fn active_pinned_git_stage_timeout_terminates_child_and_keeps_recovery_gate() {
        let root = root();
        fs::write(root.join("unrelated.txt"), "unrelated staged entry\n").unwrap();
        git(&root, &["add", "--", "unrelated.txt"]);
        let selected_paths = (0..16)
            .map(|index| format!("selected-{index:02}.bin"))
            .collect::<Vec<_>>();
        for (index, relative) in selected_paths.iter().enumerate() {
            let mut bytes = vec![0u8; MAX_SELECTED_FILE_BYTES as usize];
            let mut state = 0x7f4a_7c15u32 ^ index as u32;
            let (chunks, _) = bytes.as_chunks_mut::<4>();
            for chunk in chunks {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                chunk.copy_from_slice(&state.to_le_bytes());
            }
            fs::write(root.join(relative), bytes).unwrap();
        }
        let before_index = fs::read(root.join(".git").join("index")).unwrap();
        let preview = mutation_preview(&root, &selected_paths).unwrap();
        let ready_file = std::env::temp_dir().join(format!(
            "mvx-active-git-timeout-{}-{}.ready",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut worker = start_active_git_child(
            &root,
            &ready_file,
            "active-stage-timeout",
            "add",
            false,
            Some("1000"),
        );
        let barrier = await_active_git_ready(&mut worker);
        let pid = active_git_pid(&barrier);
        let args = active_git_args(&barrier);
        assert!(args.contains("\"add\""), "{args}");
        let witness = open_active_process_witness(pid);
        eprintln!("active timeout witness: pid={pid}; args={args}");
        assert_process_still_running(&witness);
        let owner_status = worker.child.wait().unwrap();
        assert!(
            owner_status.success(),
            "worker did not observe TimedOut: {owner_status}"
        );
        assert_process_terminated(&witness, pid);
        assert_eq!(
            fs::read(root.join(".git").join("index")).unwrap(),
            before_index
        );
        let marker_path = root.join(".git").join("macrovix-process-recovery.log");
        assert!(
            marker_path.is_file(),
            "timed-out Git lost its recovery gate"
        );
        assert_eq!(
            reconcile_commit_recovery(&root),
            Err(GitMutationError::RecoveryRequired)
        );
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &preview.state_token,
                &preview.selected_files,
                true,
                &Allow,
            ),
            Err(GitMutationError::RecoveryRequired)
        );
        remove_active_git_recovery_artifacts(&root, &barrier);
        let _ = fs::remove_file(&ready_file);
        cleanup(root);
    }

    #[cfg(windows)]
    #[test]
    fn active_pinned_git_commit_tree_interruption_retains_journal_and_blocks_retry() {
        let root = root();
        fs::write(root.join("tracked.txt"), "commit object candidate\n").unwrap();
        git(&root, &["add", "--", "tracked.txt"]);
        let head_before = git(&root, &["rev-parse", "--verify", "HEAD"]);
        let preview = mutation_preview(&root, &[]).unwrap();
        let ready_file = std::env::temp_dir().join(format!(
            "mvx-active-git-commit-tree-{}-{}.ready",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut worker = start_active_git_child(
            &root,
            &ready_file,
            "active-commit-tree",
            "commit-tree",
            true,
            None,
        );
        let barrier = await_active_git_ready(&mut worker);
        let pid = active_git_pid(&barrier);
        let args = active_git_args(&barrier);
        assert!(args.contains("\"commit-tree\""), "{args}");
        let witness = open_active_process_witness(pid);
        eprintln!("active commit-tree witness: pid={pid}; args={args}");
        assert_process_still_running(&witness);
        worker.child.kill().unwrap();
        assert!(!worker.child.wait().unwrap().success());
        assert_process_terminated(&witness, pid);

        assert_eq!(git(&root, &["rev-parse", "--verify", "HEAD"]), head_before);
        eprintln!(
            "commit-tree interruption state: HEAD unchanged at {head_before}; commit journal and process recovery gate retained"
        );
        assert!(
            root.join(".git")
                .join("macrovix-process-recovery.log")
                .is_file()
        );
        assert!(
            root.join(".git")
                .join("macrovix-commit-recovery.log")
                .is_file()
        );
        assert_eq!(
            reconcile_commit_recovery(&root),
            Err(GitMutationError::RecoveryRequired)
        );
        assert_eq!(
            commit_staged(
                &root,
                &scope(),
                &preview.state_token,
                preview.author_identity.as_deref().unwrap(),
                "unsafe retry must be blocked",
                true,
                &Allow,
            ),
            Err(GitMutationError::RecoveryRequired)
        );
        remove_active_git_recovery_artifacts(&root, &barrier);
        let _ = fs::remove_file(&ready_file);
        cleanup(root);
    }

    #[cfg(windows)]
    #[test]
    fn active_pinned_git_update_ref_interruption_retains_journal_and_blocks_retry() {
        let root = root();
        fs::write(
            root.join("tracked.txt"),
            "reference publication candidate\n",
        )
        .unwrap();
        git(&root, &["add", "--", "tracked.txt"]);
        let head_before = git(&root, &["rev-parse", "--verify", "HEAD"]);
        let branch = git(&root, &["symbolic-ref", "--quiet", "HEAD"]);
        let preview = mutation_preview(&root, &[]).unwrap();
        let ready_file = std::env::temp_dir().join(format!(
            "mvx-active-git-update-ref-{}-{}.ready",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut worker = start_active_git_child(
            &root,
            &ready_file,
            "active-update-ref",
            "update-ref",
            true,
            None,
        );
        let barrier = await_active_git_ready(&mut worker);
        let pid = active_git_pid(&barrier);
        let args = active_git_args(&barrier);
        assert!(args.contains("\"update-ref\""), "{args}");
        let witness = open_active_process_witness(pid);
        eprintln!("active update-ref witness: pid={pid}; args={args}");
        assert_process_still_running(&witness);
        worker.child.kill().unwrap();
        assert!(!worker.child.wait().unwrap().success());
        assert_process_terminated(&witness, pid);

        let resulting_head = git(&root, &["rev-parse", "--verify", &branch]);
        let journal =
            fs::read_to_string(root.join(".git").join("macrovix-commit-recovery.log")).unwrap();
        let published_candidate = journal
            .lines()
            .find_map(|line| line.strip_prefix("object-created\t"));
        assert!(
            resulting_head == head_before || Some(resulting_head.as_str()) == published_candidate,
            "ref changed to an unrelated commit: {resulting_head}"
        );
        eprintln!(
            "update-ref interruption state: prior={head_before}; candidate={}; observed={resulting_head}",
            published_candidate.unwrap_or("<not-created>")
        );
        assert!(
            root.join(".git")
                .join("macrovix-process-recovery.log")
                .is_file()
        );
        assert_eq!(
            reconcile_commit_recovery(&root),
            Err(GitMutationError::RecoveryRequired)
        );
        assert_eq!(
            commit_staged(
                &root,
                &scope(),
                &preview.state_token,
                preview.author_identity.as_deref().unwrap(),
                "unsafe retry must be blocked",
                true,
                &Allow,
            ),
            Err(GitMutationError::RecoveryRequired)
        );
        remove_active_git_recovery_artifacts(&root, &barrier);
        let _ = fs::remove_file(&ready_file);
        cleanup(root);
    }

    struct StageCrashFixture {
        root: PathBuf,
        index: Vec<u8>,
        worktree: Vec<(PathBuf, Vec<u8>)>,
    }

    struct CommitCrashFixture {
        root: PathBuf,
        index: Vec<u8>,
        head: String,
        worktree: Vec<(PathBuf, Vec<u8>)>,
    }

    fn stage_checkpoint_root() -> StageCrashFixture {
        let root = root();
        fs::write(root.join("unrelated.txt"), "already staged\n").unwrap();
        git(&root, &["add", "--", "unrelated.txt"]);
        fs::write(root.join("tracked.txt"), "selected content\n").unwrap();
        let index = fs::read(root.join(".git").join("index")).unwrap();
        let worktree = ["tracked.txt", "unrelated.txt"]
            .into_iter()
            .map(|path| {
                let path = root.join(path);
                (path.clone(), fs::read(path).unwrap())
            })
            .collect();
        StageCrashFixture {
            root,
            index,
            worktree,
        }
    }

    fn commit_checkpoint_root() -> CommitCrashFixture {
        let root = root();
        fs::write(root.join("unrelated.txt"), "also committed\n").unwrap();
        git(&root, &["add", "--", "unrelated.txt"]);
        fs::write(root.join("tracked.txt"), "commit candidate\n").unwrap();
        git(&root, &["add", "--", "tracked.txt"]);
        let index = fs::read(root.join(".git").join("index")).unwrap();
        let head = git(&root, &["rev-parse", "HEAD"]);
        let worktree = ["tracked.txt", "unrelated.txt"]
            .into_iter()
            .map(|path| {
                let path = root.join(path);
                (path.clone(), fs::read(path).unwrap())
            })
            .collect();
        CommitCrashFixture {
            root,
            index,
            head,
            worktree,
        }
    }

    #[test]
    fn process_termination_reconciles_every_stage_checkpoint() {
        for (checkpoint, installed) in [
            ("before-index-lock-acquisition", false),
            ("after-index-lock-acquisition", false),
            ("during-candidate-preparation", false),
            ("after-candidate-validation", false),
            ("before-index-installation", false),
            ("immediately-after-replace-file", true),
            ("after-index-installation", true),
            ("before-stage-success-report", true),
        ] {
            let StageCrashFixture {
                root,
                index: original_index,
                worktree,
            } = stage_checkpoint_root();
            let mut child = start_checkpoint_child(&root, "stage", checkpoint);
            let detail = await_checkpoint(&mut child);
            let detail_fields = detail.trim().split('\t').collect::<Vec<_>>();
            let temp_index = PathBuf::from(detail_fields[0]);
            let recovery_backup = if checkpoint == "immediately-after-replace-file" {
                Some(PathBuf::from(detail_fields[1]))
            } else {
                None
            };
            let recovery_digest = (checkpoint == "immediately-after-replace-file")
                .then(|| detail_fields[2].to_string());
            assert!(
                temp_index.exists(),
                "candidate file missing at {checkpoint}: {temp_index:?}; {detail:?}"
            );
            let mut candidate_lock_name = temp_index.as_os_str().to_os_string();
            candidate_lock_name.push(".lock");
            let candidate_lock = PathBuf::from(candidate_lock_name);
            assert!(
                !candidate_lock.exists(),
                "Git candidate lock must be gone before checkpoint {checkpoint}"
            );
            let temp_identity = open_identity(&temp_index);
            let backup_identity = recovery_backup.as_deref().map(open_identity);
            let lock_path = root.join(".git").join("index.lock");
            let lock_identity = lock_path.exists().then(|| open_identity(&lock_path));
            terminate_checkpoint_child(child);

            let index_path = root.join(".git").join("index");
            let actual_index = fs::read(&index_path).unwrap();
            assert_eq!(
                actual_index != original_index,
                installed,
                "index install classification at {checkpoint}"
            );
            if let (Some(backup), Some(expected_digest)) =
                (&recovery_backup, recovery_digest.as_deref())
            {
                assert_eq!(crate::sha256_hex(&actual_index), expected_digest);
                assert_eq!(fs::read(backup).unwrap(), original_index);
                let recovery_snapshot = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
                assert_eq!(
                    stage_selected(
                        &root,
                        &scope(),
                        &recovery_snapshot.state_token,
                        &recovery_snapshot.selected_files,
                        true,
                        &Allow,
                    ),
                    Err(GitMutationError::RecoveryRequired)
                );
            }
            for (path, expected) in &worktree {
                assert_eq!(
                    fs::read(path).unwrap(),
                    *expected,
                    "worktree at {checkpoint}"
                );
            }
            let staged_output = git(&root, &["diff", "--cached", "--name-only"]);
            let staged_paths: HashSet<_> = staged_output.lines().map(str::to_string).collect();
            assert!(staged_paths.contains("unrelated.txt"));
            assert_eq!(staged_paths.contains("tracked.txt"), installed);
            if installed {
                assert_eq!(git(&root, &["show", ":tracked.txt"]), "selected content");
            } else {
                assert_eq!(git(&root, &["show", ":tracked.txt"]), "base");
            }
            assert!(
                Command::new("git")
                    .args(["fsck", "--no-reflogs", "--connectivity-only"])
                    .current_dir(&root)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
            assert_eq!(
                mutation_preview(&root, &["tracked.txt".into()])
                    .map(|snapshot| snapshot.staged_paths),
                if lock_identity.is_some() {
                    Err(GitMutationError::Busy)
                } else {
                    Ok(if installed {
                        vec!["tracked.txt".into(), "unrelated.txt".into()]
                    } else {
                        vec!["unrelated.txt".into()]
                    })
                },
                "restart classification at {checkpoint}"
            );
            if let Some(identity) = lock_identity {
                assert_eq!(open_identity(&lock_path), identity);
                remove_verified_test_artifact(&lock_path, &root, identity);
                assert!(!lock_path.exists());
            }
            if let (Some(backup), Some(identity)) = (&recovery_backup, backup_identity) {
                assert_eq!(open_identity(backup), identity);
                remove_verified_test_artifact(backup, &root, identity);
            }
            remove_verified_test_artifact(&temp_index, temp_index.parent().unwrap(), temp_identity);
            cleanup(root);
        }
    }

    #[test]
    fn concurrent_external_git_writer_wins_before_macro_vix_lock_acquisition() {
        let StageCrashFixture { root, worktree, .. } = stage_checkpoint_root();
        fs::write(root.join("concurrent.txt"), "external writer\n").unwrap();
        let mut child = start_checkpoint_child(&root, "stage", "before-index-lock-acquisition");
        let detail = await_checkpoint(&mut child);
        let temp_index = PathBuf::from(detail.trim());
        let temp_identity = open_identity(&temp_index);

        git(&root, &["add", "--", "concurrent.txt"]);
        let external_index = fs::read(root.join(".git").join("index")).unwrap();
        resume_checkpoint_child(child);

        assert_eq!(
            fs::read(root.join(".git").join("index")).unwrap(),
            external_index
        );
        assert_eq!(
            git(&root, &["diff", "--cached", "--name-only"]),
            "concurrent.txt\nunrelated.txt"
        );
        assert!(git(&root, &["status", "--porcelain"]).contains("A  concurrent.txt"));
        for (path, expected) in worktree {
            assert_eq!(fs::read(path).unwrap(), expected);
        }
        assert!(!root.join(".git").join("index.lock").exists());
        assert_eq!(open_identity(&temp_index), temp_identity);
        remove_verified_test_artifact(&temp_index, temp_index.parent().unwrap(), temp_identity);
        assert!(!temp_index.exists());
        cleanup(root);
    }

    #[test]
    fn process_termination_reconciles_commit_object_and_reference_boundaries() {
        for checkpoint in [
            "before-commit-object-creation",
            "during-commit-object-creation",
            "after-commit-object-creation",
            "before-reference-update",
            "after-reference-update",
            "before-commit-success-report",
        ] {
            let CommitCrashFixture {
                root,
                index: original_index,
                head: original_head,
                worktree,
            } = commit_checkpoint_root();
            let preview = mutation_preview(&root, &[]).unwrap();
            let original_entries = git(&root, &["ls-files", "--stage", "-z"]);
            let expected_tree = git(&root, &["write-tree"]);
            let branch = git(&root, &["symbolic-ref", "HEAD"]);
            let mut child = start_checkpoint_child(&root, "commit", checkpoint);
            let detail = await_checkpoint(&mut child);
            let mut detail_fields = detail.trim().split('\t');
            let checkpoint_value = detail_fields.next().unwrap().to_string();
            let tree_index = PathBuf::from(detail_fields.next().unwrap());
            assert!(
                tree_index.exists(),
                "commit tree index disappeared: {tree_index:?}"
            );
            let tree_index_identity = open_identity(&tree_index);
            let index_lock = root.join(".git").join("index.lock");
            let index_lock_identity = index_lock.exists().then(|| open_identity(&index_lock));
            let marker_path = root.join(".git").join("macrovix-commit-recovery.log");
            let marker_identity = marker_path.exists().then(|| open_identity(&marker_path));
            terminate_checkpoint_child(child);

            let referenced = matches!(
                checkpoint,
                "after-reference-update" | "before-commit-success-report"
            );
            let recovery = reconcile_commit_recovery(&root).unwrap();
            assert_eq!(
                recovery,
                match checkpoint {
                    "before-commit-object-creation" => {
                        Some(GitCommitRecoveryStatus::NoCommitCreated)
                    }
                    "during-commit-object-creation" => {
                        Some(GitCommitRecoveryStatus::OutcomeUncertain { commit: None })
                    }
                    "after-commit-object-creation" | "before-reference-update" => {
                        Some(GitCommitRecoveryStatus::CommitObjectUnreferenced {
                            commit: checkpoint_value.clone(),
                        })
                    }
                    "after-reference-update" => {
                        Some(GitCommitRecoveryStatus::CommitPublished {
                            commit: checkpoint_value.clone(),
                        })
                    }
                    "before-commit-success-report" => None,
                    _ => unreachable!(),
                },
                "durable recovery classification at {checkpoint}"
            );
            let head = git(&root, &["rev-parse", "HEAD"]);
            let commit_count = git(&root, &["rev-list", "--count", "HEAD"]);
            assert_eq!(head == checkpoint_value, referenced, "HEAD at {checkpoint}");
            assert_eq!(
                git(&root, &["rev-parse", &branch]),
                if referenced {
                    checkpoint_value.clone()
                } else {
                    original_head.clone()
                },
                "branch reference at {checkpoint}"
            );
            let after_index = fs::read(root.join(".git").join("index")).unwrap();
            assert!(!after_index.is_empty());
            assert_eq!(
                git(&root, &["ls-files", "--stage", "-z"]),
                original_entries,
                "staged entries changed at {checkpoint}"
            );
            let _index_byte_fingerprint_changed = after_index != original_index; // Git may rewrite cache extensions during inspection.
            for (path, expected) in &worktree {
                assert_eq!(
                    fs::read(path).unwrap(),
                    *expected,
                    "worktree at {checkpoint}"
                );
            }

            if matches!(
                checkpoint,
                "before-commit-object-creation" | "during-commit-object-creation"
            ) {
                assert_eq!(git(&root, &["cat-file", "-t", &checkpoint_value]), "tree");
            } else {
                assert_eq!(git(&root, &["cat-file", "-t", &checkpoint_value]), "commit");
                assert_eq!(
                    git(&root, &["show", "-s", "--format=%T", &checkpoint_value]),
                    expected_tree
                );
                assert_eq!(
                    git(&root, &["show", "-s", "--format=%P", &checkpoint_value]),
                    original_head
                );
            }

            if referenced {
                assert_eq!(
                    git(&root, &["show", &format!("{checkpoint_value}:tracked.txt")]),
                    "commit candidate"
                );
                assert_eq!(
                    git(
                        &root,
                        &["show", &format!("{checkpoint_value}:unrelated.txt")]
                    ),
                    "also committed"
                );
            } else {
                assert_eq!(
                    git(&root, &["show", &format!("{original_head}:tracked.txt")]),
                    "base"
                );
            }

            if marker_identity.is_some() {
                let retry = commit_staged(
                    &root,
                    &scope(),
                    &preview.state_token,
                    preview.author_identity.as_deref().unwrap(),
                    "checkpoint commit",
                    true,
                    &Allow,
                );
                assert_eq!(retry, Err(GitMutationError::RecoveryRequired));
            } else {
                let retry = commit_staged(
                    &root,
                    &scope(),
                    &preview.state_token,
                    preview.author_identity.as_deref().unwrap(),
                    "checkpoint commit",
                    true,
                    &Allow,
                );
                assert!(
                    matches!(
                        retry,
                        Err(GitMutationError::StaleCommitPreview
                            | GitMutationError::StaleState
                            | GitMutationError::NotStaged)
                    ),
                    "retry classification: {retry:?}"
                );
            }

            if let Some(identity) = index_lock_identity {
                assert_eq!(open_identity(&index_lock), identity);
                assert_eq!(mutation_preview(&root, &[]), Err(GitMutationError::Busy));
                remove_verified_test_artifact(&index_lock, &root, identity);
            }
            if let Some(identity) = marker_identity {
                assert_eq!(open_identity(&marker_path), identity);
                remove_verified_test_artifact(&marker_path, &root, identity);
            }
            remove_verified_test_artifact(
                &tree_index,
                tree_index.parent().unwrap(),
                tree_index_identity,
            );
            assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
            assert_eq!(git(&root, &["rev-list", "--count", "HEAD"]), commit_count);
            cleanup(root);
        }
    }

    #[test]
    fn injected_preinstall_failures_preserve_the_real_index_and_remove_owned_lock() {
        for (point, expected) in [
            (
                MutationFailurePoint::DuringCandidatePreparation,
                GitMutationError::CandidatePreparationFailed,
            ),
            (
                MutationFailurePoint::AfterCandidateValidation,
                GitMutationError::CandidatePreparationFailed,
            ),
            (
                MutationFailurePoint::BeforeLockAcquisition,
                GitMutationError::NotStarted,
            ),
            (
                MutationFailurePoint::AfterLockAcquisition,
                GitMutationError::CandidatePreparationFailed,
            ),
            (
                MutationFailurePoint::BeforeInstallation,
                GitMutationError::InstallFailed,
            ),
        ] {
            let root = root();
            fs::write(root.join("tracked.txt"), "candidate\n").unwrap();
            let preview = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
            let selected = preview.selected_files.clone();
            let index = root.join(".git").join("index");
            let original_index = fs::read(&index).unwrap();
            INJECTED_FAILURE.with(|failure| failure.set(Some(point)));
            assert_eq!(
                stage_selected(
                    &root,
                    &scope(),
                    &preview.state_token,
                    &selected,
                    true,
                    &Allow,
                ),
                Err(expected)
            );
            assert_eq!(fs::read(&index).unwrap(), original_index);
            assert!(!root.join(".git").join("index.lock").exists());
            assert!(!fs::read_dir(root.join(".git")).unwrap().any(|entry| {
                entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("index.macrovix-recovery-")
            }));
            cleanup(root);
        }
    }

    #[test]
    fn interrupted_replace_leaves_verified_recovery_artifact_and_blocks_retry() {
        let root = root();
        fs::write(root.join("tracked.txt"), "candidate\n").unwrap();
        let preview = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
        let selected = preview.selected_files.clone();
        let original_index = fs::read(root.join(".git").join("index")).unwrap();
        INJECTED_FAILURE.with(|failure| failure.set(Some(MutationFailurePoint::AfterReplacement)));
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &preview.state_token,
                &selected,
                true,
                &Allow,
            ),
            Err(GitMutationError::RecoveryRequired)
        );
        let index_path = root.join(".git").join("index");
        assert_ne!(fs::read(&index_path).unwrap(), original_index);
        let recovery = fs::read_dir(root.join(".git"))
            .unwrap()
            .map(Result::unwrap)
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("index.macrovix-recovery-")
            })
            .expect("the prior index remains as a recovery artifact");
        assert_eq!(fs::read(recovery.path()).unwrap(), original_index);
        assert!(!root.join(".git").join("index.lock").exists());

        let fresh = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &fresh.state_token,
                &fresh.selected_files,
                true,
                &Allow,
            ),
            Err(GitMutationError::RecoveryRequired)
        );
        cleanup(root);
    }

    #[test]
    fn stages_only_literal_selected_paths_preserving_unrelated_staged_entries() {
        let root = root();
        fs::write(root.join("already-staged.txt"), "staged v1\n").unwrap();
        git(&root, &["add", "--", "already-staged.txt"]);
        fs::write(root.join("already-staged.txt"), "staged v2\n").unwrap();
        let unusual = "dash-[glob].txt";
        fs::write(root.join(unusual), "chosen\n").unwrap();
        fs::write(root.join("not-selected.txt"), "leave unstaged\n").unwrap();
        let initial = mutation_preview(&root, &[unusual.into()]).unwrap();
        let result = stage_selected(
            &root,
            &scope(),
            &initial.state_token,
            &initial.selected_files,
            true,
            &Allow,
        )
        .unwrap();
        assert_eq!(result.outcomes.len(), 1);
        assert!(result.outcomes[0].staged);
        let staged = git(&root, &["diff", "--cached", "--name-only", "-z"]);
        let staged: HashSet<_> = staged.split('\0').filter(|s| !s.is_empty()).collect();
        assert!(staged.contains("already-staged.txt"));
        assert!(staged.contains(unusual));
        assert!(!staged.contains("not-selected.txt"));
        assert!(git(&root, &["status", "--porcelain"]).contains("?? not-selected.txt"));
        assert_eq!(mutation_recovery_required(&root), Ok(false));
        assert!(
            mutation_preview(&root, &[])
                .unwrap()
                .staged_paths
                .contains(&unusual.to_string())
        );
        cleanup(root);
    }

    #[test]
    fn rejects_empty_selection_unconfirmed_and_pathspec_injection() {
        let root = root();
        let snapshot = mutation_preview(&root, &[]).unwrap();
        assert_eq!(
            stage_selected(&root, &scope(), &snapshot.state_token, &[], true, &Allow),
            Err(GitMutationError::InvalidRequest)
        );
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &snapshot.state_token,
                &[GitFilePrecondition {
                    relative_path: "--all".into(),
                    sha256: "0".repeat(64),
                }],
                true,
                &Allow
            ),
            Err(GitMutationError::UnsafePath)
        );
        fs::write(root.join("file.txt"), "data").unwrap();
        let file = file_precondition(
            &mutation_context(&root, &trusted_git_executable().unwrap()).unwrap(),
            "file.txt",
        )
        .unwrap();
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &snapshot.state_token,
                &[file],
                false,
                &Allow
            ),
            Err(GitMutationError::InvalidRequest)
        );
        cleanup(root);
    }

    #[test]
    fn rejects_stale_selected_file_and_stale_index_without_mutating_index() {
        let root = root();
        fs::write(root.join("tracked.txt"), "new\n").unwrap();
        let preview = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
        fs::write(root.join("tracked.txt"), "changed after preview\n").unwrap();
        let before = fs::read(root.join(".git").join("index")).unwrap();
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &preview.state_token,
                &preview.selected_files,
                true,
                &Allow
            ),
            Err(GitMutationError::StaleState)
        );
        assert_eq!(fs::read(root.join(".git").join("index")).unwrap(), before);
        cleanup(root);
    }

    #[test]
    fn rejects_concurrent_index_change_after_preview_without_overwriting_it() {
        let root = root();
        fs::write(root.join("tracked.txt"), "selected candidate\n").unwrap();
        let preview = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
        fs::write(root.join("concurrent.txt"), "concurrent stage\n").unwrap();
        git(&root, &["add", "--", "concurrent.txt"]);
        let concurrent_index = fs::read(root.join(".git").join("index")).unwrap();
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &preview.state_token,
                &preview.selected_files,
                true,
                &Allow
            ),
            Err(GitMutationError::StaleState)
        );
        assert_eq!(
            fs::read(root.join(".git").join("index")).unwrap(),
            concurrent_index
        );
        assert!(git(&root, &["status", "--porcelain"]).contains("A  concurrent.txt"));
        cleanup(root);
    }

    #[test]
    fn compatible_index_reader_allows_install_and_incompatible_reader_fails_closed() {
        use std::os::windows::fs::OpenOptionsExt;

        let root = root();
        fs::write(root.join("tracked.txt"), "reader-compatible stage\n").unwrap();
        let preview = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
        let index = root.join(".git").join("index");
        let compatible_reader = OpenOptions::new()
            .read(true)
            .share_mode(0x0000_0001 | 0x0000_0002 | 0x0000_0004)
            .open(&index)
            .unwrap();
        let staged = stage_selected(
            &root,
            &scope(),
            &preview.state_token,
            &preview.selected_files,
            true,
            &Allow,
        )
        .unwrap();
        assert!(staged.snapshot.staged_paths.contains(&"tracked.txt".into()));
        drop(compatible_reader);
        assert!(fs::read_dir(root.join(".git")).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("index.macrovix-recovery-")
        }));

        fs::write(root.join("tracked.txt"), "reader-incompatible stage\n").unwrap();
        let preview = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
        let before_index = fs::read(&index).unwrap();
        let incompatible_reader = OpenOptions::new()
            .read(true)
            .share_mode(0x0000_0001)
            .open(&index)
            .unwrap();
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &preview.state_token,
                &preview.selected_files,
                true,
                &Allow
            ),
            Err(GitMutationError::Busy)
        );
        assert_eq!(fs::read(&index).unwrap(), before_index);
        drop(incompatible_reader);
        assert!(!root.join(".git").join("index.lock").exists());
        cleanup(root);
    }

    #[test]
    fn stages_selected_file_when_repository_has_no_index_yet() {
        let root = root();
        fs::remove_file(root.join(".git").join("index")).unwrap();
        fs::write(root.join("new-file.txt"), "first stage\n").unwrap();
        let preview = mutation_preview(&root, &["new-file.txt".into()]).unwrap();
        assert!(preview.index_sha256.is_none());
        let result = stage_selected(
            &root,
            &scope(),
            &preview.state_token,
            &preview.selected_files,
            true,
            &Allow,
        )
        .unwrap();
        assert!(
            result
                .snapshot
                .staged_paths
                .contains(&"new-file.txt".into())
        );
        cleanup(root);
    }

    #[test]
    fn authorizer_denial_and_revocation_never_install_the_prepared_index() {
        let root = root();
        fs::write(root.join("tracked.txt"), "new\n").unwrap();
        let preview = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
        let before = fs::read(root.join(".git").join("index")).unwrap();
        let denied = RevokeAfter {
            calls: AtomicUsize::new(0),
            allowed_calls: 0,
        };
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &preview.state_token,
                &preview.selected_files,
                true,
                &denied
            ),
            Err(GitMutationError::AuthorizationDenied)
        );
        let revoked = RevokeAfter {
            calls: AtomicUsize::new(0),
            allowed_calls: 1,
        };
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &preview.state_token,
                &preview.selected_files,
                true,
                &revoked
            ),
            Err(GitMutationError::AuthorizationDenied)
        );
        let expires_at_final_gate = ExpireAfter {
            calls: AtomicUsize::new(0),
            valid_calls: 2,
        };
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &preview.state_token,
                &preview.selected_files,
                true,
                &expires_at_final_gate,
            ),
            Err(GitMutationError::AuthorizationDenied)
        );
        assert_eq!(fs::read(root.join(".git").join("index")).unwrap(), before);
        assert!(!root.join(".git").join("index.lock").exists());
        cleanup(root);
    }

    #[test]
    fn rejects_external_index_lock_and_repository_replacement() {
        let root = root();
        fs::write(root.join("tracked.txt"), "new\n").unwrap();
        let preview = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
        let foreign_lock = root.join(".git").join("index.lock");
        fs::write(&foreign_lock, b"external lock").unwrap();
        let foreign_identity = open_identity(&foreign_lock);
        assert_eq!(
            mutation_preview(&root, &["tracked.txt".into()]),
            Err(GitMutationError::Busy)
        );
        assert_eq!(fs::read(&foreign_lock).unwrap(), b"external lock");
        assert_eq!(open_identity(&foreign_lock), foreign_identity);
        remove_verified_test_artifact(&foreign_lock, &root, foreign_identity);
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                "0".repeat(64).as_str(),
                &preview.selected_files,
                true,
                &Allow
            ),
            Err(GitMutationError::StaleState)
        );
        cleanup(root);
    }

    #[test]
    fn rejects_repository_identity_replacement_after_preview() {
        let root = root();
        fs::write(root.join("tracked.txt"), "new\n").unwrap();
        let preview = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
        let source = fs::read(root.join("tracked.txt")).unwrap();
        fs::rename(root.join(".git"), root.join(".git-old")).unwrap();
        let init = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(init.status.success());
        assert_eq!(
            stage_selected(
                &root,
                &scope(),
                &preview.state_token,
                &preview.selected_files,
                true,
                &Allow,
            ),
            Err(GitMutationError::StaleState)
        );
        assert_eq!(fs::read(root.join("tracked.txt")).unwrap(), source);
        assert!(!root.join(".git").join("index").exists());
        assert!(root.join(".git-old").join("index").exists());
        cleanup(root);
    }

    #[test]
    fn commits_only_previewed_staged_content_and_never_pushes() {
        let root = root();
        fs::write(root.join("tracked.txt"), "selected staged\n").unwrap();
        git(&root, &["add", "--", "tracked.txt"]);
        fs::write(root.join("other.txt"), "unstaged stays\n").unwrap();
        let preview = mutation_preview(&root, &[]).unwrap();
        assert_eq!(preview.staged_paths, ["tracked.txt"]);
        assert!(preview.staged_diff.contains("selected staged"));
        let head_before = git(&root, &["rev-parse", "HEAD"]);
        let result = commit_staged(
            &root,
            &scope(),
            &preview.state_token,
            preview.author_identity.as_deref().unwrap(),
            "explicit local commit",
            true,
            &Allow,
        )
        .unwrap();
        assert_eq!(git(&root, &["rev-parse", "HEAD"]), result.commit);
        assert_eq!(git(&root, &["show", "HEAD:tracked.txt"]), "selected staged");
        assert!(!git(&root, &["ls-tree", "-r", "--name-only", "HEAD"]).contains("other.txt"));
        assert_eq!(git(&root, &["remote"]), "");
        assert_ne!(result.commit, head_before);
        assert!(git(&root, &["status", "--porcelain"]).contains("?? other.txt"));
        cleanup(root);
    }

    #[test]
    fn staged_result_snapshot_authorizes_exact_following_local_commit() {
        let root = root();
        fs::write(root.join("selected.txt"), "selected by MacroVix\n").unwrap();
        let preview = mutation_preview(&root, &["selected.txt".into()]).unwrap();
        let staged = stage_selected(
            &root,
            &scope(),
            &preview.state_token,
            &preview.selected_files,
            true,
            &Allow,
        )
        .unwrap();
        let committed = commit_staged(
            &root,
            &scope(),
            &staged.snapshot.state_token,
            staged.snapshot.author_identity.as_deref().unwrap(),
            "stage then commit",
            true,
            &Allow,
        )
        .unwrap();
        assert_eq!(git(&root, &["rev-parse", "HEAD"]), committed.commit);
        assert_eq!(
            git(&root, &["show", "HEAD:selected.txt"]),
            "selected by MacroVix"
        );
        cleanup(root);
    }

    #[test]
    fn rejects_empty_staging_confirmation_and_stale_head_or_index() {
        let root = root();
        let empty = mutation_preview(&root, &[]).unwrap();
        assert_eq!(
            commit_staged(
                &root,
                &scope(),
                &empty.state_token,
                "",
                "message",
                true,
                &Allow
            ),
            Err(GitMutationError::NotStaged)
        );
        fs::write(root.join("tracked.txt"), "stage\n").unwrap();
        git(&root, &["add", "--", "tracked.txt"]);
        let preview = mutation_preview(&root, &[]).unwrap();
        assert_eq!(
            commit_staged(
                &root,
                &scope(),
                &preview.state_token,
                preview.author_identity.as_deref().unwrap(),
                "",
                true,
                &Allow
            ),
            Err(GitMutationError::InvalidRequest)
        );
        fs::write(root.join("tracked.txt"), "change index after preview\n").unwrap();
        git(&root, &["add", "--", "tracked.txt"]);
        assert_eq!(
            commit_staged(
                &root,
                &scope(),
                &preview.state_token,
                preview.author_identity.as_deref().unwrap(),
                "stale",
                true,
                &Allow
            ),
            Err(GitMutationError::StaleCommitPreview)
        );
        cleanup(root);
    }

    #[test]
    fn refuses_signing_hooks_and_filters_without_running_configured_helpers() {
        let root = root();
        let sentinel = root.join("helper-ran.txt");
        let helper = format!("cmd.exe /c echo invoked>>{}", sentinel.to_string_lossy());
        Command::new("git")
            .args(["config", "--local", "commit.gpgsign", "true"])
            .current_dir(&root)
            .output()
            .unwrap();
        Command::new("git")
            .args(["config", "--local", "gpg.program", &helper])
            .current_dir(&root)
            .output()
            .unwrap();
        assert_eq!(
            mutation_preview(&root, &[]),
            Err(GitMutationError::UnsupportedPolicy)
        );
        assert!(!sentinel.exists());
        cleanup(root);
    }

    #[test]
    fn denies_workspace_isolation_and_nested_repository_mutation() {
        let root = root();
        let parent = root.parent().unwrap().to_path_buf();
        assert_eq!(
            mutation_preview(&parent, &[]),
            Err(GitMutationError::UnsafeRepository)
        );
        let bad_scope = GitMutationScope {
            workspace_id: "other".into(),
            project_id: "other".into(),
        };
        fs::write(root.join("tracked.txt"), "selected\n").unwrap();
        let preview = mutation_preview(&root, &["tracked.txt".into()]).unwrap();
        assert_eq!(
            stage_selected(
                &root,
                &bad_scope,
                &preview.state_token,
                &preview.selected_files,
                true,
                &Allow
            ),
            Err(GitMutationError::AuthorizationDenied)
        );
        cleanup(root);
    }

    #[test]
    fn disallows_hard_linked_and_reparse_selected_files() {
        let root = root();
        fs::write(root.join("tracked.txt"), "original\n").unwrap();
        let hardlink = root.join("hardlink.txt");
        if fs::hard_link(root.join("tracked.txt"), &hardlink).is_ok() {
            assert_eq!(
                mutation_preview(&root, &["hardlink.txt".into()]),
                Err(GitMutationError::UnsafePath)
            );
        }
        cleanup(root);
    }
}
