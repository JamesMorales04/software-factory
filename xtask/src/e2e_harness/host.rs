//! Compose/Podman host boundary for the Rust E2E harness.
//!
//! Every mutating command is scoped to one dedicated Compose project and one
//! owned run directory. The module does not expose a generic Podman API.

#![allow(dead_code)] // Parity surface ported incrementally; unused helpers are exercised by focused tests and the next milestone.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::common::{
    CommandOutput, CommandRunner, Config, Result, RunRequest, canonical_under, ensure_dir, log,
    now_utc, read_json, redact_text, remove_known_child, require_owned_run, set_mode, tail,
    write_json,
};

pub const COMPOSE_FILES: &[&str] = &["compose.yaml", "compose.e2e.yaml"];
pub const PREBUILD_SCHEMA: &str = "factory-e2e-prebuild-v1";
pub const SNAPSHOT_SCHEMA: &str = "factory-e2e-volume-snapshot-v1";
pub const MAX_SNAPSHOT_INDEX_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_SNAPSHOT_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024 * 1024;

#[derive(Clone, Copy)]
pub struct Host<'a> {
    pub config: &'a Config,
    pub runner: &'a dyn CommandRunner,
}

impl<'a> Host<'a> {
    pub fn new(config: &'a Config, runner: &'a dyn CommandRunner) -> Self {
        Self { config, runner }
    }

    fn identity(&self) -> (u32, u32) {
        super::common::host_identity()
    }

    fn base_env(&self) -> BTreeMap<String, String> {
        let mut env = self.config.environment();
        let (uid, gid) = self.identity();
        env.insert("DEV_UID".into(), uid.to_string());
        env.insert("DEV_GID".into(), gid.to_string());
        env
    }

    fn commands_log(&self) -> PathBuf {
        self.config.artifacts_dir.join("logs").join("commands.log")
    }

    fn operation_timeout(&self) -> Option<Duration> {
        Some(self.config.operation_timeout)
    }

    pub fn compose(&self, arguments: &[String], log_name: Option<&str>) -> Result<CommandOutput> {
        let mut args = vec![
            "compose".to_string(),
            "-p".to_string(),
            self.config.project.clone(),
        ];
        for file in COMPOSE_FILES {
            args.push("-f".into());
            args.push((*file).to_string());
        }
        args.extend(arguments.iter().cloned());
        let log_path = log_name.map(|name| {
            self.config
                .artifacts_dir
                .join("logs")
                .join(format!("{name}.log"))
        });
        let mut request = RunRequest::new("podman", &self.config.root, "podman compose")
            .args(args)
            .envs(self.base_env())
            .timeout(self.config.operation_timeout.max(Duration::from_secs(1)));
        if let Some(path) = log_path {
            request = request.log(&path);
        }
        let result = self.runner.run(&request)?;
        self.record_command(&request, &result)?;
        Ok(result)
    }

    pub fn compose_checked(
        &self,
        arguments: &[String],
        log_name: Option<&str>,
    ) -> Result<CommandOutput> {
        let result = self.compose(arguments, log_name)?;
        if result.timed_out || !result.success {
            return Err(format!(
                "command failed ({:?}, timed_out={}): {}\nstdout:\n{}\nstderr:\n{}",
                result.code,
                result.timed_out,
                render_podman_compose(arguments),
                tail(&result.stdout, 4000),
                tail(&result.stderr, 4000)
            ));
        }
        Ok(result)
    }

