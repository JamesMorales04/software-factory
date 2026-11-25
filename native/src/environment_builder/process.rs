//! Bounded child-process capture shared by the builder helpers.
//!
//! Port of `_run_bounded_capture` / `_read_capped` from
//! `deploy/environment-builder/environment_builder/nix.py`. Both streams are
//! drained concurrently, stdout keeps a head (a truncated data document can
//! never be mistaken for a complete one), and stderr keeps a head and tail so a
//! late authoritative error line survives a noisy warning stream.
//!
//! A child may exit while a descendant still holds the inherited pipe. A plain
//! `JoinHandle::join` would then block forever, so readers poll the descriptor,
//! observe a shared stop flag and are joined through a bounded receiver. If the
//! grace expires, the remaining process group is killed and the capture is
//! marked truncated instead of leaking a reader thread or a live descendant.

use std::collections::VecDeque;
use std::io::{self, Read};
use std::os::unix::io::{AsRawFd, RawFd};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::util::filter_environment;

/// Marker between the retained stderr head and tail. Kept byte-identical to
/// the Python builder so diagnostics do not change shape across the port.
pub const STDERR_TRUNCATION_MARKER: &[u8] = b"\n...[stderr truncated; head and tail retained]...\n";

const STREAM_CHUNK_BYTES: usize = 64 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const READER_POLL_MILLIS: i32 = 100;
const TERMINATE_GRACE: Duration = Duration::from_secs(10);
const DEFAULT_READER_GRACE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureLimits {
    pub stdout: usize,
    pub stderr: usize,
    pub stderr_retain_tail: bool,
    /// Maximum time to wait for the readers after the main child exits. A
    /// descendant that still holds the pipe is killed after this grace.
    pub reader_grace: Duration,
}

impl Default for CaptureLimits {
    fn default() -> Self {
        Self {
            stdout: 64 * 1024,
            stderr: 64 * 1024,
            stderr_retain_tail: true,
            reader_grace: DEFAULT_READER_GRACE,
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

type ReaderOutput = (Vec<u8>, bool);

/// Run one process while bounding both captured streams and reader shutdown.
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
        // Enforce the narrow child allowlist at the single process sink. Every
        // caller, including check and executable probes, inherits this filter.
        let environment = filter_environment(environment.iter().cloned());
        command.env_clear();
        command.envs(environment);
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
    let stop = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::channel::<(u8, ReaderOutput)>();

    let stdout_stop = Arc::clone(&stop);
    let stdout_sender = sender.clone();
    let stdout_handle = std::thread::spawn(move || {
        let result = read_capped(stdout, limits.stdout, false, stdout_stop);
        let _ = stdout_sender.send((0, result));
    });
    let stderr_stop = Arc::clone(&stop);
    let stderr_sender = sender.clone();
    let stderr_handle = std::thread::spawn(move || {
        let result = read_capped(
            stderr,
            limits.stderr,
            limits.stderr_retain_tail,
            stderr_stop,
        );
        let _ = stderr_sender.send((1, result));
    });
    drop(sender);

    let status = wait_with_deadline(&mut child, spec.timeout);
    let timed_out = matches!(status, Ok(None));
    let status = match status {
        Ok(Some(status)) => Some(status),
        Ok(None) | Err(_) => {
            terminate(&mut child);
            child.wait().ok()
        }
    };

    let mut outputs: [Option<ReaderOutput>; 2] = [None, None];
    let deadline = Instant::now() + limits.reader_grace;
    while outputs.iter().any(|output| output.is_none()) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match receiver.recv_timeout(remaining) {
            Ok((index, result)) => outputs[index as usize] = Some(result),
            Err(_) => break,
        }
    }
    if outputs.iter().any(|output| output.is_none()) {
        // A descendant still holds an inherited pipe. Stop the readers and
        // kill the remaining process group so neither a thread nor a live
        // child is leaked.
        stop.store(true, Ordering::SeqCst);
        signal_group(&child, libc::SIGKILL);
    }
    let _ = stdout_handle.join();
    let _ = stderr_handle.join();
    // A reader that was released by the stop flag sends its partial capture
    // just before exiting. Drain it after join so diagnostics retained before
    // the grace expiry are not discarded.
    while let Ok((index, result)) = receiver.try_recv() {
        if outputs[index as usize].is_none() {
            outputs[index as usize] = Some(result);
        }
    }

    let (stdout, stdout_truncated) = outputs[0].take().unwrap_or((Vec::new(), true));
    let (stderr, stderr_truncated) = outputs[1].take().unwrap_or((Vec::new(), true));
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

fn wait_readable(fd: RawFd, stop: &AtomicBool) -> io::Result<bool> {
    if stop.load(Ordering::Relaxed) {
        return Ok(false);
    }
    let mut descriptor = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let result = unsafe { libc::poll(&mut descriptor, 1, READER_POLL_MILLIS) };
    if result < 0 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            return Ok(false);
        }
        return Err(error);
    }
    Ok(result > 0)
}

