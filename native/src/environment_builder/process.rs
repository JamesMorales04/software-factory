//! Bounded child-process capture shared by the builder helpers.
//!
//! Port of `_run_bounded_capture` / `_read_capped` from
//! `deploy/environment-builder/environment_builder/nix.py`. Both streams are
//! drained concurrently, stdout keeps a head (a truncated data document can
//! never be mistaken for a complete one), and stderr keeps a head and tail so a
//! late authoritative error line survives a noisy warning stream.

use std::collections::VecDeque;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// Marker between the retained stderr head and tail. Kept byte-identical to
/// the Python builder so diagnostics do not change shape across the port.
pub const STDERR_TRUNCATION_MARKER: &[u8] = b"\n...[stderr truncated; head and tail retained]...\n";

const STREAM_CHUNK_BYTES: usize = 64 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const TERMINATE_GRACE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureLimits {
    pub stdout: usize,
    pub stderr: usize,
    pub stderr_retain_tail: bool,
}

impl Default for CaptureLimits {
    fn default() -> Self {
        Self {
            stdout: 64 * 1024,
            stderr: 64 * 1024,
            stderr_retain_tail: true,
        }
    }
}

#[derive(Debug)]
pub struct CommandSpec<'a> {
    pub argv: &'a [String],
    pub cwd: Option<&'a Path>,
    /// `None` inherits the caller's environment. `Some` replaces it.
    pub env: Option<&'a [(String, String)]>,
    pub timeout: Duration,
    pub limits: CaptureLimits,
}

#[derive(Debug, Clone)]
pub struct Captured {
    pub returncode: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub timed_out: bool,
}

#[derive(Debug)]
pub enum ProcessError {
    Spawn(io::Error),
}

impl std::fmt::Display for ProcessError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(error) => write!(formatter, "cannot start process: {error}"),
        }
    }
}

impl std::error::Error for ProcessError {}

/// Run one process while bounding both captured streams.
pub fn run_captured(spec: &CommandSpec<'_>) -> Result<Captured, ProcessError> {
    let Some(program) = spec.argv.first() else {
        return Err(ProcessError::Spawn(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty argv",
        )));
    };
    let mut command = Command::new(program);
    command
        .args(&spec.argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cwd) = spec.cwd {
        command.current_dir(cwd);
    }
    if let Some(environment) = spec.env {
        command.env_clear();
        command.envs(environment.iter().map(|(name, value)| (name, value)));
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }

    let mut child = command.spawn().map_err(ProcessError::Spawn)?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| ProcessError::Spawn(io::Error::other("stdout pipe unavailable")))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| ProcessError::Spawn(io::Error::other("stderr pipe unavailable")))?;

    let limits = spec.limits;
    let stdout_handle = std::thread::spawn(move || read_capped(stdout, limits.stdout, false));
    let stderr_handle = std::thread::spawn(move || {
        read_capped(stderr, limits.stderr, limits.stderr_retain_tail)
    });

    let status = wait_with_deadline(&mut child, spec.timeout);
    let timed_out = matches!(status, Ok(None));
    let status = match status {
        Ok(Some(status)) => Some(status),
        Ok(None) => {
            terminate(&mut child);
            child.wait().ok()
        }
        Err(_) => {
            terminate(&mut child);
            child.wait().ok()
        }
    };

    let (stdout, stdout_truncated) = join_reader(stdout_handle);
    let (stderr, stderr_truncated) = join_reader(stderr_handle);
    let returncode = status.and_then(|status| status.code()).unwrap_or(-1);
    Ok(Captured {
        returncode,
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
        timed_out,
    })
}

fn join_reader(handle: std::thread::JoinHandle<(Vec<u8>, bool)>) -> (Vec<u8>, bool) {
    handle.join().unwrap_or_else(|_| (Vec::new(), true))
}

