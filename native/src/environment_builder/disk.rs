//! Runtime disk accounting and overflow cleanup for the builder.
//!
//! Port of the retired Python builder's `disk.py` and
//! `scripts/environment-builder-disk-policy.py`. The bound is a post-hoc
//! `du -skc` measurement (`exact=false`), never an exact filesystem quota. An
//! incomplete scan fails closed: a lower bound is never treated as success.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::planning::environment::{EnvironmentBlockerCode, EnvironmentError, ResourceLimits};

use super::path;
use super::process::{CaptureLimits, CommandSpec, run_captured};
use super::util::{builder_error, write_json};

pub const DEFAULT_SAMPLE_INTERVAL_SECONDS: u64 = 10;
pub const DU_TIMEOUT_SECONDS: u64 = 120;
pub const DISK_MONITOR_FAILURE_THRESHOLD: u32 = 3;
pub const DISK_CHECK_MAX_ATTEMPTS: u32 = 3;
pub const DEFAULT_CHECK_RETRY_BACKOFF_SECONDS: u64 = 2;
pub const MAX_DU_OUTPUT_BYTES: usize = 64 * 1024;
pub const MAX_DU_STDERR_BYTES: usize = 16 * 1024;

const SUCCESS_ARTIFACTS: &[&str] = &[
    "result.json",
    "builder-evidence.json",
    "check-result.json",
    "sbom.cdx.json",
    "sbom-digest.json",
    "closure.json",
    "license-inventory.json",
    "fetch-result.json",
];

/// Parse one complete `du -skc` document.
///
/// The output must contain a total and exactly the expected path rows. Any
/// missing, extra, malformed or negative row is an incomplete scan.
pub fn parse_du(output: &str, expected_paths: &[String]) -> Option<u64> {
    let mut total_kib: Option<u64> = None;
    let mut seen: HashSet<String> = HashSet::new();
    let mut lines = 0u32;
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (count, name) = line.split_once('\t')?;
        let kib = count.parse::<i64>().ok()?;
        if kib < 0 {
            return None;
        }
        lines += 1;
        let name = name.trim();
        if name == "total" {
            total_kib = Some(kib as u64);
        } else {
            seen.insert(name.to_owned());
        }
    }
    let total = total_kib?;
    let expected: HashSet<String> = expected_paths.iter().cloned().collect();
    if lines == 0 || seen != expected {
        return None;
    }
    total.checked_mul(1024)
}

fn normalize_paths(paths: impl IntoIterator<Item = PathBuf>) -> Option<Vec<String>> {
    let mut resolved: Vec<PathBuf> = Vec::new();
    for path in paths {
        let real = path::realpath(&path).ok()?;
        if !resolved.contains(&real) {
            resolved.push(real);
        }
    }
    let keep: Vec<String> = resolved
        .iter()
        .filter(|path| {
            !resolved
                .iter()
                .any(|other| other != *path && path.starts_with(other))
        })
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    Some(keep)
}

fn run_du(paths: &[String], timeout: Duration) -> (i32, String, bool) {
    let mut argv = vec!["du".to_owned(), "-skc".to_owned(), "--".to_owned()];
    argv.extend(paths.iter().cloned());
    let captured = run_captured(&CommandSpec {
        argv: &argv,
        cwd: None,
        env: None,
        timeout: timeout.max(Duration::from_secs(1)),
        limits: CaptureLimits {
            stdout: MAX_DU_OUTPUT_BYTES,
            stderr: MAX_DU_STDERR_BYTES,
            stderr_retain_tail: false,
            ..CaptureLimits::default()
        },
    });
    match captured {
        Ok(captured) if !captured.timed_out && !captured.stdout_truncated => (
            captured.returncode,
            String::from_utf8_lossy(&captured.stdout).into_owned(),
            true,
        ),
        Ok(_) | Err(_) => (1, String::new(), false),
    }
}

