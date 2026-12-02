//! Bounded, read-only Git inspection for a registered workspace.
//!
//! Read-only inspection is wired to the two approved Tauri commands. Mutation
//! mechanics are framework-independent and remain unregistered until separate
//! T3-12 permission approval. All Git calls use structured arguments and bounded
//! process execution.

use serde::Serialize;
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const MAX_STATUS_BYTES: usize = 512 * 1024;
const MAX_DIFF_BYTES: usize = 1024 * 1024;
const MAX_PROCESS_TIME: Duration = Duration::from_secs(5);
#[cfg(windows)]
const SUPPORTED_GIT_VERSION: &str = "git version 2.56.1.windows.1";
#[cfg(windows)]
const TRUSTED_GIT_SHA256: &str = "9bf8ee81d79f38a11eaf7799499a634c46a718e009a4a9b2b20b115804643302";
#[cfg(windows)]
const TRUSTED_GIT: &str = r"C:\Program Files\Git\ucrt64\bin\git.exe";
#[cfg(windows)]
const TRUSTED_GIT_ROOT: &str = r"C:\Program Files\Git";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileStatus {
    /// UTF-8 workspace-relative path, never an absolute path.
    pub relative_path: String,
    pub index_status: char,
    pub worktree_status: char,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitWorkspaceSnapshot {
    pub files: Vec<GitFileStatus>,
    /// Diff against HEAD, separated by staged/unstaged state.
    pub staged_diff: String,
    pub unstaged_diff: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiff {
    pub staged: String,
    pub unstaged: String,
    pub recovery_required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mutation_snapshot: Option<mutation::GitMutationSnapshot>,
}

pub mod mutation;
#[cfg(windows)]
#[path = "git/windows_mutation_process.rs"]
mod windows_mutation_process;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitInspectionError {
    NotRepository,
    UnsafeRepository,
    UnsupportedInstallation,
    UnsupportedConfiguration,
    InvalidOutput,
    OutputLimit,
    TimedOut,
    RecoveryRequired,
    Failed,
}

impl GitInspectionError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotRepository => "The workspace is not inside a Git repository.",
            Self::UnsafeRepository => "The Git repository is outside the workspace policy.",
            Self::UnsupportedInstallation => {
                "The installed Git version or executable is not qualified."
            }
            Self::UnsupportedConfiguration => {
                "This repository uses Git configuration that inspection cannot safely honor."
            }
            Self::InvalidOutput => "Git returned data that cannot be represented safely.",
            Self::OutputLimit => "The Git result exceeds the accepted size limit.",
            Self::TimedOut => "Git inspection exceeded the time limit.",
            Self::RecoveryRequired => {
                "Git process termination could not be confirmed; recovery is required."
            }
            Self::Failed => "Git inspection could not be completed.",
        }
    }
}

pub(crate) fn run_mutation_git_allow_status_with_env(
    executable: &Path,
    root: &Path,
    args: &[&str],
    max_bytes: usize,
    extra_env: &[(&std::ffi::OsStr, &std::ffi::OsStr)],
    timeout: Duration,
) -> Result<(Vec<u8>, ExitStatus), GitInspectionError> {
    #[cfg(windows)]
    {
        windows_mutation_process::run(executable, root, args, max_bytes, extra_env, timeout)
    }
    #[cfg(not(windows))]
    {
        let _ = (executable, root, args, max_bytes, extra_env, timeout);
        Err(GitInspectionError::UnsupportedInstallation)
    }
}

/// Inspect the workspace using status and diff commands only.
///
/// The process cwd is the canonical workspace root and all commands use `.` as
/// a fixed pathspec, keeping returned files within that workspace even when the
/// repository root is an ancestor. External diff and text conversion drivers
/// are disabled. Optional index writes and fsmonitor hooks are disabled.
pub fn inspect_workspace(root: &Path) -> Result<GitWorkspaceSnapshot, GitInspectionError> {
    let executable = trusted_git_executable()?;
    inspect_workspace_with_executable(root, &executable)
}

pub fn inspect_status(root: &Path) -> Result<Vec<GitFileStatus>, GitInspectionError> {
    let executable = trusted_git_executable()?;
    let context = workspace_context(root, &executable)?;
    read_workspace_status(&context, &executable)
}

pub fn inspect_diff(root: &Path) -> Result<GitDiff, GitInspectionError> {
    let executable = trusted_git_executable()?;
    let context = workspace_context(root, &executable)?;
    read_workspace_diff(&context, &executable)
}