fn wait_with_deadline(child: &mut Child, timeout: Duration) -> io::Result<Option<ExitStatus>> {
    let deadline = Instant::now() + timeout.max(Duration::from_secs(1));
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

#[cfg(unix)]
fn signal_group(child: &Child, signal: i32) {
    let pid = child.id();
    if pid > 0 && pid <= i32::MAX as u32 {
        // The child was started in its own process group, so the negative pid
        // targets the whole group and not an unrelated host process.
        unsafe {
            libc::killpg(pid as i32, signal);
        }
    }
}

#[cfg(not(unix))]
fn signal_group(_child: &Child, _signal: i32) {}

fn terminate(child: &mut Child) {
    signal_group(child, libc::SIGTERM);
    if wait_with_deadline(child, TERMINATE_GRACE).is_ok_and(|status| status.is_some()) {
        return;
    }
    signal_group(child, libc::SIGKILL);
}

fn read_capped<R: Read>(mut reader: R, limit: usize, retain_tail: bool) -> (Vec<u8>, bool) {
    let mut buffer = vec![0u8; STREAM_CHUNK_BYTES];
    if !retain_tail {
        let mut captured = Vec::new();
        let mut truncated = false;
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    let remaining = limit.saturating_sub(captured.len());
                    if remaining > 0 {
                        let take = read.min(remaining);
                        captured.extend_from_slice(&buffer[..take]);
                        if read > take {
                            truncated = true;
                        }
                    } else {
                        truncated = true;
                    }
                }
            }
        }
        return (captured, truncated);
    }

    let marker_length = STDERR_TRUNCATION_MARKER.len();
    let (head_budget, tail_budget) = if limit <= marker_length {
        (limit.max(1), 0)
    } else {
        let tail = (limit - marker_length) / 2;
        (limit - marker_length - tail, tail)
    };
    let mut head = Vec::new();
    let mut tail = VecDeque::new();
    let mut total = 0usize;
    loop {
        match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                total += read;
                if head.len() < limit {
                    let take = read.min(limit - head.len());
                    head.extend_from_slice(&buffer[..take]);
                }
                if tail_budget > 0 {
                    for byte in &buffer[..read] {
                        tail.push_back(*byte);
                        if tail.len() > tail_budget {
                            tail.pop_front();
                        }
                    }
                }
            }
        }
    }
    if total <= limit {
        return (head, false);
    }
    if tail_budget == 0 {
        head.truncate(head_budget);
        return (head, true);
    }
    let mut retained = head[..head_budget].to_vec();
    retained.extend_from_slice(STDERR_TRUNCATION_MARKER);
    retained.extend(tail);
    (retained, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(argv: &[String]) -> CommandSpec<'_> {
        CommandSpec {
            argv,
            cwd: None,
            env: None,
            timeout: Duration::from_secs(5),
            limits: CaptureLimits::default(),
        }
    }

    #[test]
    fn captures_stdout_and_exit_status() {
        let argv = vec!["/bin/sh".into(), "-c".into(), "printf hello".into()];
        let captured = run_captured(&spec(&argv)).unwrap();
        assert_eq!(captured.returncode, 0);
        assert_eq!(captured.stdout, b"hello");
        assert!(!captured.timed_out);
        assert!(!captured.stdout_truncated);
    }

    #[test]
    fn truncation_flag_is_set_for_stdout_head() {
        let argv = vec![
            "/bin/sh".into(),
            "-c".into(),
            "head -c 4096 /dev/zero | tr '\\0' a".into(),
        ];
        let argv_ref = argv.clone();
        let captured = run_captured(&CommandSpec {
            argv: &argv_ref,
            cwd: None,
            env: None,
            timeout: Duration::from_secs(5),
            limits: CaptureLimits {
                stdout: 16,
                stderr: 16,
                stderr_retain_tail: false,
            },
        })
        .unwrap();
        assert_eq!(captured.stdout, b"aaaaaaaaaaaaaaaa");
        assert!(captured.stdout_truncated);
    }

    #[test]
    fn timeout_kills_the_process_group() {
        let argv = vec!["/bin/sh".into(), "-c".into(), "sleep 5".into()];
        let argv_ref = argv.clone();
        let captured = run_captured(&CommandSpec {
            argv: &argv_ref,
            cwd: None,
            env: None,
            timeout: Duration::from_millis(50),
            limits: CaptureLimits::default(),
        })
        .unwrap();
        assert!(captured.timed_out);
        assert_ne!(captured.returncode, 0);
    }

    #[test]
    fn stderr_tail_is_kept_with_the_marker() {
        let argv = vec![
            "/bin/sh".into(),
            "-c".into(),
            "head -c 300 /dev/zero | tr '\\0' a; printf 'TAIL'".into(),
        ];
        let argv_ref = argv.clone();
        let captured = run_captured(&CommandSpec {
            argv: &argv_ref,
            cwd: None,
            env: None,
            timeout: Duration::from_secs(5),
            limits: CaptureLimits {
                stdout: 16,
                stderr: 128,
                stderr_retain_tail: true,
            },
        })
        .unwrap();
        assert!(captured.stderr_truncated);
        assert!(captured.stderr.ends_with(b"TAIL"));
    }
}