    fn record_command(&self, request: &RunRequest, result: &CommandOutput) -> Result<()> {
        let path = self.commands_log();
        ensure_dir(
            path.parent()
                .ok_or_else(|| "commands log has no parent".to_string())?,
        )?;
        let mut existing = fs::read_to_string(&path).unwrap_or_default();
        existing.push_str(&format!(
            "\n$ {}\n{}\n{}\nexit={:?} timed_out={}\n",
            request.rendered(),
            tail(&result.stdout, 4000),
            tail(&result.stderr, 4000),
            result.code,
            result.timed_out
        ));
        fs::write(&path, existing)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))
    }

    pub fn podman(&self, arguments: &[String], label: &str) -> Result<CommandOutput> {
        let request = RunRequest::new("podman", &self.config.root, label)
            .args(arguments.to_vec())
            .envs(self.base_env());
        self.runner.run(&request)
    }

    pub fn podman_timeout(
        &self,
        arguments: &[String],
        label: &str,
        timeout: Duration,
    ) -> Result<CommandOutput> {
        let request = RunRequest::new("podman", &self.config.root, label)
            .args(arguments.to_vec())
            .envs(self.base_env())
            .timeout(timeout);
        self.runner.run(&request)
    }

    pub fn down(&self, volumes: bool) -> Result<CommandOutput> {
        let mut arguments = vec!["down".to_string()];
        if volumes {
            arguments.push("-v".into());
        }
        self.compose(&arguments, Some("compose-down"))
    }

    pub fn stop(&self) -> Result<CommandOutput> {
        self.compose(&["stop".to_string()], Some("compose-stop"))
    }

    pub fn container_state(&self, service: &str) -> Result<Option<(String, i32)>> {
        let name = self.service_container(service)?;
        if name.is_empty() {
            return Ok(None);
        }
        let inspected = self.podman_timeout(
            &[
                "inspect".into(),
                "--format".into(),
                "{{.State.Status}} {{.State.ExitCode}}".into(),
                name,
            ],
            "podman inspect",
            Duration::from_secs(30),
        )?;
        let parts = inspected.stdout.split_whitespace().collect::<Vec<_>>();
        if parts.len() != 2 {
            return Ok(None);
        }
        let code = parts[1].parse::<i32>().unwrap_or(-1);
        Ok(Some((parts[0].to_string(), code)))
    }

    pub fn service_container(&self, service: &str) -> Result<String> {
        let filter = format!("label=com.docker.compose.project={}", self.config.project);
        let result = self.podman_timeout(
            &[
                "ps".into(),
                "-a".into(),
                "--filter".into(),
                filter,
                "--format".into(),
                "{{.Names}}".into(),
            ],
            "podman ps",
            Duration::from_secs(30),
        )?;
        if !result.success {
            return Err(format!("podman ps failed: {}", tail(&result.stderr, 2000)));
        }
        for name in result.stdout.lines() {
            let name = name.trim();
            if !name.is_empty() && name.contains(&format!("_{service}_")) {
                return Ok(name.to_string());
            }
        }
        Ok(String::new())
    }

    pub fn core_container(&self) -> Result<String> {
        let filter = format!("label=com.docker.compose.project={}", self.config.project);
        let result = self.podman_timeout(
            &[
                "ps".into(),
                "--filter".into(),
                filter,
                "--filter".into(),
                "label=com.docker.compose.service=core".into(),
                "--format".into(),
                "{{.Names}}".into(),
            ],
            "podman ps core",
            Duration::from_secs(30),
        )?;
        Ok(result
            .stdout
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default()
            .to_string())
    }

    pub fn exec_service(
        &self,
        service: &str,
        arguments: &[String],
        check: bool,
    ) -> Result<CommandOutput> {
        let container = self.service_container(service)?;
        if container.is_empty() {
            return Err(format!("{service} container is not present"));
        }
        let mut args = vec!["exec".to_string(), container];
        args.extend(arguments.iter().cloned());
        let result = self.podman_timeout(&args, "podman exec", self.config.operation_timeout)?;
        if check && !result.success {
            return Err(format!(
                "{service} exec failed: {}",
                tail(&result.stderr, 4000)
            ));
        }
        Ok(result)
    }

    pub fn exec_core(&self, arguments: &[String], check: bool) -> Result<CommandOutput> {
        let core = self.core_container()?;
        if core.is_empty() {
            return Err("Core container is not present".into());
        }
        let mut args = vec!["exec".to_string(), core];
        args.extend(arguments.iter().cloned());
        let result =
            self.podman_timeout(&args, "podman exec core", self.config.operation_timeout)?;
        if check && !result.success {
            return Err(format!(
                "podman exec {} failed ({:?}): {}",
                arguments.join(" "),
                result.code,
                tail(&result.stderr, 4000)
            ));
        }
        Ok(result)
    }

    pub fn wait_oneshot(&self, service: &str, timeout: Option<Duration>) -> Result<()> {
        let deadline = timeout.map(|timeout| Instant::now() + timeout);
        loop {
            let state = self.container_state(service)?;
            let Some((status, code)) = state else {
                return Err(format!("prerequisite {service} container is missing"));
            };
            if status == "exited" {
                if code == 0 {
                    return Ok(());
                }
                return Err(format!(
                    "prerequisite {service} exited with {code} instead of 0"
                ));
            }
            if let Some(deadline) = deadline
                && Instant::now() >= deadline
            {
                return Err(format!(
                    "prerequisite {service} did not finish: {status}:{code}"
                ));
            }
            thread::sleep(Duration::from_millis(500));
        }
    }

    pub fn wait_service(&self, service: &str, url: &str, timeout: Option<Duration>) -> Result<()> {
        self.wait_exec(service, url, timeout, true)
    }

    pub fn wait_core(&self, url: &str, timeout: Option<Duration>) -> Result<()> {
        self.wait_exec("core", url, timeout, false)
    }

    fn wait_exec(
        &self,
        service: &str,
        url: &str,
        timeout: Option<Duration>,
        use_service: bool,
    ) -> Result<()> {
        let deadline = timeout.map(|timeout| Instant::now() + timeout);
        let mut last_error: String;
        let mut last_heartbeat = Instant::now();
        loop {
            let arguments = vec!["curl".into(), "-fsS".into(), url.to_string()];
            let result = if use_service {
                self.exec_service(service, &arguments, true)
            } else {
                self.exec_core(&arguments, true)
            };
            match result {
                Ok(_) => return Ok(()),
                Err(error) => last_error = error,
            }
            if let Some(deadline) = deadline
                && Instant::now() >= deadline
            {
                return Err(format!(
                    "{service} did not become ready at {url}: {last_error}"
                ));
            }
            if last_heartbeat.elapsed() >= Duration::from_secs(30) {
                log(&format!(
                    "waiting for {service} {url}: activity=undetermined last_error={last_error}"
                ));
                last_heartbeat = Instant::now();
            }
            thread::sleep(Duration::from_millis(500));
        }
    }

    fn compose_build_plan(&self) -> Result<BTreeMap<String, (String, bool)>> {
        let result = self.compose_checked(&["config".to_string()], Some("compose-config"))?;
        let mut plan = BTreeMap::new();
        let mut in_services = false;
        let mut current: Option<String> = None;
        for line in result.stdout.lines() {
            if line == "services:" {
                in_services = true;
                continue;
            }
            if !in_services {
                continue;
            }
            if !line.is_empty() && !line.starts_with(' ') {
                break;
            }
            if let Some(service) = line
                .strip_prefix("  ")
                .map(|value| value.split(':').next().unwrap_or_default())
                .filter(|value| {
                    !value.is_empty()
                        && value
                            .chars()
                            .all(|ch| ch.is_ascii_alphanumeric() || "_.-".contains(ch))
                })
            {
                current = Some(service.to_string());
                plan.insert(service.to_string(), (String::new(), false));
                continue;
            }
            let Some(service) = current.as_ref() else {
                continue;
            };
            let trimmed = line.trim_start();
            if trimmed.starts_with("build:") {
                plan.get_mut(service).expect("service").1 = true;
            } else if let Some(value) = trimmed.strip_prefix("image:") {
                plan.get_mut(service).expect("service").0 =
                    value.trim().trim_matches('"').to_string();
            }
        }
        if plan.is_empty() {
            return Err("Compose reported no services".into());
        }
        Ok(plan)
    }

    pub fn prebuild_sequential(&self) -> Result<Value> {
        let plan = self.compose_build_plan()?;
        let built_services = plan
            .iter()
            .filter(|(_, (_, build))| *build)
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>();
        let upstream = plan
            .iter()
            .filter(|(_, (image, build))| !*build && !image.is_empty())
            .map(|(name, (image, _))| (name.clone(), Value::String(image.clone())))
            .collect::<serde_json::Map<_, _>>();
        if built_services.is_empty() {
            return Err("Compose reported no candidate-built services".into());
        }
        if !super::common::git_status(&self.config.root)?.is_empty() {
            return Err(
                "refusing to build bindings from a dirty worktree: commit or use a clean \
                 candidate checkout so the source SHA and tree identify the compiled images"
                    .into(),
            );
        }
        let candidate = super::common::git_head(&self.config.root)?;
        let tree = super::common::git_tree(&self.config.root)?;
        for (index, service) in built_services.iter().enumerate() {
            log(&format!(
                "sequential prebuild {}/{}: {service}",
                index + 1,
                built_services.len()
            ));
            let log_path = self
                .config
                .artifacts_dir
                .join("logs")
                .join(format!("build-{:02}-{service}.log", index + 1));
            let mut request = RunRequest::new("podman", &self.config.root, "podman compose build")
                .args(
                    [
                        "compose".to_string(),
                        "-p".to_string(),
                        self.config.project.clone(),
                        "-f".to_string(),
                        COMPOSE_FILES[0].to_string(),
                        "-f".to_string(),
                        COMPOSE_FILES[1].to_string(),
                        "build".to_string(),
                        service.clone(),
                    ]
                    .to_vec(),
                )
                .envs(self.base_env())
                .log(&log_path);
            if let Some(timeout) = self.config.run_timeout {
                request = request.timeout(timeout);
            }
            let result = self.runner.run(&request)?;
            if !result.success {
                return Err(format!(
                    "sequential build failed for {service} ({:?}); log={}",
                    result.code,
                    log_path.display()
                ));
            }
        }
        let images = built_services
            .iter()
            .filter_map(|service| {
                let image = &plan.get(service).expect("service").0;
                (!image.is_empty()).then_some(image.clone())
            })
            .collect::<BTreeSet<_>>();
        if images.is_empty() {
            return Err("candidate-built services declare no image names".into());
        }
        let listed = self.podman_timeout(
            &[
                "images".into(),
                "--format".into(),
                "{{.Repository}}:{{.Tag}} {{.ID}}".into(),
            ],
            "podman images",
            Duration::from_secs(60),
        )?;
        if !listed.success {
            return Err(format!(
                "cannot list images: {}",
                tail(&listed.stderr, 4000)
            ));
        }
        let mut observed = BTreeMap::new();
        for line in listed.stdout.lines() {
            let parts = line.split_whitespace().collect::<Vec<_>>();
            if parts.len() == 2 {
                observed.insert(parts[0].to_string(), parts[1].to_string());
                if let Some(short) = parts[0].strip_prefix("localhost/") {
                    observed.insert(short.to_string(), parts[1].to_string());
                }
            }
        }
        let missing = images
            .iter()
            .filter(|image| !observed.contains_key(*image))
            .cloned()
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            return Err(format!(
                "sequential prebuild did not produce every Compose image: {}",
                missing.join(", ")
            ));
        }
        let images = images
            .into_iter()
            .map(|image| {
                (
                    image.clone(),
                    Value::String(observed.get(&image).expect("observed").clone()),
                )
            })
            .collect::<serde_json::Map<_, _>>();
        let binding = serde_json::json!({
            "schema": PREBUILD_SCHEMA,
            "candidateSha": candidate,
            "candidateTree": tree,
            "createdAt": now_utc(),
            "services": built_services,
            "images": images,
            "upstreamImages": upstream,
        });
        write_json(&self.config.run_dir.join("prebuilt.json"), &binding)?;
        Ok(binding)
    }

    pub fn verify_prebuilt_binding(&self) -> Result<()> {
        let path = self.config.run_dir.join("prebuilt.json");
        if !path.is_file() {
            return Err(
                "refusing --no-build: no candidate-bound prebuild record exists; run the \
                 sequential prebuild first"
                    .into(),
            );
        }
        let binding = read_json(&path)?;
        if binding.get("schema").and_then(Value::as_str) != Some(PREBUILD_SCHEMA) {
            return Err("refusing --no-build: prebuild record has an unknown schema".into());
        }
        if !super::common::git_status(&self.config.root)?.is_empty() {
            return Err("refusing --no-build from a dirty worktree".into());
        }
        let candidate = super::common::git_head(&self.config.root)?;
        let tree = super::common::git_tree(&self.config.root)?;
        if binding.get("candidateSha").and_then(Value::as_str) != Some(candidate.as_str())
            || binding.get("candidateTree").and_then(Value::as_str) != Some(tree.as_str())
        {
            return Err(format!(
                "refusing --no-build: prebuild images are not bound to the current candidate \
                 ({}/{:?} != {candidate}/{tree})",
                binding
                    .get("candidateSha")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                binding.get("candidateTree").and_then(Value::as_str)
            ));
        }
        let listed = self.podman_timeout(
            &[
                "images".into(),
                "--format".into(),
                "{{.Repository}}:{{.Tag}} {{.ID}}".into(),
            ],
            "podman images",
            Duration::from_secs(60),
        )?;
        let mut observed = BTreeMap::new();
        for line in listed.stdout.lines() {
            let parts = line.split_whitespace().collect::<Vec<_>>();
            if parts.len() == 2 {
                observed.insert(parts[0].to_string(), parts[1].to_string());
                if let Some(short) = parts[0].strip_prefix("localhost/") {
                    observed.insert(short.to_string(), parts[1].to_string());
                }
            }
        }
        if let Some(images) = binding.get("images").and_then(Value::as_object) {
            for (image, digest) in images {
                let digest = digest.as_str().unwrap_or_default();
                if observed.get(image).map(String::as_str) != Some(digest) {
                    return Err(format!(
                        "refusing --no-build: image {image} is not the built digest {digest}"
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn up(&self, build: bool, services: &[String]) -> Result<()> {
        if build {
            self.prebuild_sequential()?;
        } else {
            self.verify_prebuilt_binding()?;
        }
        let mut arguments = vec!["up".to_string(), "-d".to_string(), "--no-build".to_string()];
        arguments.extend(services.iter().cloned());
        let mut request = RunRequest::new("podman", &self.config.root, "podman compose up")
            .args(
                [
                    "compose".to_string(),
                    "-p".to_string(),
                    self.config.project.clone(),
                    "-f".to_string(),
                    COMPOSE_FILES[0].to_string(),
                    "-f".to_string(),
                    COMPOSE_FILES[1].to_string(),
                ]
                .into_iter()
                .chain(arguments.iter().cloned())
                .collect::<Vec<_>>(),
            )
            .envs(self.base_env())
            .log(&self.config.artifacts_dir.join("logs/compose-up.log"));
        if let Some(timeout) = self.config.run_timeout {
            request = request.timeout(timeout);
        }
        let result = self.runner.run(&request)?;
        self.record_command(&request, &result)?;
        if !result.success {
            return Err(format!(
                "Compose up failed ({:?})\nstdout:\n{}\nstderr:\n{}",
                result.code,
                tail(&result.stdout, 4000),
                tail(&result.stderr, 4000)
            ));
        }
        Ok(())
    }

    pub fn declared_volume_names(&self) -> Result<Option<BTreeSet<String>>> {
        let result = self.compose(&["config".to_string()], Some("compose-config"))?;
        if !result.success {
            return Ok(None);
        }
        let mut names = BTreeSet::new();
        let mut in_volumes = false;
        for line in result.stdout.lines() {
            if line == "volumes:" {
                in_volumes = true;
                continue;
            }
            if !in_volumes {
                continue;
            }
            if !line.is_empty() && !line.starts_with(' ') {
                break;
            }
            if let Some(value) = line.strip_prefix("  ") {
                let name = value.split(':').next().unwrap_or_default();
                if !name.is_empty()
                    && name
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || "_.-".contains(ch))
                {
                    names.insert(format!("{}_{}", self.config.project, name));
                }
            }
        }
        Ok((!names.is_empty()).then_some(names))
    }

    pub fn volume_names(&self) -> Result<Vec<String>> {
        let filter = format!("label=com.docker.compose.project={}", self.config.project);
        let result = self.podman_timeout(
            &[
                "volume".into(),
                "ls".into(),
                "--filter".into(),
                filter,
                "--format".into(),
                "{{.Name}}".into(),
            ],
            "podman volume ls",
            Duration::from_secs(30),
        )?;
        Ok(result
            .stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect())
    }

    pub fn snapshot_volumes(&self) -> Result<Value> {
        super::common::require_non_root_identity()?;
        super::common::validate_run_root(&self.config.run_dir, &super::common::e2e_run_root())?;
        require_owned_run(self.config)?;
        ensure_dir(&self.config.run_dir)?;
        set_mode(&self.config.run_dir, 0o700)?;
        let directory = ensure_dir(&self.config.snapshot_dir)?;
        set_mode(&directory, 0o700)?;
        canonical_under(&directory, &self.config.run_dir, "snapshot directory")?;
        let volumes = self.volume_names()?;
        if volumes.is_empty() {
            return Err("cannot snapshot: no Compose volumes were found".into());
        }
        let credential_volumes = volumes
            .iter()
            .filter(|volume| snapshot_volume_may_contain_credentials(volume))
            .cloned()
            .collect::<Vec<_>>();
        if !credential_volumes.is_empty() && !self.config.allow_credential_snapshot {
            return Err("snapshot would capture credential-bearing volumes; pass \
                 --acknowledge-credential-snapshot after reviewing the project"
                .into());
        }
        let expected = self.declared_volume_names()?.ok_or_else(|| {
            "cannot snapshot: the Compose volume declaration is unavailable".to_string()
        })?;
        let observed = volumes.iter().cloned().collect::<BTreeSet<_>>();
        if observed != expected {
            return Err(format!(
                "cannot snapshot: live volumes do not match the exact Compose declaration; \
                 live={volumes:?}, expected={expected:?}"
            ));
        }
        let stopped = self.stop()?;
        if stopped.timed_out || !stopped.success {
            return Err(format!(
                "cannot snapshot: Compose stop failed ({:?}, timed_out={}); no index was written",
                stopped.code, stopped.timed_out
            ));
        }
        let mut entries = Vec::new();
        for volume in &volumes {
            let archive = directory.join(format!("{volume}.tar"));
            let result = self.podman_timeout(
                &[
                    "volume".into(),
                    "export".into(),
                    volume.clone(),
                    "--output".into(),
                    archive.to_string_lossy().into_owned(),
                ],
                "podman volume export",
                self.config.run_timeout.unwrap_or(Duration::from_secs(600)),
            )?;
            if !result.success {
                return Err(format!(
                    "failed to export volume {volume}: {}",
                    tail(&result.stderr, 4000)
                ));
            }
            let metadata = fs::metadata(&archive)
                .map_err(|error| format!("cannot stat snapshot archive: {error}"))?;
            if metadata.len() > MAX_SNAPSHOT_ARCHIVE_BYTES {
                return Err(format!(
                    "snapshot archive {volume} exceeds {MAX_SNAPSHOT_ARCHIVE_BYTES} bytes"
                ));
            }
            set_mode(&archive, 0o600)?;
            let inspected = self.podman_timeout(
                &["volume".into(), "inspect".into(), volume.clone()],
                "podman volume inspect",
                Duration::from_secs(30),
            )?;
            let labels = inspected
                .stdout
                .parse::<Value>()
                .ok()
                .and_then(|value| {
                    value
                        .as_array()
                        .and_then(|items| items.first())
                        .and_then(|item| item.get("Labels"))
                        .cloned()
                })
                .unwrap_or_else(|| Value::Object(Default::default()));
            entries.push(serde_json::json!({
                "name": volume,
                "archive": archive.file_name().and_then(|name| name.to_str()).unwrap_or_default(),
                "labels": labels,
            }));
        }
        let index = serde_json::json!({
            "schema": SNAPSHOT_SCHEMA,
            "createdAt": now_utc(),
            "project": self.config.project,
            "containsCredentials": !credential_volumes.is_empty(),
            "credentialVolumes": credential_volumes,
            "volumes": entries,
        });
        let index_path = directory.join("index.json");
        write_json(&index_path, &index)?;
        set_mode(&index_path, 0o600)?;
        Ok(index)
    }

    pub fn restore_volumes(&self) -> Result<Value> {
        super::common::require_non_root_identity()?;
        super::common::validate_run_root(&self.config.run_dir, &super::common::e2e_run_root())?;
        require_owned_run(self.config)?;
        let index_path = self.config.snapshot_dir.join("index.json");
        if let Ok(metadata) = fs::metadata(&index_path)
            && metadata.len() > MAX_SNAPSHOT_INDEX_BYTES
        {
            return Err(format!(
                "snapshot index exceeds {MAX_SNAPSHOT_INDEX_BYTES} bytes"
            ));
        }
        let index = read_json(&index_path)?;
        let contains_credentials = index
            .get("containsCredentials")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if contains_credentials && !self.config.allow_credential_restore {
            return Err(
                "snapshot contains or may contain credential-bearing volumes (a missing field is \
                 treated as true); pass --acknowledge-credential-restore after reviewing it"
                    .into(),
            );
        }
        let expected = self.declared_volume_names()?.ok_or_else(|| {
            "cannot restore: the exact Compose-declared volume set is unavailable; refusing to \
             tear down the current stack"
                .to_string()
        })?;
        let entries = validate_snapshot_index(self.config, &index, Some(&expected))?;
        for entry in &entries {
            // Validate the tar before the destructive down. Mixed ownership is
            // preserved by the --same-owner extraction below.
            self.validate_snapshot_archive(&entry.archive)?;
        }
        log(&format!(
            "restore: validated {} snapshot archives",
            entries.len()
        ));
        for entry in &entries {
            let name = entry.name.clone();
            let existing = self.podman_timeout(
                &["volume".into(), "inspect".into(), name.clone()],
                "podman volume inspect",
                Duration::from_secs(30),
            )?;
            if existing.success {
                let labels = existing
                    .stdout
                    .parse::<Value>()
                    .ok()
                    .and_then(|value| {
                        value
                            .as_array()
                            .and_then(|items| items.first())
                            .and_then(|item| item.get("Labels"))
                            .cloned()
                    })
                    .unwrap_or_else(|| Value::Object(Default::default()));
                let owner = labels
                    .get("com.docker.compose.project")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if owner != self.config.project {
                    return Err(format!(
                        "refusing to replace volume {name:?} with owner {owner:?}; expected {:?}",
                        self.config.project
                    ));
                }
            }
        }
        let down = self.compose(&["down".into(), "-v".into()], Some("restore-down"))?;
        if down.timed_out || !down.success {
            return Err(format!(
                "cannot restore: Compose down failed ({:?}, timed_out={}); no volume was created",
                down.code, down.timed_out
            ));
        }
        let mut created_volumes: Vec<String> = Vec::new();
        for entry in &entries {
            let existing = self.podman_timeout(
                &["volume".into(), "inspect".into(), entry.name.clone()],
                "podman volume inspect",
                Duration::from_secs(30),
            )?;
            if existing.success {
                self.rollback_restore_volumes(&created_volumes);
                return Err(format!(
                    "refusing to import into existing volume: {}",
                    entry.name
                ));
            }
            let mut create = vec![
                "volume".to_string(),
                "create".to_string(),
                entry.name.clone(),
            ];
            if let Some(labels) = entry.labels.as_object() {
                for (key, value) in labels {
                    create.push("--label".into());
                    create.push(format!("{key}={}", value.as_str().unwrap_or_default()));
                }
            }
            let created =
                self.podman_timeout(&create, "podman volume create", Duration::from_secs(30))?;
            if !created.success {
                self.rollback_restore_volumes(&created_volumes);
                return Err(format!(
                    "failed to create volume {}: {}",
                    entry.name,
                    tail(&created.stderr, 4000)
                ));
            }
            created_volumes.push(entry.name.clone());
            log(&format!(
                "restore: extracting {} from {}",
                entry.name,
                entry.archive.display()
            ));
            if let Err(error) = self.extract_snapshot_volume(&entry.name, &entry.archive) {
                self.rollback_restore_volumes(&created_volumes);
                return Err(error);
            }
        }
        log(&format!(
            "restore: imported {} volumes",
            created_volumes.len()
        ));
        Ok(index)
    }

    fn restore_tool_image(&self) -> Result<String> {
        super::common::validate_tool_image(
            &std::env::var("FACTORY_E2E_TOOL_IMAGE")
                .unwrap_or_else(|_| "localhost/software-factory-dev:local".into()),
        )
    }

    fn validate_snapshot_archive(&self, archive: &Path) -> Result<()> {
        let image = self.restore_tool_image()?;
        let result = self.podman_timeout(
            &[
                "run".into(),
                "--rm".into(),
                "--pull=never".into(),
                "--network".into(),
                "none".into(),
                "--read-only".into(),
                "--user".into(),
                "0:0".into(),
                "--cap-drop".into(),
                "ALL".into(),
                "--security-opt".into(),
                "no-new-privileges".into(),
                "--entrypoint".into(),
                "tar".into(),
                "-v".into(),
                format!("{}:/restore.tar:ro", archive.display()),
                image,
                "-tf".into(),
                "/restore.tar".into(),
            ],
            "podman restore archive check",
            Duration::from_secs(120),
        )?;
        if result.timed_out || !result.success {
            return Err(format!(
                "snapshot archive {} is not a readable tar: {}",
                archive.display(),
                tail(&result.stderr, 2000)
            ));
        }
        Ok(())
    }

    fn extract_snapshot_volume(&self, volume: &str, archive: &Path) -> Result<()> {
        let image = self.restore_tool_image()?;
        let result = self.podman_timeout(
            &[
                "run".into(),
                "--rm".into(),
                "--pull=never".into(),
                "--network".into(),
                "none".into(),
                "--read-only".into(),
                "--user".into(),
                "0:0".into(),
                "--cap-drop".into(),
                "ALL".into(),
                "--cap-add".into(),
                "CHOWN".into(),
                "--cap-add".into(),
                "DAC_OVERRIDE".into(),
                "--cap-add".into(),
                "FOWNER".into(),
                "--security-opt".into(),
                "no-new-privileges".into(),
                "--tmpfs".into(),
                "/tmp:rw,noexec,nosuid,size=16m".into(),
                "--entrypoint".into(),
                "/bin/sh".into(),
                "-v".into(),
                format!("{volume}:/target"),
                "-v".into(),
                format!("{}:/restore.tar:ro", archive.display()),
                image,
                "-c".into(),
                format!(
                    "tar --same-owner --preserve-permissions -xf /restore.tar -C /target && {}\
                     {{ tar --compare --same-owner -f /restore.tar -C /target > /tmp/compare.out 2>&1 || \
                     ! grep -v -e 'Mode differs' -e '^$' /tmp/compare.out | grep -q .; }}",
                    archive_first_owner(archive)?
                        .map(|(uid, gid)| format!("chown {uid}:{gid} /target && "))
                        .unwrap_or_default()
                ),
            ],
            "podman restore extract",
            self.config
                .run_timeout
                .unwrap_or(Duration::from_secs(600)),
        )?;
        if result.timed_out || !result.success {
            return Err(format!(
                "failed to extract snapshot into {volume}: {}",
                tail(&result.stderr, 4000)
            ));
        }
        Ok(())
    }

    fn rollback_restore_volumes(&self, volumes: &[String]) {
        for name in volumes.iter().rev() {
            match self.podman_timeout(
                &["volume".into(), "rm".into(), "--force".into(), name.clone()],
                "podman volume rm failed restore",
                Duration::from_secs(30),
            ) {
                Ok(output) if output.success => {}
                Ok(output) => log(&format!(
                    "restore rollback could not remove {name}: {}",
                    tail(&output.stderr, 2000)
                )),
                Err(error) => log(&format!("restore rollback failed for {name}: {error}")),
            }
        }
    }

    fn restore_volume_ownership(&self, volume: &str, uid: u32, gid: u32) -> Result<()> {
        let image = std::env::var("FACTORY_E2E_TOOL_IMAGE")
            .unwrap_or_else(|_| "localhost/software-factory-dev:local".into());
        let mount = format!("{volume}:/target");
        let owner = format!("{uid}:{gid}");
        let chown = self.podman_timeout(
            &[
                "run".into(),
                "--rm".into(),
                "--pull=never".into(),
                "--network".into(),
                "none".into(),
                "--read-only".into(),
                "--user".into(),
                "0:0".into(),
                "--cap-drop".into(),
                "ALL".into(),
                "--cap-add".into(),
                "CHOWN".into(),
                "--cap-add".into(),
                "DAC_OVERRIDE".into(),
                "--security-opt".into(),
                "no-new-privileges".into(),
                "-v".into(),
                mount.clone(),
                image.clone(),
                "chown".into(),
                "-R".into(),
                owner.clone(),
                "/target".into(),
            ],
            "podman restore ownership",
            self.config.run_timeout.unwrap_or(Duration::from_secs(600)),
        )?;
        if !chown.success {
            return Err(format!(
                "failed to restore ownership {owner} for {volume}: {}",
                tail(&chown.stderr, 4000)
            ));
        }
        let stat = self.podman_timeout(
            &[
                "run".into(),
                "--rm".into(),
                "--pull=never".into(),
                "--network".into(),
                "none".into(),
                "--read-only".into(),
                "--user".into(),
                "0:0".into(),
                "--cap-drop".into(),
                "ALL".into(),
                "--cap-add".into(),
                "DAC_OVERRIDE".into(),
                "--security-opt".into(),
                "no-new-privileges".into(),
                "-v".into(),
                mount,
                image,
                "stat".into(),
                "-c".into(),
                "%u:%g".into(),
                "/target".into(),
            ],
            "podman restore ownership check",
            Duration::from_secs(60),
        )?;
        if !stat.success || stat.stdout.trim() != owner {
            return Err(format!(
                "restored volume {volume} ownership is {:?}, expected {owner}",
                stat.stdout.trim()
            ));
        }
        Ok(())
    }

    pub fn cleanup(&self) -> Result<Value> {
        super::common::require_non_root_identity()?;
        super::common::validate_run_root(&self.config.run_dir, &super::common::e2e_run_root())?;
        if self.config.keep {
            log(&format!(
                "keeping run directory and stack: {}",
                self.config.run_dir.display()
            ));
            return Ok(serde_json::json!({
                "status": "KEPT",
                "detail": "containers and volumes retained by --keep",
                "snapshots": "KEPT",
            }));
        }
        if !self.config.run_marker_path().is_file() {
            log(&format!(
                "refusing destructive cleanup: no run ownership marker in {}",
                self.config.run_dir.display()
            ));
            return Ok(serde_json::json!({
                "status": "SKIPPED",
                "detail": "missing run ownership marker",
            }));
        }
        require_owned_run(self.config)?;
        let result = self.down(true);
        let (status, exit_code, stderr) = match result {
            Ok(output) if output.success => ("PASS", output.code.unwrap_or(0), String::new()),
            Ok(output) => ("FAIL", output.code.unwrap_or(1), tail(&output.stderr, 4000)),
            Err(error) => ("FAIL", 1, error),
        };
        for child in [
            self.config.git_dir(),
            self.config.model_dir(),
            self.config.run_dir.join("tmp"),
        ] {
            let _ = remove_known_child(&self.config.run_dir, &child);
        }
        let _ = fs::remove_file(self.config.cookie_jar());
        let snapshots = if status != "PASS" {
            // A failed stack teardown must not destroy the only evidence copy.
            "KEPT".to_string()
        } else if self.config.keep_snapshots || self.config.snapshot_dir == self.config.run_dir {
            "KEPT".to_string()
        } else if self.config.snapshot_dir.exists() {
            match super::common::remove_known_child(&self.config.run_dir, &self.config.snapshot_dir)
            {
                Ok(()) => "REMOVED".to_string(),
                Err(error) => return Err(format!("cleanup could not remove snapshots: {error}")),
            }
        } else {
            "ABSENT".to_string()
        };
        Ok(serde_json::json!({
            "status": status,
            "exitCode": exit_code,
            "stderr": stderr,
            "snapshots": snapshots,
        }))
    }

    pub fn capture_failure(&self, error: &str, services: &[&str]) -> Result<PathBuf> {
        let stamp = super::common::now_utc().replace([':', '.'], "");
        let directory = ensure_dir(
            &self
                .config
                .artifacts_dir
                .join("diagnostics")
                .join(format!("start-failure-{stamp}")),
        )?;
        let mut summary = serde_json::json!({
            "at": super::common::now_utc(),
            "error": redact_text(error),
            "project": self.config.project,
            "port": self.config.port,
            "candidateSha": super::common::git_output(&self.config.root, &["rev-parse", "HEAD"]),
            "candidateTree": super::common::git_output(&self.config.root, &["rev-parse", "HEAD^{tree}"]),
            "dirty": !super::common::git_status(&self.config.root).unwrap_or_default().is_empty(),
            "services": {},
        });
        if let Ok(output) = self.compose(&["ps".into(), "-a".into()], Some("compose-ps-failure")) {
            let path = directory.join("compose-ps.txt");
            fs::write(
                &path,
                redact_text(&format!(
                    "$ podman compose ps -a\n{}\n{}\n",
                    output.stdout, output.stderr
                )),
            )
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
            let _ = set_mode(&path, 0o600);
        }
        for service in services {
            let container = self.service_container(service).unwrap_or_default();
            let inspect = if container.is_empty() {
                "container=absent\n".to_string()
            } else {
                match self.podman_timeout(
                    &[
                        "inspect".into(),
                        container.clone(),
                        "--format".into(),
                        "State.Status={{.State.Status}} ExitCode={{.State.ExitCode}} \
                         Error={{.State.Error}} UsernsMode={{.HostConfig.UsernsMode}} \
                         Privileged={{.HostConfig.Privileged}} CapAdd={{json .HostConfig.CapAdd}} \
                         CapDrop={{json .HostConfig.CapDrop}} \
                         ReadonlyRootfs={{.HostConfig.ReadonlyRootfs}}"
                            .into(),
                    ],
                    "failure inspect",
                    Duration::from_secs(30),
                ) {
                    Ok(output) => redact_text(&format!(
                        "container={container}\n{}\n{}\n",
                        output.stdout, output.stderr
                    )),
                    Err(error) => format!(
                        "container={container}\ninspect failed: ScenarioError: {}\n",
                        redact_text(&error)
                    ),
                }
            };
            let inspect_path = directory.join(format!("{service}.inspect.txt"));
            fs::write(&inspect_path, inspect)
                .map_err(|error| format!("cannot write {}: {error}", inspect_path.display()))?;
            let _ = set_mode(&inspect_path, 0o600);
            let logs = if container.is_empty() {
                "container=absent\n".to_string()
            } else {
                match self.podman_timeout(
                    &[
                        "logs".into(),
                        "--tail".into(),
                        "200".into(),
                        container.clone(),
                    ],
                    "failure logs",
                    Duration::from_secs(30),
                ) {
                    Ok(output) => redact_text(&format!(
                        "container={container}\n{}\n{}\n",
                        tail(&output.stdout, 32_000),
                        tail(&output.stderr, 32_000)
                    )),
                    Err(error) => format!(
                        "container={container}\nlogs failed: ScenarioError: {}\n",
                        redact_text(&error)
                    ),
                }
            };
            let logs_path = directory.join(format!("{service}.logs.txt"));
            fs::write(&logs_path, logs)
                .map_err(|error| format!("cannot write {}: {error}", logs_path.display()))?;
            let _ = set_mode(&logs_path, 0o600);
            summary["services"][service] = serde_json::json!({
                "container": container,
                "inspect": format!("{service}.inspect.txt"),
                "logs": format!("{service}.logs.txt"),
            });
        }
        let summary_path = directory.join("failure.json");
        super::common::write_json(&summary_path, &summary)?;
        let run_copy = ensure_dir(&self.config.run_dir.join("diagnostics"))?;
        let run_summary = run_copy.join("failure.json");
        let _ = super::common::write_json(&run_summary, &summary);
        log(&format!(
            "failure capture written to {}",
            directory.display()
        ));
        Ok(directory)
    }

    pub fn collect_diagnostics(&self) -> Result<()> {
        let directory = match ensure_dir(&self.config.artifacts_dir.join("diagnostics")) {
            Ok(directory) => directory,
            Err(_) => return Ok(()),
        };
        let filter = format!("label=com.docker.compose.project={}", self.config.project);
        for (arguments, name) in [
            (
                vec![
                    "ps".to_string(),
                    "-a".to_string(),
                    "--filter".to_string(),
                    filter.clone(),
                ],
                "podman-ps.txt",
            ),
            (
                vec![
                    "volume".to_string(),
                    "ls".to_string(),
                    "--filter".to_string(),
                    filter,
                ],
                "podman-volumes.txt",
            ),
        ] {
            let body = match self.podman_timeout(&arguments, "diagnostic", Duration::from_secs(30))
            {
                Ok(output) => redact_text(&format!(
                    "$ podman {}\n\n{}\n\nSTDERR\n{}\n",
                    arguments.join(" "),
                    output.stdout,
                    output.stderr
                )),
                Err(error) => format!(
                    "$ podman {}\ndiagnostic failed: {}: {}\n",
                    arguments.join(" "),
                    "ScenarioError",
                    redact_text(&error)
                ),
            };
            let path = directory.join(name);
            if let Err(error) = fs::write(&path, body) {
                log(&format!(
                    "diagnostic write failed for {}: {error}",
                    path.display()
                ));
            } else {
                let _ = set_mode(&path, 0o600);
            }
        }
        for service in [
            "core",
            "supervisor",
            "worker",
            "runtime",
            "model-fixture",
            "git-fixture",
        ] {
            let name = match self.service_container(service) {
                Ok(name) => name,
                Err(error) => {
                    let _ = fs::write(
                        directory.join(format!("logs-{service}.error.txt")),
                        format!("ScenarioError: {}\n", redact_text(&error)),
                    );
                    continue;
                }
            };
            if name.is_empty() {
                continue;
            }
            let body = match self.podman_timeout(
                &["logs".into(), "--tail".into(), "240".into(), name.clone()],
                "diagnostic logs",
                Duration::from_secs(30),
            ) {
                Ok(output) => redact_text(&format!(
                    "container={name}\n\n{}\n\nSTDERR\n{}\n",
                    output.stdout, output.stderr
                )),
                Err(error) => format!(
                    "container={name}\ndiagnostic failed: ScenarioError: {}\n",
                    redact_text(&error)
                ),
            };
            let path = directory.join(format!("logs-{service}.txt"));
            if let Err(error) = fs::write(&path, body) {
                log(&format!(
                    "diagnostic write failed for {}: {error}",
                    path.display()
                ));
            } else {
                let _ = set_mode(&path, 0o600);
            }
        }
        Ok(())
    }
}

fn render_podman_compose(arguments: &[String]) -> String {
    let mut rendered = format!(
        "podman compose -p <project> -f {} -f {}",
        COMPOSE_FILES[0], COMPOSE_FILES[1]
    );
    for argument in arguments {
        rendered.push(' ');
        rendered.push_str(argument);
    }
    rendered
}

#[derive(Debug, Clone)]
pub struct SnapshotEntry {
    pub name: String,
    pub archive: PathBuf,
    pub labels: Value,
}

pub fn snapshot_volume_may_contain_credentials(volume: &str) -> bool {
    let lower = volume.to_ascii_lowercase();
    lower.contains("_factory-config-")
        || lower.ends_with("_factory-data")
        || lower.contains("_factory-provider-sessions")
        || lower.contains("codex-home")
        || lower.contains("identity")
        || lower.contains("auth")
        || lower.contains("token")
        || lower.contains("credential")
}

fn parse_tar_octal(field: &[u8], label: &str) -> Result<u64> {
    if field.first().is_some_and(|byte| byte & 0x80 != 0) {
        let mut value = (field[0] & 0x7f) as u64;
        for byte in &field[1..] {
            value = value
                .checked_mul(256)
                .and_then(|value| value.checked_add(*byte as u64))
                .ok_or_else(|| format!("tar {label} overflows u64"))?;
        }
        return Ok(value);
    }
    let text = field
        .iter()
        .copied()
        .take_while(|byte| *byte != 0 && *byte != b' ')
        .collect::<Vec<_>>();
    if text.is_empty() {
        return Ok(0);
    }
    let text = std::str::from_utf8(&text).map_err(|_| format!("tar {label} is not ASCII"))?;
    u64::from_str_radix(text.trim(), 8).map_err(|_| format!("tar {label} is not octal: {text:?}"))
}

/// Read the owner of the first ownership-bearing tar entry.
///
/// `podman volume export` archives the volume contents without a root entry.
/// The volume root therefore needs to be aligned with the first entry so a
/// service that owns `/state` or `/config` sees the expected owner.
pub fn archive_first_owner(path: &Path) -> Result<Option<(u32, u32)>> {
    let mut file = fs::File::open(path)
        .map_err(|error| format!("cannot open snapshot archive {}: {error}", path.display()))?;
    loop {
        let mut header = [0u8; 512];
        let read = file
            .read(&mut header)
            .map_err(|error| format!("cannot read snapshot archive {}: {error}", path.display()))?;
        if read == 0 || header.iter().all(|byte| *byte == 0) {
            return Ok(None);
        }
        if read < 512 {
            return Err(format!(
                "snapshot archive {} has a truncated header",
                path.display()
            ));
        }
        let typeflag = header[156];
        let size = parse_tar_octal(&header[124..136], "size")?;
        if !matches!(typeflag, b'x' | b'g' | b'L' | b'K') {
            let uid = parse_tar_octal(&header[108..116], "uid")?;
            let gid = parse_tar_octal(&header[116..124], "gid")?;
            return Ok(Some((
                u32::try_from(uid).map_err(|_| "tar uid does not fit u32".to_string())?,
                u32::try_from(gid).map_err(|_| "tar gid does not fit u32".to_string())?,
            )));
        }
        let blocks = size
            .checked_add(511)
            .ok_or_else(|| "tar entry size overflows".to_string())?
            / 512;
        file.seek(SeekFrom::Current((blocks * 512) as i64))
            .map_err(|error| format!("cannot seek snapshot archive {}: {error}", path.display()))?;
    }
}

/// Read the single owner recorded by a snapshot archive.
///
/// `podman volume import` flattens ownership under rootless storage. The
/// harness restores it with a narrow `chown` container, but only when every
/// real archive entry shares one uid/gid; a mixed archive is refused rather
/// than silently flattened.
pub fn archive_ownership(path: &Path) -> Result<(u32, u32)> {
    let metadata = fs::metadata(path)
        .map_err(|error| format!("cannot stat snapshot archive {}: {error}", path.display()))?;
    if metadata.len() > MAX_SNAPSHOT_ARCHIVE_BYTES {
        return Err(format!(
            "snapshot archive {} exceeds {MAX_SNAPSHOT_ARCHIVE_BYTES} bytes",
            path.display()
        ));
    }
    let mut file = fs::File::open(path)
        .map_err(|error| format!("cannot open snapshot archive {}: {error}", path.display()))?;
    let mut expected: Option<(u32, u32)> = None;
    let mut entries = 0usize;
    loop {
        let mut header = [0u8; 512];
        let read = file
            .read(&mut header)
            .map_err(|error| format!("cannot read snapshot archive {}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        if read < 512 {
            return Err(format!(
                "snapshot archive {} has a truncated header",
                path.display()
            ));
        }
        if header.iter().all(|byte| *byte == 0) {
            break;
        }
        if &header[257..262] != b"ustar" {
            return Err(format!(
                "snapshot archive {} is not a ustar archive",
                path.display()
            ));
        }
        let typeflag = header[156];
        let size = parse_tar_octal(&header[124..136], "size")?;
        let uid = parse_tar_octal(&header[108..116], "uid")?;
        let gid = parse_tar_octal(&header[116..124], "gid")?;
        let name = String::from_utf8_lossy(
            header[..100]
                .split(|byte| *byte == 0)
                .next()
                .unwrap_or_default(),
        )
        .into_owned();
        if !matches!(typeflag, b'x' | b'g' | b'L' | b'K') {
            entries += 1;
            if entries > 1_000_000 {
                return Err(format!(
                    "snapshot archive {} has too many entries",
                    path.display()
                ));
            }
            let uid = u32::try_from(uid).map_err(|_| "tar uid does not fit u32".to_string())?;
            let gid = u32::try_from(gid).map_err(|_| "tar gid does not fit u32".to_string())?;
            match expected {
                Some((expected_uid, expected_gid))
                    if (expected_uid, expected_gid) != (uid, gid) =>
                {
                    return Err(format!(
                        "snapshot archive {} has mixed ownership at {name:?}: \
                         {expected_uid}:{expected_gid} vs {uid}:{gid}; refusing to flatten",
                        path.display()
                    ));
                }
                Some(_) => {}
                None => expected = Some((uid, gid)),
            }
        }
        let blocks = size
            .checked_add(511)
            .ok_or_else(|| "tar entry size overflows".to_string())?
            / 512;
        let bytes = blocks
            .checked_mul(512)
            .ok_or_else(|| "tar entry size overflows".to_string())?;
        file.seek(SeekFrom::Current(bytes as i64))
            .map_err(|error| format!("cannot seek snapshot archive {}: {error}", path.display()))?;
    }
    // An empty volume exports a tar with no entries. Rootless Podman creates
    // the imported volume as root in the user namespace; preserve that default
    // instead of guessing a service uid.
    Ok(expected.unwrap_or((0, 0)))
}

pub fn validate_snapshot_index(
    config: &Config,
    index: &Value,
    expected_volumes: Option<&BTreeSet<String>>,
) -> Result<Vec<SnapshotEntry>> {
    if index.get("schema").and_then(Value::as_str) != Some(SNAPSHOT_SCHEMA) {
        return Err("snapshot index has an invalid schema".into());
    }
    if index.get("project").and_then(Value::as_str) != Some(config.project.as_str()) {
        return Err(format!(
            "snapshot belongs to project {:?}, not {:?}",
            index.get("project").and_then(Value::as_str),
            config.project
        ));
    }
    let entries = index
        .get("volumes")
        .and_then(Value::as_array)
        .filter(|entries| !entries.is_empty())
        .ok_or_else(|| "snapshot index has no volumes".to_string())?;
    let snapshot_root = config
        .snapshot_dir
        .canonicalize()
        .map_err(|error| format!("cannot resolve snapshot dir: {error}"))?;
    let mut validated = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in entries {
        let entry = entry
            .as_object()
            .ok_or_else(|| "snapshot volume entry is not an object".to_string())?;
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "snapshot volume name is unsafe".to_string())?;
        if name.is_empty()
            || Path::new(name).file_name().and_then(|value| value.to_str()) != Some(name)
        {
            return Err(format!("snapshot volume name is unsafe: {name:?}"));
        }
        if !seen.insert(name.to_string()) {
            return Err(format!("snapshot contains a duplicate volume: {name}"));
        }
        if !name.starts_with(&config.project) {
            return Err(format!(
                "snapshot volume {name:?} is not owned by {:?}",
                config.project
            ));
        }
        let archive_name = entry
            .get("archive")
            .and_then(Value::as_str)
            .ok_or_else(|| "snapshot archive name is unsafe".to_string())?;
        if archive_name.is_empty()
            || Path::new(archive_name)
                .file_name()
                .and_then(|value| value.to_str())
                != Some(archive_name)
        {
            return Err(format!("snapshot archive name is unsafe: {archive_name:?}"));
        }
        let archive = config.snapshot_dir.join(archive_name);
        let metadata = fs::symlink_metadata(&archive)
            .map_err(|error| format!("snapshot archive is missing: {error}"))?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(format!(
                "snapshot archive is not a regular file: {}",
                archive.display()
            ));
        }
        let canonical_archive = archive
            .canonicalize()
            .map_err(|error| format!("cannot resolve snapshot archive: {error}"))?;
        if canonical_archive.parent() != Some(snapshot_root.as_path()) {
            return Err(format!(
                "snapshot archive escapes the snapshot directory: {}",
                canonical_archive.display()
            ));
        }
        let labels = entry
            .get("labels")
            .cloned()
            .unwrap_or_else(|| Value::Object(Default::default()));
        if !labels.is_object() {
            return Err("snapshot volume labels are invalid".into());
        }
        validated.push(SnapshotEntry {
            name: name.to_string(),
            archive: canonical_archive,
            labels,
        });
    }
    if let Some(expected) = expected_volumes {
        let observed = validated
            .iter()
            .map(|entry| entry.name.clone())
            .collect::<BTreeSet<_>>();
        if &observed != expected {
            let missing = expected.difference(&observed).cloned().collect::<Vec<_>>();
            let extra = observed.difference(expected).cloned().collect::<Vec<_>>();
            return Err(format!(
                "snapshot volume set does not match the Compose declaration: missing={missing:?}, \
                 extra={extra:?}"
            ));
        }
    }
    Ok(validated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeRunner {
        requests: Mutex<Vec<RunRequest>>,
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, request: &RunRequest) -> Result<CommandOutput> {
            self.requests.lock().unwrap().push(request.clone());
            Ok(CommandOutput {
                success: true,
                code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
                timed_out: false,
            })
        }
    }

    fn config(label: &str) -> Config {
        let root = std::path::PathBuf::from("/var/tmp/factory-e2e")
            .join(format!("factory-e2e-host-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("run")).unwrap();
        Config {
            root: root.clone(),
            run_id: format!("run-{label}"),
            run_dir: root.join("run"),
            artifacts_dir: root.join("artifacts"),
            snapshot_dir: root.join("run/snapshots"),
            project: "software-factory-e2e-test".into(),
            port: 19091,
            provider: "fixture".into(),
            github: "fake".into(),
            browser: "none".into(),
            scenario: "compose-intake".into(),
            from_stage: "prepare".into(),
            to_stage: "summary".into(),
            keep: false,
            keep_snapshots: false,
            allow_credential_restore: false,
            allow_credential_snapshot: false,
            no_build: false,
            operation_timeout: Duration::from_secs(5),
            readiness_timeout: Some(Duration::from_secs(5)),
            run_timeout: Some(Duration::from_secs(5)),
        }
    }

    #[test]
    fn snapshot_archive_ownership_is_single_and_explicit() {
        fn header(name: &str, uid: u32, gid: u32, size: usize, typeflag: u8) -> [u8; 512] {
            let mut header = [0u8; 512];
            header[..name.len()].copy_from_slice(name.as_bytes());
            header[100..108].copy_from_slice(b"0000644\0");
            header[108..116].copy_from_slice(format!("{uid:07o}\0").as_bytes());
            header[116..124].copy_from_slice(format!("{gid:07o}\0").as_bytes());
            header[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
            header[136..148].copy_from_slice(b"00000000000\0");
            header[148..156].copy_from_slice(b"        ");
            header[156] = typeflag;
            header[257..263].copy_from_slice(b"ustar\0");
            header[263..265].copy_from_slice(b"00");
            let checksum = header.iter().map(|byte| *byte as u32).sum::<u32>();
            header[148..156].copy_from_slice(format!("{checksum:06o}\0 ").as_bytes());
            header
        }
        let root = env::temp_dir().join(format!("factory-tar-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let same = root.join("same.tar");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&header("workspaces/", 10001, 10001, 0, b'5'));
        bytes.extend_from_slice(&header("workspaces/file", 10001, 10001, 5, b'0'));
        bytes.extend_from_slice(b"hello");
        bytes.extend_from_slice(&[0u8; 507]);
        bytes.extend_from_slice(&[0u8; 1024]);
        fs::write(&same, bytes).unwrap();
        assert_eq!(archive_ownership(&same).unwrap(), (10001, 10001));

        let mixed = root.join("mixed.tar");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&header("workspaces/", 10001, 10001, 0, b'5'));
        bytes.extend_from_slice(&header("root-owned", 0, 0, 0, b'0'));
        bytes.extend_from_slice(&[0u8; 1024]);
        fs::write(&mixed, bytes).unwrap();
        let error = archive_ownership(&mixed).unwrap_err();
        assert!(error.contains("mixed ownership"), "{error}");

        let empty = root.join("empty.tar");
        fs::write(&empty, vec![0u8; 1024]).unwrap();
        assert_eq!(archive_ownership(&empty).unwrap(), (0, 0));
        let malformed = root.join("malformed.tar");
        let mut bad = vec![0u8; 512];
        bad[..5].copy_from_slice(b"data/");
        fs::write(&malformed, bad).unwrap();
        assert!(archive_ownership(&malformed).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn restore_ownership_uses_a_narrow_chown_and_verifies_it() {
        struct OwnershipRunner {
            bad_stat: bool,
            calls: Mutex<Vec<String>>,
        }
        impl CommandRunner for OwnershipRunner {
            fn run(&self, request: &RunRequest) -> Result<CommandOutput> {
                self.calls.lock().unwrap().push(request.args.join(" "));
                let stdout = if request.args.iter().any(|arg| arg == "stat") {
                    if self.bad_stat {
                        "0:0\n".to_string()
                    } else {
                        "10001:10001\n".to_string()
                    }
                } else {
                    String::new()
                };
                Ok(CommandOutput {
                    success: true,
                    code: Some(0),
                    stdout,
                    stderr: String::new(),
                    timed_out: false,
                })
            }
        }
        let config = config("ownership");
        let runner = OwnershipRunner {
            bad_stat: false,
            calls: Mutex::new(Vec::new()),
        };
        Host::new(&config, &runner)
            .restore_volume_ownership("volume-1", 10001, 10001)
            .unwrap();
        let calls = runner.calls.lock().unwrap();
        assert!(calls[0].contains("chown -R 10001:10001 /target"));
        assert!(calls[0].contains("--cap-drop ALL"));
        assert!(calls[0].contains("--network none"));
        assert!(calls[1].contains("stat -c %u:%g /target"));
        drop(calls);
        let bad = OwnershipRunner {
            bad_stat: true,
            calls: Mutex::new(Vec::new()),
        };
        let error = Host::new(&config, &bad)
            .restore_volume_ownership("volume-1", 10001, 10001)
            .unwrap_err();
        assert!(error.contains("ownership"), "{error}");
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn compose_declared_volumes_accept_null_scalars() {
        struct ConfigRunner;
        impl CommandRunner for ConfigRunner {
            fn run(&self, request: &RunRequest) -> Result<CommandOutput> {
                Ok(CommandOutput {
                    success: true,
                    code: Some(0),
                    stdout: if request.args.last().map(String::as_str) == Some("config") {
                        "services:\n  core: null\nvolumes:\n  factory-data: null\n  factory-engine: null\n"
                            .into()
                    } else {
                        String::new()
                    },
                    stderr: String::new(),
                    timed_out: false,
                })
            }
        }
        let config = config("volumes");
        let runner = ConfigRunner;
        let names = Host::new(&config, &runner)
            .declared_volume_names()
            .unwrap()
            .unwrap();
        assert!(names.contains(&format!("{}_factory-data", config.project)));
        assert!(names.contains(&format!("{}_factory-engine", config.project)));
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn down_uses_exact_project_and_volume_flags() {
        let config = config("down");
        let runner = FakeRunner::default();
        Host::new(&config, &runner).down(true).unwrap();
        let requests = runner.requests.lock().unwrap();
        let args = &requests[0].args;
        assert_eq!(args[0], "compose");
        assert!(args.contains(&"-p".to_string()));
        assert!(args.contains(&config.project));
        assert!(args.contains(&"down".to_string()));
        assert!(args.contains(&"-v".to_string()));
        assert_eq!(
            requests[0].env.get("DEV_UID"),
            Some(&super::super::common::host_identity().0.to_string())
        );
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn credential_bearing_volumes_are_classified() {
        assert!(snapshot_volume_may_contain_credentials(
            "p_factory-config-core"
        ));
        assert!(snapshot_volume_may_contain_credentials("p_factory-data"));
        assert!(snapshot_volume_may_contain_credentials(
            "p_factory-provider-sessions"
        ));
        assert!(snapshot_volume_may_contain_credentials(
            "p_factory-codex-home"
        ));
        assert!(snapshot_volume_may_contain_credentials("p_codex-home"));
        assert!(snapshot_volume_may_contain_credentials(
            "p_operator-identity"
        ));
        assert!(!snapshot_volume_may_contain_credentials(
            "p_factory-reviewer-security-state"
        ));
    }

    #[test]
    fn snapshot_requires_credential_acknowledgement() {
        let config = config("snapshot-credentials");
        let mut state = super::super::common::State::load_or_create(&config.state_path()).unwrap();
        super::super::common::ensure_run_identity(&config, &mut state).unwrap();
        let runner = ScriptedRunner {
            calls: Mutex::new(Vec::new()),
            volumes: vec![format!("{}_factory-data", config.project)],
            config: "volumes:\n  data: null\n".into(),
            fail_contains: None,
        };
        let error = Host::new(&config, &runner).snapshot_volumes().unwrap_err();
        assert!(error.contains("acknowledge-credential-snapshot"), "{error}");
        assert!(
            !runner
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|call| call.contains("stop"))
        );
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn cleanup_down_failure_keeps_snapshots_and_fails() {
        let config = config("cleanup-failure");
        let mut state = super::super::common::State::load_or_create(&config.state_path()).unwrap();
        super::super::common::ensure_run_identity(&config, &mut state).unwrap();
        fs::create_dir_all(&config.snapshot_dir).unwrap();
        fs::write(config.snapshot_dir.join("index.json"), "{}").unwrap();
        let runner = ScriptedRunner {
            calls: Mutex::new(Vec::new()),
            volumes: Vec::new(),
            config: String::new(),
            fail_contains: Some("down -v".into()),
        };
        let result = Host::new(&config, &runner).cleanup().unwrap();
        assert_eq!(result["status"], "FAIL");
        assert_eq!(result["snapshots"], "KEPT");
        assert!(config.snapshot_dir.exists());
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn restore_treats_missing_credential_classification_as_sensitive() {
        let config = config("missing-credential-field");
        let mut state = super::super::common::State::load_or_create(&config.state_path()).unwrap();
        super::super::common::ensure_run_identity(&config, &mut state).unwrap();
        fs::create_dir_all(&config.snapshot_dir).unwrap();
        fs::write(
            config.snapshot_dir.join("index.json"),
            serde_json::json!({
                "schema": SNAPSHOT_SCHEMA,
                "project": config.project,
                "volumes": [],
            })
            .to_string(),
        )
        .unwrap();
        let runner = FakeRunner::default();
        let error = Host::new(&config, &runner).restore_volumes().unwrap_err();
        assert!(error.contains("treated as true"), "{error}");
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn cleanup_requires_the_owned_marker_and_keeps_a_kept_run() {
        let config = config("cleanup");
        let runner = FakeRunner::default();
        let host = Host::new(&config, &runner);
        let skipped = host.cleanup().unwrap();
        assert_eq!(skipped["status"], "SKIPPED");
        let mut state = super::super::common::State::load_or_create(&config.state_path()).unwrap();
        super::super::common::ensure_run_identity(&config, &mut state).unwrap();
        fs::write(config.run_dir.join("bootstrap-code"), "x").unwrap();
        fs::create_dir_all(&config.snapshot_dir).unwrap();
        fs::write(config.snapshot_dir.join("index.json"), "{}").unwrap();
        let cleaned = host.cleanup().unwrap();
        assert_eq!(cleaned["status"], "PASS");
        assert_eq!(cleaned["snapshots"], "REMOVED");
        assert!(!config.snapshot_dir.exists());
        fs::create_dir_all(&config.snapshot_dir).unwrap();
        fs::write(config.snapshot_dir.join("index.json"), "{}").unwrap();
        let mut kept_snapshots = config.clone();
        kept_snapshots.keep_snapshots = true;
        let kept = Host::new(&kept_snapshots, &runner).cleanup().unwrap();
        assert_eq!(kept["status"], "PASS");
        assert_eq!(kept["snapshots"], "KEPT");
        assert!(config.snapshot_dir.exists());
        let mut kept_config = config.clone();
        kept_config.keep = true;
        let kept = Host::new(&kept_config, &runner).cleanup().unwrap();
        assert_eq!(kept["status"], "KEPT");
        assert_eq!(kept["snapshots"], "KEPT");
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn diagnostics_redact_authorization_token_and_bearer_values() {
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        struct DiagnosticRunner;
        impl CommandRunner for DiagnosticRunner {
            fn run(&self, request: &RunRequest) -> Result<CommandOutput> {
                let joined = request.args.join(" ");
                let (stdout, stderr) = if joined.contains("logs") {
                    (
                        "Bearer log-secret\n".to_string(),
                        "Authorization: Bearer err-secret\n".to_string(),
                    )
                } else if joined.contains("volume ls") {
                    ("token=volume-secret\n".to_string(), String::new())
                } else if joined.contains("--format") && joined.contains("ps") {
                    ("project_core_1\n".to_string(), String::new())
                } else if joined.starts_with("ps") {
                    (
                        "Authorization: Bearer ps-secret\n".to_string(),
                        String::new(),
                    )
                } else {
                    (String::new(), String::new())
                };
                Ok(CommandOutput {
                    success: true,
                    code: Some(0),
                    stdout,
                    stderr,
                    timed_out: false,
                })
            }
        }
        let config = config("diagnostics-redaction");
        let host = Host::new(&config, &DiagnosticRunner);
        host.collect_diagnostics().unwrap();
        let directory = config.artifacts_dir.join("diagnostics");
        for name in ["podman-ps.txt", "podman-volumes.txt", "logs-core.txt"] {
            let path = directory.join(name);
            assert!(path.is_file(), "missing diagnostic {name}");
            let body = fs::read_to_string(&path).unwrap();
            for secret in ["ps-secret", "volume-secret", "log-secret", "err-secret"] {
                assert!(!body.contains(secret), "{name} leaked {secret}");
            }
            assert!(
                body.contains("[REDACTED]"),
                "{name} missing redaction marker"
            );
            let mode = fs::metadata(directory.join(name))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "{name} mode");
        }
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn start_failure_capture_is_durable_and_redacted() {
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        let config = config("failure");
        let runner = FakeRunner::default();
        let host = Host::new(&config, &runner);
        let directory = host
            .capture_failure("runtime: token=super-secret failed", &["runtime"])
            .unwrap();
        assert!(directory.join("failure.json").is_file());
        assert!(directory.join("runtime.logs.txt").is_file());
        let mode = fs::metadata(directory.join("runtime.logs.txt"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        assert!(config.run_dir.join("diagnostics/failure.json").is_file());
        let summary = fs::read_to_string(directory.join("failure.json")).unwrap();
        assert!(summary.contains("\"project\""));
        assert!(!summary.contains("super-secret"));
        assert!(summary.contains("[REDACTED]"));
        let _ = fs::remove_dir_all(config.root);
    }

    struct ScriptedRunner {
        calls: Mutex<Vec<String>>,
        volumes: Vec<String>,
        config: String,
        fail_contains: Option<String>,
    }

    impl CommandRunner for ScriptedRunner {
        fn run(&self, request: &RunRequest) -> Result<CommandOutput> {
            let joined = request.args.join(" ");
            self.calls.lock().unwrap().push(joined.clone());
            if self
                .fail_contains
                .as_deref()
                .is_some_and(|needle| joined.contains(needle))
            {
                return Ok(CommandOutput {
                    success: false,
                    code: Some(1),
                    stdout: String::new(),
                    stderr: "scripted failure".into(),
                    timed_out: false,
                });
            }
            let stdout = if joined.contains("volume ls") {
                self.volumes.join("\n") + "\n"
            } else if joined.ends_with("config") {
                self.config.clone()
            } else if joined.contains("volume inspect") {
                return Ok(CommandOutput {
                    success: false,
                    code: Some(1),
                    stdout: String::new(),
                    stderr: "no such volume".into(),
                    timed_out: false,
                });
            } else {
                String::new()
            };
            Ok(CommandOutput {
                success: true,
                code: Some(0),
                stdout,
                stderr: String::new(),
                timed_out: false,
            })
        }
    }

    #[test]
    fn snapshot_stop_failure_does_not_write_an_index() {
        let mut config = config("snapshot-stop");
        config.allow_credential_snapshot = true;
        let mut state = super::super::common::State::load_or_create(&config.state_path()).unwrap();
        super::super::common::ensure_run_identity(&config, &mut state).unwrap();
        let runner = ScriptedRunner {
            calls: Mutex::new(Vec::new()),
            volumes: vec![format!("{}_factory-data", config.project)],
            config: "volumes:\n  factory-data: null\n".into(),
            fail_contains: Some(" stop".into()),
        };
        let error = Host::new(&config, &runner).snapshot_volumes().unwrap_err();
        assert!(error.contains("Compose stop failed"), "{error}");
        assert!(!config.snapshot_dir.join("index.json").exists());
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn restore_refuses_credential_snapshots_without_acknowledgement() {
        let config = config("credential-restore");
        let mut state = super::super::common::State::load_or_create(&config.state_path()).unwrap();
        super::super::common::ensure_run_identity(&config, &mut state).unwrap();
        fs::create_dir_all(&config.snapshot_dir).unwrap();
        fs::write(
            config.snapshot_dir.join("index.json"),
            serde_json::json!({
                "schema": SNAPSHOT_SCHEMA,
                "project": config.project,
                "containsCredentials": true,
                "volumes": [],
            })
            .to_string(),
        )
        .unwrap();
        let runner = FakeRunner::default();
        let error = Host::new(&config, &runner).restore_volumes().unwrap_err();
        assert!(error.contains("acknowledge-credential-restore"), "{error}");
        assert!(
            !runner
                .requests
                .lock()
                .unwrap()
                .iter()
                .any(|request| request.args.iter().any(|arg| arg == "down"))
        );
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn restore_down_failure_aborts_before_creating_volumes() {
        let mut config = config("restore-down");
        config.allow_credential_restore = true;
        let mut state = super::super::common::State::load_or_create(&config.state_path()).unwrap();
        super::super::common::ensure_run_identity(&config, &mut state).unwrap();
        let valid = snapshot_fixture(&config, "valid");
        super::super::common::write_json(&config.snapshot_dir.join("index.json"), &valid).unwrap();
        let runner = ScriptedRunner {
            calls: Mutex::new(Vec::new()),
            volumes: vec![format!("{}_data", config.project)],
            config: "volumes:\n  data: null\n".into(),
            fail_contains: Some("down -v".into()),
        };
        let error = Host::new(&config, &runner).restore_volumes().unwrap_err();
        assert!(error.contains("Compose down failed"), "{error}");
        assert!(
            !runner
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|call| call.contains("volume create"))
        );
        let _ = fs::remove_dir_all(config.root);
    }

    fn minimal_tar(uid: u32, gid: u32) -> Vec<u8> {
        let mut header = [0u8; 512];
        header[..5].copy_from_slice(b"data/");
        header[100..108].copy_from_slice(b"0000755\0");
        header[108..116].copy_from_slice(format!("{uid:07o}\0").as_bytes());
        header[116..124].copy_from_slice(format!("{gid:07o}\0").as_bytes());
        header[124..136].copy_from_slice(b"00000000000\0");
        header[136..148].copy_from_slice(b"00000000000\0");
        header[148..156].copy_from_slice(b"        ");
        header[156] = b'5';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let checksum = header.iter().map(|byte| *byte as u32).sum::<u32>();
        header[148..156].copy_from_slice(format!("{checksum:06o}\0 ").as_bytes());
        let mut bytes = header.to_vec();
        bytes.extend_from_slice(&[0u8; 1024]);
        bytes
    }

    fn snapshot_fixture(config: &Config, label: &str) -> Value {
        let directory = &config.snapshot_dir;
        fs::create_dir_all(directory).unwrap();
        let archive = directory.join(format!("{label}.tar"));
        fs::write(&archive, minimal_tar(10001, 10001)).unwrap();
        serde_json::json!({
            "schema": SNAPSHOT_SCHEMA,
            "project": config.project,
            "volumes": [{
                "name": format!("{}_data", config.project),
                "archive": format!("{label}.tar"),
                "labels": {"com.docker.compose.project": config.project},
            }],
        })
    }

    #[test]
    fn snapshot_index_is_project_confined() {
        let config = config("snapshot");
        let valid = snapshot_fixture(&config, "valid");
        assert_eq!(
            validate_snapshot_index(&config, &valid, None).unwrap()[0].name,
            format!("{}_data", config.project)
        );
        let mut foreign = valid.clone();
        foreign["project"] = serde_json::json!("other");
        assert!(validate_snapshot_index(&config, &foreign, None).is_err());
        let mut duplicate = valid.clone();
        duplicate["volumes"] = serde_json::json!([
            {"name": format!("{}_data", config.project), "archive": "valid.tar", "labels": {}},
            {"name": format!("{}_data", config.project), "archive": "valid.tar", "labels": {}},
        ]);
        assert!(validate_snapshot_index(&config, &duplicate, None).is_err());
        let mut traversal = valid.clone();
        traversal["volumes"][0]["archive"] = serde_json::json!("../escape.tar");
        assert!(validate_snapshot_index(&config, &traversal, None).is_err());
        let mut missing = valid.clone();
        missing["volumes"][0]["archive"] = serde_json::json!("missing.tar");
        assert!(validate_snapshot_index(&config, &missing, None).is_err());
        let expected = [format!("{}_data", config.project)]
            .into_iter()
            .collect::<BTreeSet<_>>();
        assert!(validate_snapshot_index(&config, &valid, Some(&expected)).is_ok());
        let unexpected = [format!("{}_other", config.project)]
            .into_iter()
            .collect::<BTreeSet<_>>();
        assert!(validate_snapshot_index(&config, &valid, Some(&unexpected)).is_err());
        let _ = fs::remove_dir_all(config.root);
    }

    #[cfg(unix)]
    #[test]
    fn snapshot_rejects_a_symlinked_archive() {
        let config = config("snapshot-symlink");
        fs::create_dir_all(&config.snapshot_dir).unwrap();
        let victim = config.root.join("victim.tar");
        fs::write(&victim, "archive").unwrap();
        std::os::unix::fs::symlink(&victim, config.snapshot_dir.join("link.tar")).unwrap();
        let index = serde_json::json!({
            "schema": SNAPSHOT_SCHEMA,
            "project": config.project,
            "volumes": [{
                "name": format!("{}_data", config.project),
                "archive": "link.tar",
                "labels": {},
            }],
        });
        let error = validate_snapshot_index(&config, &index, None).unwrap_err();
        assert!(error.contains("regular file"), "{error}");
        let _ = fs::remove_dir_all(config.root);
    }
}
