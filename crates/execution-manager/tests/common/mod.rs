//! Shared helpers for integration tests that spawn a test-only owner/helper process and
//! synchronize on the readiness file it publishes.
//!
//! Every helper here publishes readiness by writing a sibling temporary file and renaming
//! it over the readiness path, so a reader never observes an empty or partial file.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Removes a test-owned directory when dropped, including during panic unwinding.
pub struct RemoveDirOnDrop(pub PathBuf);

impl Drop for RemoveDirOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Helper process owned by a test. Dropping it without an explicit wait kills the helper,
/// so a failed assertion can never leak it or, through Job Object `KILL_ON_JOB_CLOSE`, its
/// worker and descendant processes.
pub struct HelperChild(std::process::Child);

impl std::ops::Deref for HelperChild {
    type Target = std::process::Child;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for HelperChild {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for HelperChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Spawns a test-only helper with captured stdio so that a premature exit can be reported
/// together with its exit code, stdout and stderr.
pub fn spawn_helper(helper_exe: &Path, args: &[&Path]) -> HelperChild {
    let mut command = std::process::Command::new(helper_exe);
    for arg in args {
        command.arg(arg);
    }
    HelperChild(
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn helper"),
    )
}

/// Outcome of a single readiness-file read.
#[derive(Debug)]
pub enum ReadyFile {
    Absent,
    Incomplete,
    Published(Value),
}

/// Reads a readiness file without ever accepting a partial publication: anything that exists
/// but is not yet a complete JSON object (or is transiently unreadable) counts as not ready.
pub fn read_ready_file(ready_file: &Path) -> ReadyFile {
    let Ok(text) = std::fs::read_to_string(ready_file) else {
        return ReadyFile::Absent;
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(value) if value.is_object() => ReadyFile::Published(value),
        _ => ReadyFile::Incomplete,
    }
}

/// Drains the helper's captured stdout/stderr. Only called once the helper has exited and its
/// worker tree has been reaped, so every write end of both pipes is closed.
fn helper_output(child: &mut HelperChild) -> (String, String) {
    const CAP: u64 = 8_192;
    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stdout.take() {
        let mut capped: Box<dyn std::io::Read> = Box::new(std::io::Read::take(&mut pipe, CAP));
        let _ = capped.read_to_string(&mut stdout);
    }
    if let Some(mut pipe) = child.stderr.take() {
        let mut capped: Box<dyn std::io::Read> = Box::new(std::io::Read::take(&mut pipe, CAP));
        let _ = capped.read_to_string(&mut stderr);
    }
    (stdout, stderr)
}

/// Bounded readiness wait for a test-owned helper process.
///
/// Never reads the readiness file unconditionally: a premature helper exit is reported with
/// its exit code and captured output, an incomplete publication is tolerated until the
/// deadline, and an expired deadline terminates the helper and reports its exit state,
/// output and the elapsed startup time. The helper is always reaped before an error is
/// returned, so nothing outlives the test.
pub fn try_await_helper_ready(
    helper: &mut HelperChild,
    ready_file: &Path,
    timeout: Duration,
) -> Result<(Value, Duration), String> {
    let started = Instant::now();
    let mut incomplete_read = false;
    loop {
        if let Some(status) = helper.try_wait().expect("poll helper") {
            let (stdout, stderr) = helper_output(helper);
            return Err(format!(
                "helper exited before publishing readiness after {:?}: {status}; \
                 ready_file_present={}; stdout={stdout:?}; stderr={stderr:?}",
                started.elapsed(),
                ready_file.exists()
            ));
        }
        match read_ready_file(ready_file) {
            ReadyFile::Published(value) => return Ok((value, started.elapsed())),
            ReadyFile::Incomplete => incomplete_read = true,
            ReadyFile::Absent => {}
        }
        if started.elapsed() >= timeout {
            let _ = helper.kill();
            let status = helper.wait();
            let (stdout, stderr) = helper_output(helper);
            return Err(format!(
                "helper did not publish readiness within {timeout:?} (elapsed {:?}); it was \
                 still running and has been terminated: {status:?}; ready_file_present={}; \
                 incomplete_read={incomplete_read}; stdout={stdout:?}; stderr={stderr:?}",
                started.elapsed(),
                ready_file.exists()
            ));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// [`try_await_helper_ready`], failing the test with the readiness diagnostic.
pub fn await_helper_ready(
    helper: &mut HelperChild,
    ready_file: &Path,
    timeout: Duration,
) -> (Value, Duration) {
    try_await_helper_ready(helper, ready_file, timeout)
        .unwrap_or_else(|diagnostic| panic!("{diagnostic}"))
}
