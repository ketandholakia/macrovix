//! Bounded, read-only Git inspection for a registered workspace.
//!
//! This module is not wired to a Tauri command until the incremental command
//! permission proposal is approved. It invokes only fixed Git argument shapes,
//! never a shell or caller-provided arguments, and limits process time/output.

use std::{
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitFileStatus {
    /// UTF-8 workspace-relative path, never an absolute path.
    pub relative_path: String,
    pub index_status: char,
    pub worktree_status: char,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitWorkspaceSnapshot {
    pub files: Vec<GitFileStatus>,
    /// Diff against HEAD, separated by staged/unstaged state.
    pub staged_diff: String,
    pub unstaged_diff: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitInspectionError {
    NotRepository,
    UnsafeRepository,
    InvalidOutput,
    OutputLimit,
    TimedOut,
    Failed,
}

impl GitInspectionError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotRepository => "The workspace is not inside a Git repository.",
            Self::UnsafeRepository => "The Git repository is outside the workspace policy.",
            Self::InvalidOutput => "Git returned data that cannot be represented safely.",
            Self::OutputLimit => "The Git result exceeds the accepted size limit.",
            Self::TimedOut => "Git inspection exceeded the time limit.",
            Self::Failed => "Git inspection could not be completed.",
        }
    }
}

/// Inspect the workspace using status and diff commands only.
///
/// The process cwd is the canonical workspace root and all commands use `.` as
/// a fixed pathspec, keeping returned files within that workspace even when the
/// repository root is an ancestor. External diff and text conversion drivers
/// are disabled. Optional index writes and fsmonitor hooks are disabled.
pub fn inspect_workspace(root: &Path) -> Result<GitWorkspaceSnapshot, GitInspectionError> {
    let root = root
        .canonicalize()
        .map_err(|_| GitInspectionError::UnsafeRepository)?;
    if !root.is_dir() {
        return Err(GitInspectionError::UnsafeRepository);
    }

    let top =
        run_git(&root, &["rev-parse", "--show-toplevel"], 4096).map_err(|error| match error {
            GitInspectionError::Failed => GitInspectionError::NotRepository,
            other => other,
        })?;
    let top_text = std::str::from_utf8(&top).map_err(|_| GitInspectionError::InvalidOutput)?;
    let repo_root = PathBuf::from(top_text.trim_end_matches(['\r', '\n']))
        .canonicalize()
        .map_err(|_| GitInspectionError::UnsafeRepository)?;
    if !root.starts_with(&repo_root) {
        return Err(GitInspectionError::UnsafeRepository);
    }
    let mut workspace_prefix = root
        .strip_prefix(&repo_root)
        .map_err(|_| GitInspectionError::UnsafeRepository)?
        .to_string_lossy()
        .replace('\\', "/");
    if !workspace_prefix.is_empty() {
        workspace_prefix.push('/');
    }

    let status = run_git(
        &root,
        &[
            "-c",
            "core.fsmonitor=false",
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
    let files = parse_status(&status, &workspace_prefix)?;
    let staged = run_git(
        &root,
        &[
            "-c",
            "core.fsmonitor=false",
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
        &root,
        &[
            "-c",
            "core.fsmonitor=false",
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

    Ok(GitWorkspaceSnapshot {
        files,
        staged_diff: String::from_utf8_lossy(&staged).into_owned(),
        unstaged_diff: String::from_utf8_lossy(&unstaged).into_owned(),
    })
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

fn run_git(root: &Path, args: &[&str], max_bytes: usize) -> Result<Vec<u8>, GitInspectionError> {
    let mut command = Command::new("git");
    command
        .args(args)
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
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
    if !status.success() {
        return Err(GitInspectionError::Failed);
    }
    Ok(output)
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
            run_git(&root, &["--version"], 1),
            Err(GitInspectionError::OutputLimit)
        );
        fs::remove_dir_all(root).unwrap();
    }
}