/// Return `(observed_bytes, complete)` using a complete `du -skc`.
pub fn directory_usage_bytes(
    paths: impl IntoIterator<Item = PathBuf>,
    timeout: Duration,
) -> (u64, bool) {
    let Some(resolved) = normalize_paths(paths) else {
        return (0, false);
    };
    if resolved.is_empty() {
        return (0, false);
    }
    let (returncode, stdout, drained) = run_du(&resolved, timeout);
    if returncode != 0 || !drained {
        return (0, false);
    }
    match parse_du(&stdout, &resolved) {
        Some(bytes) => (bytes, true),
        None => (0, false),
    }
}

/// A frozen per-operation disk bound over cache/store/workspace paths.
#[derive(Debug, Clone)]
pub struct DiskBudget {
    limit_mib: u32,
    limit_bytes: u64,
    paths: Vec<PathBuf>,
    baseline_bytes: u64,
    timeout: Duration,
    interval: Duration,
    retry_backoff: Duration,
}

impl DiskBudget {
    pub fn new(limit_mib: u32, paths: Vec<PathBuf>) -> Self {
        Self {
            limit_mib,
            limit_bytes: u64::from(limit_mib) * 1024 * 1024,
            paths,
            baseline_bytes: 0,
            timeout: Duration::from_secs(DU_TIMEOUT_SECONDS),
            interval: Duration::from_secs(DEFAULT_SAMPLE_INTERVAL_SECONDS),
            retry_backoff: Duration::from_secs(DEFAULT_CHECK_RETRY_BACKOFF_SECONDS),
        }
    }

    /// Exclude pre-existing shared-cache bytes (for example the builder image's
    /// warm Nix store) from the per-operation growth bound.
    pub fn with_baseline(mut self, baseline_bytes: u64) -> Self {
        self.baseline_bytes = baseline_bytes;
        self
    }

    pub fn with_timing(
        mut self,
        timeout: Duration,
        interval: Duration,
        retry_backoff: Duration,
    ) -> Self {
        self.timeout = timeout;
        self.interval = interval;
        self.retry_backoff = retry_backoff;
        self
    }

    pub const fn limit_mib(&self) -> u32 {
        self.limit_mib
    }

    pub const fn interval(&self) -> Duration {
        self.interval
    }

    pub const fn retry_backoff(&self) -> Duration {
        self.retry_backoff
    }

    pub fn usage(&self) -> (u64, bool) {
        let (used, complete) = directory_usage_bytes(self.paths.clone(), self.timeout);
        (used.saturating_sub(self.baseline_bytes), complete)
    }

    pub fn check(&self) -> Result<(), EnvironmentError> {
        let mut last_used = 0u64;
        for attempt in 0..DISK_CHECK_MAX_ATTEMPTS {
            let (used, complete) = self.usage();
            last_used = used;
            if complete {
                if used > self.limit_bytes {
                    return Err(builder_error(
                        EnvironmentBlockerCode::EnvironmentResourceLimit,
                        format!(
                            "observed builder disk usage {used} bytes exceeds the frozen {} MiB bound; exact=false",
                            self.limit_mib
                        ),
                    ));
                }
                return Ok(());
            }
            if attempt + 1 < DISK_CHECK_MAX_ATTEMPTS && !self.retry_backoff.is_zero() {
                std::thread::sleep(self.retry_backoff);
            }
        }
        Err(builder_error(
            EnvironmentBlockerCode::EnvironmentResourceLimit,
            format!(
                "the builder could not complete the du disk scan after {DISK_CHECK_MAX_ATTEMPTS} attempts (last observed {last_used} bytes); the frozen disk bound cannot be verified (exact=false)"
            ),
        ))
    }

    pub fn failure_record(&self, phase: &str, observed_bytes: u64, complete: bool) -> Value {
        let observed_mib = (observed_bytes as f64 / (1024.0 * 1024.0) * 1000.0).round() / 1000.0;
        json!({
            "schemaVersion": 1,
            "phase": phase,
            "planDiskMiB": self.limit_mib,
            "observedBytes": observed_bytes,
            "observedMiB": observed_mib,
            "enforcement": "DU_SKC_RUNTIME_SAMPLER",
            "exact": false,
            "sampleComplete": complete,
            "exceeded": !complete || observed_bytes > self.limit_bytes,
        })
    }
}