/// Resolve the only Git installation currently qualified for production.
/// This deliberately does not consult PATH or workspace configuration.
pub fn trusted_git_executable() -> Result<PathBuf, GitInspectionError> {
    #[cfg(not(windows))]
    {
        return Err(GitInspectionError::UnsupportedInstallation);
    }
    #[cfg(windows)]
    {
        let expected = Path::new(TRUSTED_GIT);
        let canonical = expected
            .canonicalize()
            .map_err(|_| GitInspectionError::UnsupportedInstallation)?;
        if !same_path(&canonical, expected)
            || has_reparse_component(expected)
            || !fs::metadata(expected)
                .map(|metadata| metadata.is_file() && metadata.len() <= 8 * 1024 * 1024)
                .unwrap_or(false)
        {
            return Err(GitInspectionError::UnsupportedInstallation);
        }
        let bytes = fs::read(expected).map_err(|_| GitInspectionError::UnsupportedInstallation)?;
        if crate::sha256_hex(&bytes) != TRUSTED_GIT_SHA256 {
            return Err(GitInspectionError::UnsupportedInstallation);
        }
        let output = Command::new(expected)
            .arg("--version")
            .env_clear()
            .env("PATH", trusted_git_path())
            .env("GIT_EXEC_PATH", trusted_git_exec_path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_SYSTEM", "NUL")
            .env("GIT_CONFIG_GLOBAL", "NUL")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .map_err(|_| GitInspectionError::UnsupportedInstallation)?;
        if !output.status.success()
            || output.stdout.len() > 256
            || std::str::from_utf8(&output.stdout).map(str::trim).ok()
                != Some(SUPPORTED_GIT_VERSION)
        {
            return Err(GitInspectionError::UnsupportedInstallation);
        }
        Ok(canonical)
    }
}

#[cfg(windows)]
fn trusted_git_path() -> String {
    format!(
        r"{0}\ucrt64\bin;{0}\usr\bin;{0}\cmd;C:\Windows\System32",
        TRUSTED_GIT_ROOT
    )
}

#[cfg(windows)]
fn trusted_git_exec_path() -> String {
    format!(r"{TRUSTED_GIT_ROOT}\ucrt64\libexec\git-core")
}

#[cfg(not(windows))]
fn trusted_git_path() -> String {
    String::new()
}

#[cfg(not(windows))]
fn trusted_git_exec_path() -> String {
    String::new()
}

fn same_path(left: &Path, right: &Path) -> bool {
    #[cfg(windows)]
    {
        let left = left.to_string_lossy();
        let right = right.to_string_lossy();
        left.strip_prefix(r"\\?\")
            .unwrap_or(&left)
            .eq_ignore_ascii_case(right.strip_prefix(r"\\?\").unwrap_or(&right))
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

#[cfg(windows)]
fn has_reparse_component(path: &Path) -> bool {
    let mut current = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::Prefix(prefix) => current.push(prefix.as_os_str()),
            std::path::Component::RootDir => current.push(component.as_os_str()),
            std::path::Component::Normal(_) => current.push(component.as_os_str()),
            std::path::Component::CurDir | std::path::Component::ParentDir => return true,
        }
        if fs::symlink_metadata(&current)
            .map(|metadata| metadata.file_type().is_symlink())
            .unwrap_or(true)
        {
            return true;
        }
    }
    false
}

fn inspect_workspace_with_executable(
    root: &Path,
    executable: &Path,
) -> Result<GitWorkspaceSnapshot, GitInspectionError> {
    let context = workspace_context(root, executable)?;
    let files = read_workspace_status(&context, executable)?;
    let diff = read_workspace_diff(&context, executable)?;
    Ok(GitWorkspaceSnapshot {
        files,
        staged_diff: diff.staged,
        unstaged_diff: diff.unstaged,
    })
}

struct WorkspaceContext {
    root: PathBuf,
    repo_root: PathBuf,
    workspace_prefix: String,
}

fn workspace_context(
    root: &Path,
    executable: &Path,
) -> Result<WorkspaceContext, GitInspectionError> {
    let root = root
        .canonicalize()
        .map_err(|_| GitInspectionError::UnsafeRepository)?;
    if !root.is_dir() {
        return Err(GitInspectionError::UnsafeRepository);
    }

    let repo_root = find_repository_root(&root)?;
    validate_repository_layout(&repo_root)?;
    let top = run_git(
        executable,
        &root,
        &["--no-pager", "rev-parse", "--show-toplevel"],
        4096,
    )
    .map_err(|error| match error {
        GitInspectionError::Failed => GitInspectionError::NotRepository,
        other => other,
    })?;
    let top_text = std::str::from_utf8(&top).map_err(|_| GitInspectionError::InvalidOutput)?;
    let reported_root = PathBuf::from(top_text.trim_end_matches(['\r', '\n']))
        .canonicalize()
        .map_err(|_| GitInspectionError::UnsafeRepository)?;
    if !same_path(&reported_root, &repo_root) || !root.starts_with(&repo_root) {
        return Err(GitInspectionError::UnsafeRepository);
    }
    refuse_external_filter_configuration(executable, &root)?;
    let mut workspace_prefix = root
        .strip_prefix(&repo_root)
        .map_err(|_| GitInspectionError::UnsafeRepository)?
        .to_string_lossy()
        .replace('\\', "/");
    if !workspace_prefix.is_empty() {
        workspace_prefix.push('/');
    }

    Ok(WorkspaceContext {
        root,
        repo_root,
        workspace_prefix,
    })
}

fn read_workspace_status(
    context: &WorkspaceContext,
    executable: &Path,
) -> Result<Vec<GitFileStatus>, GitInspectionError> {
    let status = run_git(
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
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--ignore-submodules=all",
            "--untracked-files=all",
            "--",
            ".",
        ],
        MAX_STATUS_BYTES,
    )?;
    parse_status(&status, &context.workspace_prefix)
}

fn read_workspace_diff(
    context: &WorkspaceContext,
    executable: &Path,
) -> Result<GitDiff, GitInspectionError> {
    let staged = run_git(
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
    )?;
    let unstaged = run_git(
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
    )?;

    Ok(GitDiff {
        staged: String::from_utf8_lossy(&staged).into_owned(),
        unstaged: String::from_utf8_lossy(&unstaged).into_owned(),
        mutation_snapshot: None,
        recovery_required: false,
    })
}

fn find_repository_root(root: &Path) -> Result<PathBuf, GitInspectionError> {
    for candidate in root.ancestors() {
        let dot_git = candidate.join(".git");
        let metadata = match fs::symlink_metadata(&dot_git) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            // In particular, do not follow linked-worktree/submodule `.git`
            // redirection files before their external target is inspected.
            return Err(GitInspectionError::UnsafeRepository);
        }
        let canonical = candidate
            .canonicalize()
            .map_err(|_| GitInspectionError::UnsafeRepository)?;
        return Ok(canonical);
    }
    Err(GitInspectionError::NotRepository)
}

fn validate_repository_layout(repo_root: &Path) -> Result<(), GitInspectionError> {
    let dot_git = repo_root.join(".git");
    let metadata =
        fs::symlink_metadata(&dot_git).map_err(|_| GitInspectionError::UnsafeRepository)?;
    // Linked worktrees and submodules use a .git file that redirects Git
    // metadata outside this repository root. They are not yet qualified.
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(GitInspectionError::UnsafeRepository);
    }
    let git_dir = dot_git
        .canonicalize()
        .map_err(|_| GitInspectionError::UnsafeRepository)?;
    if !git_dir.starts_with(repo_root)
        || dot_git.join("commondir").exists()
        || dot_git
            .join("objects")
            .join("info")
            .join("alternates")
            .exists()
    {
        return Err(GitInspectionError::UnsafeRepository);
    }
    Ok(())
}

fn refuse_external_filter_configuration(
    executable: &Path,
    root: &Path,
) -> Result<(), GitInspectionError> {
    let (bytes, status) = run_git_allow_status(
        executable,
        root,
        &[
            "--no-pager",
            "config",
            "--local",
            "--includes",
            "--null",
            "--show-origin",
            "--get-regexp",
            r"^filter\.",
        ],
        MAX_STATUS_BYTES,
    )?;
    if status.code() == Some(1) && bytes.is_empty() {
        return Ok(());
    }
    if !status.success() {
        return Err(GitInspectionError::UnsupportedConfiguration);
    }
    // `--show-origin -z` emits origin and key/value records. Refuse every
    // configured filter, including included config, before status/diff can
    // invoke a clean/process filter through worktree attributes.
    if !bytes.is_empty() {
        return Err(GitInspectionError::UnsupportedConfiguration);
    }
    Ok(())
}

fn parse_status(
    bytes: &[u8],
    workspace_prefix: &str,
) -> Result<Vec<GitFileStatus>, GitInspectionError> {
    let mut records = bytes.split(|byte| *byte == 0).peekable();
    let mut files = Vec::new();
    while let Some(record) = records.next() {
        if record.is_empty() {
            continue;
        }
        if record.len() < 4 || record[2] != b' ' {
            return Err(GitInspectionError::InvalidOutput);
        }
        let index = record[0] as char;
        let worktree = record[1] as char;
        let path_bytes = &record[3..];
        let path =
            std::str::from_utf8(path_bytes).map_err(|_| GitInspectionError::InvalidOutput)?;
        validate_git_relative_path(path)?;
        let path = path
            .strip_prefix(workspace_prefix)
            .ok_or(GitInspectionError::InvalidOutput)?;
        if path.is_empty() {
            return Err(GitInspectionError::InvalidOutput);
        }
        files.push(GitFileStatus {
            relative_path: path.replace('\\', "/"),
            index_status: index,
            worktree_status: worktree,
        });
        // Porcelain v1 -z emits the original path as a second NUL record for
        // rename/copy entries. Consume it but do not expose an unbounded or
        // potentially out-of-workspace second name as a separate status item.
        if index == 'R' || index == 'C' || worktree == 'R' || worktree == 'C' {
            let original = records.next().ok_or(GitInspectionError::InvalidOutput)?;
            let original =
                std::str::from_utf8(original).map_err(|_| GitInspectionError::InvalidOutput)?;
            validate_git_relative_path(original)?;
            if !original.starts_with(workspace_prefix) {
                return Err(GitInspectionError::InvalidOutput);
            }
        }
        if files.len() > 20_000 {
            return Err(GitInspectionError::OutputLimit);
        }
    }
    Ok(files)
}

fn validate_git_relative_path(path: &str) -> Result<(), GitInspectionError> {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || Path::new(path)
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return Err(GitInspectionError::InvalidOutput);
    }
    Ok(())
}