fn read_capped<R: Read + AsRawFd>(
    mut reader: R,
    limit: usize,
    retain_tail: bool,
    stop: Arc<AtomicBool>,
) -> ReaderOutput {
    let fd = reader.as_raw_fd();
    let mut buffer = vec![0u8; STREAM_CHUNK_BYTES];
    if !retain_tail {
        let mut captured = Vec::new();
        let mut truncated = false;
        loop {
            if stop.load(Ordering::Relaxed) {
                return (captured, true);
            }
            match wait_readable(fd, &stop) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(_) => {
                    if stop.load(Ordering::Relaxed) {
                        return (captured, true);
                    }
                    break;
                }
            }
            if stop.load(Ordering::Relaxed) {
                return (captured, true);
            }
            match reader.read(&mut buffer) {
                Ok(0) => {
                    if stop.load(Ordering::Relaxed) {
                        return (captured, true);
                    }
                    break;
                }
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
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    if stop.load(Ordering::Relaxed) {
                        return (captured, true);
                    }
                    break;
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
    let mut stopped = false;
    loop {
        if stop.load(Ordering::Relaxed) {
            stopped = true;
            break;
        }
        match wait_readable(fd, &stop) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(_) => {
                if stop.load(Ordering::Relaxed) {
                    stopped = true;
                }
                break;
            }
        }
        if stop.load(Ordering::Relaxed) {
            stopped = true;
            break;
        }
        match reader.read(&mut buffer) {
            Ok(0) => {
                if stop.load(Ordering::Relaxed) {
                    stopped = true;
                }
                break;
            }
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
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                if stop.load(Ordering::Relaxed) {
                    stopped = true;
                }
                break;
            }
        }
    }
    if total <= limit && !stopped {
        return (head, false);
    }
    if tail_budget == 0 {
        head.truncate(head_budget);
        return (head, true);
    }
    let take = head.len().min(head_budget);
    let mut retained = head[..take].to_vec();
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

    fn limits(stdout: usize, stderr: usize, reader_grace: Duration) -> CaptureLimits {
        CaptureLimits {
            stdout,
            stderr,
            stderr_retain_tail: true,
            reader_grace,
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
            limits: limits(16, 16, Duration::from_secs(1)),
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
            "head -c 300 /dev/zero | tr '\\0' a >&2; printf 'TAIL' >&2".into(),
        ];
        let argv_ref = argv.clone();
        let captured = run_captured(&CommandSpec {
            argv: &argv_ref,
            cwd: None,
            env: None,
            timeout: Duration::from_secs(5),
            limits: limits(16, 128, Duration::from_secs(1)),
        })
        .unwrap();
        assert!(captured.stderr_truncated);
        assert!(captured.stderr.ends_with(b"TAIL"));
    }

    #[cfg(target_os = "linux")]
    fn process_is_dead_or_gone(pid: u32) -> bool {
        let stat = match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => stat,
            Err(_) => return true,
        };
        let Some(close) = stat.rfind(')') else {
            return false;
        };
        stat[close + 1..].split_whitespace().next() == Some("Z")
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn child_holding_the_pipe_is_bounded_and_cleaned_up() {
        // The main process exits but its child inherits stdout/stderr and holds
        // the pipe open. A naive join would hang until that child exits (or
        // forever if it never does); the bounded reader must stop, mark
        // truncation, kill the remaining process group and leave no live PID.
        let argv = vec![
            "/bin/sh".into(),
            "-c".into(),
            "python3 -c 'import subprocess,sys; p=subprocess.Popen([\"sleep\",\"30\"]); sys.stdout.write(\"x PID:%d\\n\" % p.pid); sys.stdout.flush()'".into(),
        ];
        let argv_ref = argv.clone();
        let started = Instant::now();
        let captured = run_captured(&CommandSpec {
            argv: &argv_ref,
            cwd: None,
            env: None,
            timeout: Duration::from_secs(5),
            limits: limits(32, 32, Duration::from_millis(250)),
        })
        .unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        let output = String::from_utf8_lossy(&captured.stdout);
        assert!(output.starts_with("x PID:"), "{output:?}");
        let pid: u32 = output
            .split("PID:")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|value| value.parse().ok())
            .expect("descendant pid");
        assert!(captured.stdout_truncated);
        assert!(!captured.timed_out);
        let deadline = Instant::now() + Duration::from_secs(2);
        while !process_is_dead_or_gone(pid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            process_is_dead_or_gone(pid),
            "descendant {pid} is still live after bounded cleanup"
        );
    }
}