/// Build the budget from the frozen resource policy and the three mounts.
pub fn builder_disk_budget(
    resources: &ResourceLimits,
    run_dir: &Path,
    workspace: &Path,
) -> DiskBudget {
    let nix_store =
        std::env::var("FACTORY_ENVIRONMENT_NIX_STORE").unwrap_or_else(|_| "/nix".to_owned());
    let mut paths = vec![run_dir.to_path_buf(), workspace.to_path_buf()];
    let mut baseline_bytes = 0u64;
    if !nix_store.is_empty() {
        let nix_store_path = PathBuf::from(nix_store);
        if nix_store_path.exists() {
            let (used, complete) = directory_usage_bytes(
                vec![nix_store_path.clone()],
                Duration::from_secs(DU_TIMEOUT_SECONDS),
            );
            if complete {
                baseline_bytes = used;
            }
        }
        paths.push(nix_store_path);
    }
    DiskBudget::new(resources.disk_mib, paths).with_baseline(baseline_bytes)
}

/// Remove every stale success artifact from the run and output directories.
pub fn purge_success(run_dir: &Path, output_dir: &Path) -> io::Result<()> {
    for base in [run_dir, output_dir] {
        for name in SUCCESS_ARTIFACTS {
            remove_if_present(&base.join(name))?;
            remove_if_present(&base.join(format!("check-{name}")))?;
            remove_if_present(&base.join(format!("final-{name}")))?;
        }
    }
    Ok(())
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Write a typed disk failure to both the run and output directories.
pub fn write_failure(
    run_dir: &Path,
    output_dir: &Path,
    phase: &str,
    code: EnvironmentBlockerCode,
    message: &str,
    name: &str,
) -> io::Result<Value> {
    let usage_path = run_dir.join("disk-usage.json");
    let disk_usage: Value = if usage_path.is_file() {
        let text = fs::read_to_string(&usage_path)?;
        serde_json::from_str(&text).map_err(io::Error::other)?
    } else {
        Value::Object(Default::default())
    };
    let failure = json!({
        "schemaVersion": 1,
        "status": "FAILED",
        "phase": phase,
        "blocker": {"code": code.as_str(), "message": message},
        "diskUsage": disk_usage,
    });
    for base in [run_dir, output_dir] {
        fs::create_dir_all(base)?;
        write_json(&base.join(name), &failure, 0o600)?;
    }
    Ok(failure)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("factory-builder-disk-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).expect("test directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn pre_existing_store_usage_is_subtracted_from_budget() {
        let directory = TestDir::new();
        fs::write(
            directory.path().join("warm-store"),
            vec![0u8; 2 * 1024 * 1024],
        )
        .unwrap();
        let (baseline, complete) = directory_usage_bytes(
            vec![directory.path().to_path_buf()],
            Duration::from_secs(30),
        );
        assert!(complete);
        let budget =
            DiskBudget::new(1, vec![directory.path().to_path_buf()]).with_baseline(baseline);
        assert!(budget.check().is_ok());
        fs::write(
            directory.path().join("new-output"),
            vec![0u8; 2 * 1024 * 1024],
        )
        .unwrap();
        let error = budget.check().unwrap_err();
        assert_eq!(error.code, EnvironmentBlockerCode::EnvironmentResourceLimit);
    }

    #[test]
    fn parse_du_requires_total_and_every_expected_path() {
        let expected = vec!["/cache".to_owned(), "/nix".to_owned()];
        assert_eq!(
            parse_du("10\t/cache\n20\t/nix\n30\ttotal\n", &expected),
            Some(30 * 1024)
        );
        assert_eq!(parse_du("10\t/cache\n20\t/nix\n", &expected), None);
        assert_eq!(
            parse_du("10\t/cache\n20\t/nix\n30\ttotal\n1\t/extra\n", &expected),
            None
        );
        assert_eq!(parse_du("-1\t/cache\n-1\ttotal\n", &expected), None);
        assert_eq!(parse_du("garbage\n", &expected), None);
    }

    #[test]
    fn directory_usage_is_complete_for_a_real_directory() {
        let directory = TestDir::new();
        fs::write(directory.path().join("file"), vec![0u8; 4096]).unwrap();
        let (used, complete) = directory_usage_bytes(
            vec![directory.path().to_path_buf()],
            Duration::from_secs(30),
        );
        assert!(complete);
        assert!(used >= 4096);
    }

    #[test]
    fn missing_path_is_an_incomplete_scan() {
        let directory = TestDir::new();
        let (_, complete) = directory_usage_bytes(
            vec![directory.path().join("missing")],
            Duration::from_secs(30),
        );
        assert!(!complete);
    }

    #[test]
    fn failure_record_matches_the_python_shape() {
        let budget = DiskBudget::new(1, Vec::new());
        let observed = 2 * 1024 * 1024;
        let record = budget.failure_record("pre-build", observed, true);
        assert_eq!(record["schemaVersion"], 1);
        assert_eq!(record["phase"], "pre-build");
        assert_eq!(record["planDiskMiB"], 1);
        assert_eq!(record["observedBytes"], observed);
        assert_eq!(record["observedMiB"], 2.0);
        assert_eq!(record["enforcement"], "DU_SKC_RUNTIME_SAMPLER");
        assert_eq!(record["exact"], false);
        assert_eq!(record["sampleComplete"], true);
        assert_eq!(record["exceeded"], true);
    }

    fn seed(base: &Path) {
        fs::create_dir_all(base).unwrap();
        for (name, body) in [
            ("result.json", r#"{"status":"SUCCEEDED"}"#),
            ("builder-evidence.json", r#"{"status":"SUCCEEDED"}"#),
            ("check-result.json", r#"{"status":"PASSED"}"#),
            ("sbom.cdx.json", "{}"),
            ("closure.json", "{}"),
        ] {
            fs::write(base.join(name), body).unwrap();
        }
    }

    #[test]
    fn precheck_overflow_purges_existing_success() {
        let directory = TestDir::new();
        let run = directory.path().join("run");
        let output = directory.path().join("output");
        seed(&run);
        seed(&output);
        fs::write(
            run.join("disk-usage.json"),
            r#"{"exceeded": true, "planDiskMiB": 1, "observedKiB": 2048}"#,
        )
        .unwrap();
        purge_success(&run, &output).unwrap();
        write_failure(
            &run,
            &output,
            "pre-build",
            EnvironmentBlockerCode::EnvironmentResourceLimit,
            "observed builder disk usage exceeds the frozen disk bound",
            "disk-failure.json",
        )
        .unwrap();
        for base in [&run, &output] {
            assert!(!base.join("result.json").exists());
            assert!(!base.join("builder-evidence.json").exists());
            assert!(!base.join("check-result.json").exists());
            assert!(!base.join("sbom.cdx.json").exists());
            let failure: Value =
                serde_json::from_str(&fs::read_to_string(base.join("disk-failure.json")).unwrap())
                    .unwrap();
            assert_eq!(failure["status"], "FAILED");
            assert_eq!(failure["blocker"]["code"], "ENVIRONMENT_RESOURCE_LIMIT");
        }
        assert!(run.join("disk-usage.json").exists());
    }

    #[test]
    fn check_overflow_leaves_no_passed_artifact() {
        let directory = TestDir::new();
        let run = directory.path().join("run");
        let output = directory.path().join("output");
        seed(&run);
        seed(&output);
        fs::write(run.join("check-result.json"), r#"{"status":"PASSED"}"#).unwrap();
        fs::write(output.join("check-result.json"), r#"{"status":"PASSED"}"#).unwrap();
        purge_success(&run, &output).unwrap();
        write_failure(
            &run,
            &output,
            "post-check",
            EnvironmentBlockerCode::EnvironmentResourceLimit,
            "observed builder disk usage exceeds the frozen disk bound",
            "disk-failure.json",
        )
        .unwrap();
        for base in [&run, &output] {
            assert!(!base.join("check-result.json").exists());
            assert!(!base.join("result.json").exists());
            assert!(base.join("disk-failure.json").exists());
        }
    }
}