fn run_git(
    executable: &Path,
    root: &Path,
    args: &[&str],
    max_bytes: usize,
) -> Result<Vec<u8>, GitInspectionError> {
    let (output, status) = run_git_allow_status(executable, root, args, max_bytes)?;
    if status.success() {
        Ok(output)
    } else {
        Err(GitInspectionError::Failed)
    }
}

fn run_git_allow_status(
    executable: &Path,
    root: &Path,
    args: &[&str],
    max_bytes: usize,
) -> Result<(Vec<u8>, ExitStatus), GitInspectionError> {
    run_git_allow_status_with_env(executable, root, args, max_bytes, &[])
}

fn run_git_allow_status_with_env(
    executable: &Path,
    root: &Path,
    args: &[&str],
    max_bytes: usize,
    extra_env: &[(&std::ffi::OsStr, &std::ffi::OsStr)],
) -> Result<(Vec<u8>, ExitStatus), GitInspectionError> {
    let mut command = Command::new(executable);
    command
        .args(args)
        .current_dir(root)
        .env_clear()
        .env("PATH", trusted_git_path())
        .env("GIT_EXEC_PATH", trusted_git_exec_path())
        .env("SYSTEMROOT", r"C:\Windows")
        .env("WINDIR", r"C:\Windows")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_SYSTEM", "NUL")
        .env("GIT_CONFIG_GLOBAL", "NUL")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "Never")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let mut child = command.spawn().map_err(|_| GitInspectionError::Failed)?;
    let stdout = child.stdout.take().ok_or(GitInspectionError::Failed)?;
    let exceeded = Arc::new(AtomicBool::new(false));
    let exceeded_reader = Arc::clone(&exceeded);
    let reader = thread::spawn(move || read_bounded(stdout, max_bytes, exceeded_reader));
    let started = Instant::now();
    let mut timed_out = false;
    let status: ExitStatus = loop {
        if started.elapsed() >= MAX_PROCESS_TIME {
            timed_out = true;
            kill_and_wait(&mut child);
            break child.wait().map_err(|_| GitInspectionError::Failed)?;
        }
        if exceeded.load(Ordering::Acquire) {
            kill_and_wait(&mut child);
            break child.wait().map_err(|_| GitInspectionError::Failed)?;
        }
        match child.try_wait().map_err(|_| GitInspectionError::Failed)? {
            Some(status) => break status,
            None => thread::sleep(Duration::from_millis(10)),
        }
    };
    let output = reader
        .join()
        .map_err(|_| GitInspectionError::Failed)?
        .map_err(|_| GitInspectionError::Failed)?;
    if timed_out {
        return Err(GitInspectionError::TimedOut);
    }
    if exceeded.load(Ordering::Acquire) || output.len() > max_bytes {
        return Err(GitInspectionError::OutputLimit);
    }
    Ok((output, status))
}

fn read_bounded<R: Read>(
    mut reader: R,
    max_bytes: usize,
    exceeded: Arc<AtomicBool>,
) -> io::Result<Vec<u8>> {
    let mut output = Vec::with_capacity(max_bytes.min(64 * 1024));
    let mut buffer = [0u8; 8192];
    loop {
        let remaining_plus_one = max_bytes.saturating_add(1).saturating_sub(output.len());
        if remaining_plus_one == 0 {
            exceeded.store(true, Ordering::Release);
            break;
        }
        let read_len = buffer.len().min(remaining_plus_one);
        let count = reader.read(&mut buffer[..read_len])?;
        if count == 0 {
            break;
        }
        output.extend_from_slice(&buffer[..count]);
        if output.len() > max_bytes {
            exceeded.store(true, Ordering::Release);
            break;
        }
    }
    Ok(output)
}

fn kill_and_wait(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    fn test_nonce() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    }

    fn temp_repo(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "macrovix-git-{name}-{}-{}",
            std::process::id(),
            test_nonce()
        ));
        fs::create_dir_all(&root).unwrap();
        let init = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(init.status.success(), "Git must be installed for tests");
        root
    }

    #[test]
    fn parses_porcelain_nul_records_and_refuses_invalid_paths() {
        let parsed = parse_status(b" M src/main.bas\0?? new file.bas\0", "").unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].relative_path, "src/main.bas");
        assert_eq!(parsed[0].worktree_status, 'M');
        assert_eq!(parsed[1].relative_path, "new file.bas");
        assert_eq!(
            parse_status(b"?? ../outside\0", ""),
            Err(GitInspectionError::InvalidOutput)
        );
        assert_eq!(
            parse_status(b"?? C:/outside\0", ""),
            Err(GitInspectionError::InvalidOutput)
        );
    }

    #[test]
    fn reads_only_workspace_changes_and_reports_staged_and_unstaged_diff() {
        let root = temp_repo("read-only");
        fs::write(root.join(".gitattributes"), "tracked.bas diff=sentinel\n").unwrap();
        fs::write(root.join("tracked.bas"), "Public Sub Before()\nEnd Sub\n").unwrap();
        let init = Command::new("git")
            .args([
                "-c",
                "user.name=MacroVix Test",
                "-c",
                "user.email=test@example.invalid",
                "add",
                ".",
            ])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(init.status.success());
        let commit = Command::new("git")
            .args([
                "-c",
                "user.name=MacroVix Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--quiet",
                "-m",
                "fixture",
            ])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(commit.status.success());
        let helper_sentinel = root.join("prohibited-helper-ran.txt");
        let helper_command = format!(
            "cmd.exe /c echo called>>{}",
            helper_sentinel.to_string_lossy()
        );
        for (key, value) in [
            ("core.fsmonitor", helper_command.as_str()),
            ("diff.external", helper_command.as_str()),
            ("diff.sentinel.textconv", helper_command.as_str()),
            ("credential.helper", helper_command.as_str()),
            ("gpg.program", helper_command.as_str()),
        ] {
            let configured = Command::new("git")
                .args(["config", "--local", key, value])
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(configured.status.success(), "failed to configure {key}");
        }
        let hook_directory = root.join(".git").join("test-hooks");
        fs::create_dir_all(&hook_directory).unwrap();
        fs::write(
            hook_directory.join("pre-commit"),
            format!("echo called>>{}\n", helper_sentinel.to_string_lossy()),
        )
        .unwrap();
        let configured_hooks = Command::new("git")
            .args([
                "config",
                "--local",
                "core.hooksPath",
                hook_directory.to_str().unwrap(),
            ])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(configured_hooks.status.success());

        fs::write(root.join("tracked.bas"), "Public Sub Staged()\nEnd Sub\n").unwrap();
        let staged_add = Command::new("git")
            .args(["add", "--", "tracked.bas"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(staged_add.status.success());
        fs::write(root.join("tracked.bas"), "Public Sub After()\nEnd Sub\n").unwrap();
        fs::write(root.join("new file.bas"), "Public Sub NewFile()\nEnd Sub\n").unwrap();
        let before = fs::read(root.join("tracked.bas")).unwrap();
        let index_before = fs::read(root.join(".git/index")).unwrap();
        let config_before = fs::read(root.join(".git/config")).unwrap();
        let refs_before = fs::read_dir(root.join(".git/refs/heads"))
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect::<Vec<_>>();
        let snapshot = inspect_workspace(&root).unwrap();
        assert!(snapshot.files.iter().any(|entry| {
            entry.relative_path == "tracked.bas"
                && entry.index_status == 'M'
                && entry.worktree_status == 'M'
        }));
        assert!(
            snapshot.files.iter().any(|entry| {
                entry.relative_path == "new file.bas" && entry.index_status == '?'
            })
        );
        assert!(snapshot.unstaged_diff.contains("Public Sub After"));
        assert!(snapshot.staged_diff.contains("Public Sub Staged"));
        assert_eq!(fs::read(root.join("tracked.bas")).unwrap(), before);
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index_before);
        assert_eq!(fs::read(root.join(".git/config")).unwrap(), config_before);
        let refs_after = fs::read_dir(root.join(".git/refs/heads"))
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect::<Vec<_>>();
        assert_eq!(refs_after, refs_before);
        assert!(
            !helper_sentinel.exists(),
            "hooks, external diff/textconv, fsmonitor, credentials and signing must not run"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refuses_repository_filters_before_status_or_diff_can_execute_them() {
        let root = temp_repo("filter-refusal");
        let sentinel = root.join("filter-was-executed.txt");
        fs::write(root.join(".gitattributes"), "*.bas filter=sentinel\n").unwrap();
        fs::write(root.join("filtered.bas"), "sentinel\n").unwrap();
        let filter_command = format!("cmd.exe /c echo called>>{}", sentinel.to_string_lossy());
        let configured = Command::new("git")
            .args([
                "config",
                "--local",
                "filter.sentinel.clean",
                &filter_command,
            ])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(configured.status.success());
        assert_eq!(
            inspect_workspace(&root),
            Err(GitInspectionError::UnsupportedConfiguration)
        );
        assert!(!sentinel.exists(), "repository clean filter must not run");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nested_workspace_status_is_relative_and_excludes_sibling_changes() {
        let root = temp_repo("nested-scope");
        fs::create_dir_all(root.join("project")).unwrap();
        fs::write(root.join("project/inside.bas"), "inside\n").unwrap();
        fs::write(root.join("outside.bas"), "outside\n").unwrap();
        let add = Command::new("git")
            .args(["add", "."])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(add.status.success());
        let commit = Command::new("git")
            .args([
                "-c",
                "user.name=MacroVix Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--quiet",
                "-m",
                "fixture",
            ])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(commit.status.success());
        fs::write(root.join("project/inside.bas"), "inside changed\n").unwrap();
        fs::write(root.join("outside.bas"), "outside changed\n").unwrap();

        let snapshot = inspect_workspace(&root.join("project")).unwrap();
        assert_eq!(snapshot.files.len(), 1);
        assert_eq!(snapshot.files[0].relative_path, "inside.bas");
        assert!(snapshot.unstaged_diff.contains("inside changed"));
        assert!(!snapshot.unstaged_diff.contains("outside.bas"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refuses_non_repository_and_bounds_child_output() {
        let root = std::env::temp_dir().join(format!(
            "macrovix-git-not-repo-{}-{}",
            std::process::id(),
            test_nonce()
        ));
        fs::create_dir_all(&root).unwrap();
        assert_eq!(
            inspect_workspace(&root),
            Err(GitInspectionError::NotRepository)
        );
        assert_eq!(
            run_git(&trusted_git_executable().unwrap(), &root, &["--version"], 1),
            Err(GitInspectionError::OutputLimit)
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn production_git_discovery_pins_the_qualified_absolute_executable() {
        let executable = trusted_git_executable().unwrap();
        assert_eq!(
            executable,
            PathBuf::from(TRUSTED_GIT).canonicalize().unwrap()
        );
        assert_eq!(SUPPORTED_GIT_VERSION, "git version 2.56.1.windows.1");
    }

    #[test]
    fn refuses_git_metadata_redirect_files_before_following_them() {
        let root = temp_repo("redirect-refusal");
        fs::remove_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git"), "gitdir: C:/outside/.git\n").unwrap();
        assert_eq!(
            inspect_workspace(&root),
            Err(GitInspectionError::UnsafeRepository)
        );
        fs::remove_dir_all(root).unwrap();
    }
}
