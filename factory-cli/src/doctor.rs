use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use factory_cli::{
    command::{CommandRunner, SystemRunner},
    path_policy,
    report::Check,
    secret_boundary::{secret_argument_name, secret_env_keys_present},
    text::one_line,
};

use crate::{
    config, container::RunSpec, core_client::get_health, core_url::CoreUrl, managed_env, podman,
    tokens,
};

const HEALTH_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_LOG_SCAN_BYTES: u64 = 4 * 1024 * 1024;

pub(crate) struct DoctorContext {
    pub(crate) core_url: Result<String, String>,
    pub(crate) core_url_is_explicit: bool,
    pub(crate) image: Result<String, String>,
    pub(crate) container_name: Result<String, String>,
    pub(crate) volume: Result<String, String>,
    pub(crate) token_file: Result<PathBuf, String>,
    pub(crate) core_model: Result<Option<managed_env::CoreModelEnv>, String>,
    pub(crate) provider: Result<Option<managed_env::ProviderEnv>, String>,
    pub(crate) project_roots: Result<Vec<PathBuf>, String>,
    pub(crate) host_execution: Result<bool, String>,
    pub(crate) workspace_root: Result<PathBuf, String>,
    pub(crate) state_root: Result<PathBuf, String>,
    pub(crate) binary_dir: Result<PathBuf, String>,
    pub(crate) env_names: Vec<String>,
    pub(crate) wsl_distro: Option<String>,
    pub(crate) osrelease: Option<String>,
    pub(crate) current_dir: Option<String>,
    pub(crate) invocation_args: Vec<String>,
    pub(crate) core_health: Option<Result<u16, String>>,
}

impl DoctorContext {
    fn from_env(invocation_args: &[String]) -> Self {
        let env_names = env::vars_os()
            .filter_map(|(key, _)| key.into_string().ok())
            .collect();
        let wsl_distro = env::var("WSL_DISTRO_NAME")
            .ok()
            .filter(|value| !value.is_empty());
        let osrelease = fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|value| value.trim().to_owned());
        let current_dir = env::current_dir()
            .ok()
            .map(|path| path.to_string_lossy().into_owned());
        Self {
            core_url: config::core_url(),
            core_url_is_explicit: config::core_url_is_explicit(),
            image: config::image(),
            container_name: config::container_name(),
            volume: config::volume(),
            token_file: config::token_file(),
            core_model: managed_env::load_core_model(),
            provider: managed_env::load_provider(),
            project_roots: config::project_roots(),
            host_execution: config::host_execution(),
            workspace_root: config::supervisor_workspace_root(),
            state_root: config::supervisor_state_root(),
            binary_dir: config::binary_dir(),
            env_names,
            wsl_distro,
            osrelease,
            current_dir,
            invocation_args: invocation_args.to_vec(),
            core_health: None,
        }
    }
}

pub(crate) fn run(json: bool, invocation_args: &[String]) -> u8 {
    let context = DoctorContext::from_env(invocation_args);
    let runner = SystemRunner;
    let checks = diagnose(&context, &runner);
    let required_failures = checks
        .iter()
        .filter(|check| check.is_required_failure())
        .count();
    let passed = required_failures == 0;
    if json {
        let value = serde_json::json!({
            "schema": "factory.doctor.v1",
            "result": if passed { "PASS" } else { "FAIL" },
            "required_failures": required_failures,
            "checks": checks.iter().map(Check::to_json).collect::<Vec<_>>(),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&value)
                .unwrap_or_else(|_| "{\"result\":\"FAIL\"}".to_owned())
        );
    } else {
        println!("Factory doctor");
        for check in &checks {
            check.print();
        }
        if passed {
            println!("doctor: PASS (required start prerequisites are satisfied)");
        } else {
            println!("doctor: FAIL ({required_failures} required prerequisite check(s) failed)");
        }
    }
    if passed { 0 } else { 1 }
}

pub(crate) fn diagnose(context: &DoctorContext, runner: &dyn CommandRunner) -> Vec<Check> {
    let mut checks = Vec::new();

    checks.push(wsl_host_check(context));
    checks.push(workspace_policy_check(context));

    let core_url = match &context.core_url {
        Ok(raw) => match CoreUrl::parse(raw) {
            Ok(url) => {
                checks.push(Check::pass("Core URL", url.to_string()));
                Some(url)
            }
            Err(error) => {
                checks.push(Check::fail(
                    "Core URL",
                    format!("FACTORY_CORE_URL is invalid: {error}"),
                ));
                None
            }
        },
        Err(error) => {
            checks.push(Check::fail("Core URL", error.clone()));
            None
        }
    };

    checks.push(container_publication_check(
        context,
        core_url.as_ref(),
        runner,
    ));

    match &context.core_model {
        Ok(Some(configured)) => checks.push(Check::pass(
            "Core model env",
            format!("{}; {}", configured.path().display(), configured.summary()),
        )),
        Ok(None) => checks.push(Check::pass("Core model env", "not configured")),
        Err(error) => checks.push(Check::fail("Core model env", error.clone())),
    }

    match &context.provider {
        Ok(Some(configured)) => {
            let host_ready = context.host_execution.as_ref().copied().unwrap_or(false)
                && context
                    .project_roots
                    .as_ref()
                    .map(|roots| !roots.is_empty())
                    .unwrap_or(false);
            if host_ready {
                checks.push(Check::pass(
                    "Worker provider env",
                    format!("{}; {}", configured.path().display(), configured.summary()),
                ));
            } else {
                checks.push(Check::fail(
                    "Worker provider env",
                    format!(
                        "{} is configured but FACTORY_HOST_EXECUTION=1 and an explicit FACTORY_PROJECT_ROOTS entry are required",
                        configured.path().display()
                    ),
                ));
            }
        }
        Ok(None) => checks.push(Check::pass("Worker provider env", "not configured")),
        Err(error) => checks.push(Check::fail("Worker provider env", error.clone())),
    }

    checks.extend(secret_boundary_checks(context));

    let podman_available = match podman::version(runner) {
        Ok(version) => {
            checks.push(Check::pass("Podman executable", one_line(&version, 200)));
            true
        }
        Err(error) => {
            checks.push(Check::fail("Podman executable", error));
            false
        }
    };

    if podman_available {
        match podman::rootless(runner) {
            Ok(true) => checks.push(Check::pass("Podman rootless", "true")),
            Ok(false) => checks.push(Check::fail(
                "Podman rootless",
                "rootless=false; rootful Podman is not a supported start path",
            )),
            Err(error) => checks.push(Check::fail("Podman rootless", error)),
        }
        match podman::compose_version(runner) {
            Ok(version) => checks.push(Check::pass("Podman Compose", one_line(&version, 200))),
            Err(error) => checks.push(Check::fail("Podman Compose", error)),
        }
        check_image(context, runner, &mut checks);
    } else {
        checks.push(Check::blocked(
            "Podman rootless",
            "podman executable is unavailable",
        ));
        checks.push(Check::blocked(
            "Podman Compose",
            "podman executable is unavailable",
        ));
        checks.push(Check::blocked(
            "OCI runtime image",
            "podman executable is unavailable",
        ));
        checks.push(Check::blocked(
            "OCI image digest",
            "podman executable is unavailable",
        ));
    }

    checks.push(host_runtime_check(context));

    if let Some(url) = core_url {
        let name = if context.core_url_is_explicit {
            "Core health"
        } else {
            "Core health [informational]"
        };
        let check = match &context.core_health {
            Some(Ok(status)) if *status == 200 => Check::pass(name, "HTTP 200"),
            Some(Ok(status)) => Check::fail(name, format!("HTTP {status}")),
            Some(Err(error)) => Check::fail(name, error.clone()),
            None => match get_health(&url, HEALTH_TIMEOUT) {
                Ok(response) if response.status == 200 => {
                    Check::pass(name, format!("HTTP 200 {}", one_line(&response.body, 300)))
                }
                Ok(response) => Check::fail(name, format!("HTTP {}", response.status)),
                Err(error) => Check::fail(name, error.to_string()),
            },
        };
        checks.push(if context.core_url_is_explicit {
            check
        } else {
            check.informational()
        });
    }

    checks
}

fn wsl_host_check(context: &DoctorContext) -> Check {
    let osrelease = context.osrelease.as_deref().unwrap_or("");
    let lower = osrelease.to_ascii_lowercase();
    let is_wsl =
        context.wsl_distro.is_some() || lower.contains("microsoft") || lower.contains("wsl");
    if !is_wsl {
        return Check::pass(
            "WSL2 environment",
            "Linux host (not WSL); the Windows launcher checks WSL2 and Podman Machine on Windows",
        );
    }
    if !(lower.contains("wsl2") || lower.contains("microsoft-standard")) {
        let kernel = if osrelease.is_empty() {
            "unknown".to_owned()
        } else {
            one_line(osrelease, 120)
        };
        return Check::fail(
            "WSL2 environment",
            format!("WSL1 or an unrecognized WSL kernel is not supported (kernel {kernel})"),
        );
    }
    match &context.wsl_distro {
        Some(distro) => {
            if let Err(error) = path_policy::validate_distro_name(distro) {
                return Check::fail("WSL2 environment", error.to_string());
            }
            Check::pass(
                "WSL2 environment",
                format!("WSL2 Linux distribution '{distro}'"),
            )
        }
        None => Check::pass("WSL2 environment", "WSL2 Linux kernel"),
    }
}

fn workspace_policy_check(context: &DoctorContext) -> Check {
    let mut problems = Vec::new();
    let mut root_count = 0;
    match &context.current_dir {
        Some(current_dir) => {
            if let Err(error) = path_policy::validate_linux_workspace_path(current_dir) {
                problems.push(format!("working directory is unsafe: {error}"));
            }
        }
        None => problems.push("cannot determine the working directory".to_owned()),
    }
    match &context.project_roots {
        Ok(roots) => root_count = roots.len(),
        Err(error) => problems.push(format!("project roots: {error}")),
    }
    for (label, result) in [
        ("workspace root", &context.workspace_root),
        ("state root", &context.state_root),
    ] {
        match result {
            Ok(path) => {
                if let Some(text) = path.to_str() {
                    if let Err(error) =
                        path_policy::validate_potential_workspace_path(text, None, None)
                    {
                        problems.push(format!("{label}: {error}"));
                    }
                } else {
                    problems.push(format!("{label} is not valid UTF-8"));
                }
            }
            Err(error) => problems.push(format!("{label}: {error}")),
        }
    }
    if problems.is_empty() {
        Check::pass(
            "Workspace path policy",
            format!(
                "working directory, state roots and {root_count} project root(s) satisfy the WSL2 ext4 policy"
            ),
        )
    } else {
        Check::fail("Workspace path policy", one_line(&problems.join("; "), 400))
    }
}

fn container_publication_check(
    context: &DoctorContext,
    core_url: Option<&CoreUrl>,
    runner: &dyn CommandRunner,
) -> Check {
    let name = match &context.container_name {
        Ok(name) => name.clone(),
        Err(error) => return Check::fail("Container publication policy", error.clone()),
    };
    let volume = match &context.volume {
        Ok(volume) => volume.clone(),
        Err(error) => return Check::fail("Container publication policy", error.clone()),
    };
    let image = match &context.image {
        Ok(image) => image.clone(),
        Err(error) => return Check::fail("Container publication policy", error.clone()),
    };
    if let Err(error) = podman::validate_container_name(&name) {
        return Check::fail("Container publication policy", error);
    }
    if let Err(error) = podman::validate_volume_name(&volume) {
        return Check::fail("Container publication policy", error);
    }
    if let Err(error) = podman::validate_image_reference(&image) {
        return Check::fail("Container publication policy", error);
    }
    let Some(url) = core_url else {
        return Check::fail(
            "Container publication policy",
            "cannot verify loopback publication without a valid Core URL",
        );
    };
    if !url.is_ipv4_localhost() {
        return Check::fail(
            "Container publication policy",
            "start publishes only to 127.0.0.1; FACTORY_CORE_URL must use 127.0.0.1 or localhost",
        );
    }
    let roots = context.project_roots.clone().unwrap_or_default();
    let args = crate::container::run_args(&RunSpec {
        name: &name,
        image: &image,
        volume: &volume,
        env_file: "/private/factory/core.env",
        core_model_env_file: None,
        core_model_fingerprint: "unset",
        host_port: url.port(),
        project_roots: &roots,
    });
    if let Err(error) = audit_container_args(&args, url.port()) {
        return Check::fail("Container publication policy", error);
    }
    match podman::container_state(runner, &name) {
        Ok(None) => Check::pass(
            "Container publication policy",
            "generated policy is loopback-only on the podman network with no host network/socket; container not present",
        ),
        Ok(Some(state)) => {
            let network = match podman::inspect_format(runner, &name, "{{.HostConfig.NetworkMode}}")
            {
                Ok(network) => network,
                Err(error) => return Check::fail("Container publication policy", error),
            };
            let lower_network = network.to_ascii_lowercase();
            if network.is_empty()
                || lower_network == "host"
                || lower_network.starts_with("container:")
                || lower_network.starts_with("service:")
            {
                return Check::fail(
                    "Container publication policy",
                    format!("container uses forbidden network mode {network:?}"),
                );
            }
            let ports =
                match podman::inspect_format(runner, &name, "{{json .HostConfig.PortBindings}}") {
                    Ok(ports) => ports,
                    Err(error) => return Check::fail("Container publication policy", error),
                };
            if ports.contains("0.0.0.0") || ports.contains("[::]") || ports.contains("\"::\"") {
                return Check::fail(
                    "Container publication policy",
                    "container publishes a port on a non-loopback interface",
                );
            }
            if !ports.contains("127.0.0.1") {
                return Check::fail(
                    "Container publication policy",
                    "container does not publish an explicit 127.0.0.1 loopback port",
                );
            }
            let mounts = match podman::inspect_format(runner, &name, "{{json .Mounts}}") {
                Ok(mounts) => mounts,
                Err(error) => return Check::fail("Container publication policy", error),
            };
            let lower_mounts = mounts.to_ascii_lowercase();
            if lower_mounts.contains("podman.sock") || lower_mounts.contains("docker.sock") {
                return Check::fail(
                    "Container publication policy",
                    "container mounts a host container runtime socket",
                );
            }
            Check::pass(
                "Container publication policy",
                format!("{state}; network={network}, loopback-only publication, no host socket"),
            )
        }
        Err(error) => Check::fail("Container publication policy", error),
    }
}

pub(crate) fn audit_container_args(args: &[String], port: u16) -> Result<(), String> {
    let expected_publish = format!("127.0.0.1:{port}:8765");
    let mut publishes = Vec::new();
    for (index, argument) in args.iter().enumerate() {
        let lower = argument.to_ascii_lowercase();
        if argument == "--publish" {
            publishes.push(args.get(index + 1).cloned().unwrap_or_default());
        }
        if let Some(value) = argument.strip_prefix("--publish=") {
            publishes.push(value.to_owned());
        }
        if argument == "--network=host"
            || argument == "--privileged"
            || argument.starts_with("--cap-add")
            || argument.starts_with("--pid=host")
            || argument.starts_with("--ipc=host")
            || argument.starts_with("--userns=host")
        {
            return Err(format!("forbidden container flag {argument}"));
        }
        if lower.contains("podman.sock") || lower.contains("docker.sock") {
            return Err("container arguments must not reference a runtime socket".to_owned());
        }
    }
    if publishes.len() != 1 || publishes[0] != expected_publish {
        return Err(format!(
            "expected exactly one loopback publication {expected_publish}"
        ));
    }
    for required in [
        "--network=podman",
        "--read-only",
        "--cap-drop=ALL",
        "--security-opt",
        "no-new-privileges",
    ] {
        if !args.iter().any(|argument| argument == required) {
            return Err(format!("missing required container flag {required}"));
        }
    }
    if !args
        .windows(2)
        .any(|pair| pair[0] == "--security-opt" && pair[1] == "no-new-privileges")
    {
        return Err("no-new-privileges is not paired with --security-opt".to_owned());
    }
    Ok(())
}

fn secret_boundary_checks(context: &DoctorContext) -> Vec<Check> {
    let mut checks = Vec::new();
    let mut problems = Vec::new();
    if let Some(argument) = context
        .invocation_args
        .iter()
        .find_map(|argument| secret_argument_name(argument))
    {
        problems.push(format!(
            "secret-like argument '{argument}' detected; credentials must not be passed on the command line"
        ));
    }
    let env_keys = secret_env_keys_present(context.env_names.iter().map(String::as_str));
    if !env_keys.is_empty() {
        let shown: Vec<&str> = env_keys.iter().take(5).map(String::as_str).collect();
        let suffix = if env_keys.len() > shown.len() {
            format!(" (+{} more)", env_keys.len() - shown.len())
        } else {
            String::new()
        };
        problems.push(format!(
            "Secret-like environment variable(s) set: {}{suffix}; credentials must not be carried in the process environment",
            shown.join(", ")
        ));
    }
    match &context.token_file {
        Ok(path) => match tokens::inspect(path) {
            Ok(None) => checks.push(Check::pass("Token file", "not created yet")),
            Ok(Some(values)) => {
                if let Some(log) = runtime_log_contains_secret(path, &values) {
                    checks.push(Check::fail(
                        "Token file",
                        format!("runtime log {log} contains a token value"),
                    ));
                } else {
                    checks.push(Check::pass(
                        "Token file",
                        "private 0600 token file is valid; runtime logs contain no token values",
                    ));
                }
            }
            Err(error) => {
                checks.push(Check::fail("Token file", one_line(&error, 400)));
            }
        },
        Err(error) => checks.push(Check::fail("Token file", one_line(error, 400))),
    }
    if problems.is_empty() {
        checks.push(Check::pass(
            "Secret boundary",
            "no Factory secrets in argv/environment; private env allowlists are enforced",
        ));
    } else {
        checks.push(Check::fail(
            "Secret boundary",
            one_line(&problems.join("; "), 400),
        ));
    }
    checks
}

fn runtime_log_contains_secret(token_file: &Path, values: &[String]) -> Option<String> {
    let runtime_dir = token_file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join("runtime");
    for name in ["supervisor.log", "worker.log"] {
        let path = runtime_dir.join(name);
        let Ok(file) = fs::File::open(&path) else {
            continue;
        };
        let mut buffer = Vec::new();
        if file
            .take(MAX_LOG_SCAN_BYTES)
            .read_to_end(&mut buffer)
            .is_err()
        {
            continue;
        }
        let text = String::from_utf8_lossy(&buffer);
        if values
            .iter()
            .any(|value| !value.is_empty() && text.contains(value))
        {
            return Some(name.to_owned());
        }
    }
    None
}

fn host_runtime_check(context: &DoctorContext) -> Check {
    let host_execution = context.host_execution.clone().unwrap_or(false);
    let roots_expected = context
        .project_roots
        .as_ref()
        .map(|roots| !roots.is_empty())
        .unwrap_or(false);
    if !host_execution || !roots_expected {
        return Check::pass("Host runtime binaries", "host execution disabled");
    }
    let dir = match &context.binary_dir {
        Ok(dir) => dir,
        Err(error) => return Check::fail("Host runtime binaries", error.clone()),
    };
    let mut missing = Vec::new();
    for name in ["factory-supervisor", "factory-worker"] {
        if !dir.join(name).is_file() {
            missing.push(name);
        }
    }
    if missing.is_empty() {
        Check::pass(
            "Host runtime binaries",
            format!(
                "factory-supervisor and factory-worker present in {}",
                dir.display()
            ),
        )
    } else {
        Check::fail(
            "Host runtime binaries",
            format!(
                "missing {} in {}; set FACTORY_BIN_DIR or build the binaries",
                missing.join(", "),
                dir.display()
            ),
        )
    }
}

fn check_image(context: &DoctorContext, runner: &dyn CommandRunner, checks: &mut Vec<Check>) {
    let image = match &context.image {
        Ok(image) => image,
        Err(error) => {
            checks.push(Check::fail("OCI runtime image", error.clone()));
            checks.push(Check::blocked(
                "OCI image digest",
                "OCI image reference is invalid",
            ));
            return;
        }
    };
    if let Err(error) = podman::validate_image_reference(image) {
        checks.push(Check::fail("OCI runtime image", error));
        checks.push(Check::blocked(
            "OCI image digest",
            "OCI image reference is invalid",
        ));
        return;
    }
    match podman::image_exists(runner, image) {
        Ok(true) => {
            checks.push(Check::pass(
                "OCI runtime image",
                format!("{image} is present"),
            ));
            match podman::image_digest(runner, image) {
                Ok(digest) => {
                    let short: String = digest.chars().take(19).collect();
                    checks.push(Check::pass(
                        "OCI image digest",
                        format!("{short}... (resolved sha256 digest)"),
                    ));
                }
                Err(error) => checks.push(Check::fail("OCI image digest", error)),
            }
        }
        Ok(false) => {
            checks.push(Check::fail(
                "OCI runtime image",
                format!("{image} is not present"),
            ));
            checks.push(Check::blocked(
                "OCI image digest",
                "OCI runtime image is not present",
            ));
        }
        Err(error) => {
            checks.push(Check::fail("OCI runtime image", error));
            checks.push(Check::blocked(
                "OCI image digest",
                "OCI runtime image could not be inspected",
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        collections::BTreeMap,
        fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
    };

    use factory_cli::command::{CommandOutput, CommandRunner};
    use factory_cli::report::Check;

    use super::{DoctorContext, audit_container_args, diagnose, runtime_log_contains_secret};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "factory-doctor-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct FakeRunner {
        calls: RefCell<Vec<Vec<String>>>,
        responses: BTreeMap<String, Result<CommandOutput, String>>,
    }

    impl FakeRunner {
        fn new() -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                responses: BTreeMap::new(),
            }
        }

        fn with(mut self, key: &str, response: Result<CommandOutput, String>) -> Self {
            self.responses.insert(key.to_owned(), response);
            self
        }

        fn ok(self, key: &str, stdout: &str) -> Self {
            self.with(key, Ok(CommandOutput::new(Some(0), stdout, "")))
        }

        fn successful_doctor(self) -> Self {
            let digest = format!("sha256:{}", "a".repeat(64));
            self.ok("--version", "podman version 5.2.0\n")
                .ok("info --format {{.Host.Security.Rootless}}", "true\n")
                .ok("compose version", "podman compose version 1.2.0\n")
                .ok("image exists localhost/software-factory-core:dev", "")
                .with(
                    "image inspect localhost/software-factory-core:dev --format {{.Digest}}",
                    Ok(CommandOutput::new(Some(0), format!("{digest}\n"), "")),
                )
                .with(
                    "container exists factory-core",
                    Ok(CommandOutput::new(Some(1), "", "")),
                )
        }

        fn call_strings(&self) -> Vec<String> {
            self.calls
                .borrow()
                .iter()
                .map(|args| args.join(" "))
                .collect()
        }
    }

    impl CommandRunner for FakeRunner {
        fn capture(&self, _program: &str, args: &[String]) -> Result<CommandOutput, String> {
            self.calls.borrow_mut().push(args.to_vec());
            let key = args.join(" ");
            self.responses
                .get(&key)
                .cloned()
                .unwrap_or_else(|| Err(format!("unexpected command: {key}")))
        }

        fn run_inherit(&self, _program: &str, _args: &[String]) -> Result<i32, String> {
            Err("doctor must not stream child commands".to_owned())
        }
    }

    fn context(temp: &TempDir) -> DoctorContext {
        DoctorContext {
            core_url: Ok("http://127.0.0.1:8765".to_owned()),
            core_url_is_explicit: false,
            image: Ok("localhost/software-factory-core:dev".to_owned()),
            container_name: Ok("factory-core".to_owned()),
            volume: Ok("factory-core-data".to_owned()),
            token_file: Ok(temp.0.join("core.env")),
            core_model: Ok(None),
            provider: Ok(None),
            project_roots: Ok(Vec::new()),
            host_execution: Ok(false),
            workspace_root: Ok(temp.0.join("workspaces")),
            state_root: Ok(temp.0.join("state")),
            binary_dir: Ok(temp.0.clone()),
            env_names: Vec::new(),
            wsl_distro: None,
            osrelease: Some("6.8.0-generic".to_owned()),
            current_dir: Some("/home/operator/src/software-factory".to_owned()),
            invocation_args: vec!["doctor".to_owned()],
            core_health: Some(Ok(200)),
        }
    }

    fn failed_checks(checks: &[Check]) -> Vec<&Check> {
        checks
            .iter()
            .filter(|check| check.is_required_failure())
            .collect()
    }

    #[test]
    fn doctor_passes_with_fake_successful_podman_and_never_mutates() {
        let temp = TempDir::new();
        let runner = FakeRunner::new().successful_doctor();
        let checks = diagnose(&context(&temp), &runner);
        assert!(failed_checks(&checks).is_empty(), "{checks:?}");
        assert!(checks.iter().any(|check| check.name() == "Podman Compose"));
        assert!(
            checks
                .iter()
                .any(|check| check.name() == "OCI image digest")
        );
        let calls = runner.call_strings();
        for call in &calls {
            let first = call.split_whitespace().next().unwrap_or_default();
            assert!(
                !matches!(
                    first,
                    "run" | "stop" | "rm" | "start" | "create" | "machine" | "volume"
                ),
                "doctor must be read-only, saw: {call}"
            );
        }
        assert!(calls.contains(&"container exists factory-core".to_owned()));
    }

    #[test]
    fn doctor_fails_closed_when_podman_or_compose_or_rootless_is_missing() {
        let temp = TempDir::new();
        let missing = FakeRunner::new();
        let checks = diagnose(&context(&temp), &missing);
        assert!(
            failed_checks(&checks)
                .iter()
                .any(|check| check.name() == "Podman executable")
        );

        let rootless_false = FakeRunner::new()
            .ok("--version", "podman version 5.2.0\n")
            .ok("info --format {{.Host.Security.Rootless}}", "false\n")
            .ok("compose version", "ok\n")
            .ok("image exists localhost/software-factory-core:dev", "")
            .with(
                "image inspect localhost/software-factory-core:dev --format {{.Digest}}",
                Ok(CommandOutput::new(
                    Some(0),
                    format!("sha256:{}\n", "a".repeat(64)),
                    "",
                )),
            )
            .with(
                "container exists factory-core",
                Ok(CommandOutput::new(Some(1), "", "")),
            );
        let checks = diagnose(&context(&temp), &rootless_false);
        assert!(
            failed_checks(&checks)
                .iter()
                .any(|check| check.name() == "Podman rootless")
        );

        let compose_fail = FakeRunner::new()
            .ok("--version", "podman version 5.2.0\n")
            .ok("info --format {{.Host.Security.Rootless}}", "true\n")
            .with(
                "compose version",
                Ok(CommandOutput::new(Some(1), "", "no compose provider")),
            )
            .ok("image exists localhost/software-factory-core:dev", "")
            .with(
                "image inspect localhost/software-factory-core:dev --format {{.Digest}}",
                Ok(CommandOutput::new(
                    Some(0),
                    format!("sha256:{}\n", "a".repeat(64)),
                    "",
                )),
            )
            .with(
                "container exists factory-core",
                Ok(CommandOutput::new(Some(1), "", "")),
            );
        let checks = diagnose(&context(&temp), &compose_fail);
        assert!(
            failed_checks(&checks)
                .iter()
                .any(|check| check.name() == "Podman Compose")
        );
    }

    #[test]
    fn doctor_fails_closed_on_missing_image_missing_digest_or_spawn_failure() {
        let temp = TempDir::new();

        let image_missing = FakeRunner::new()
            .ok("--version", "podman version 5.2.0\n")
            .ok("info --format {{.Host.Security.Rootless}}", "true\n")
            .ok("compose version", "ok\n")
            .with(
                "image exists localhost/software-factory-core:dev",
                Ok(CommandOutput::new(Some(1), "", "")),
            )
            .with(
                "container exists factory-core",
                Ok(CommandOutput::new(Some(1), "", "")),
            );
        let checks = diagnose(&context(&temp), &image_missing);
        assert!(
            failed_checks(&checks)
                .iter()
                .any(|check| check.name() == "OCI runtime image")
        );

        let digest_missing = FakeRunner::new()
            .ok("--version", "podman version 5.2.0\n")
            .ok("info --format {{.Host.Security.Rootless}}", "true\n")
            .ok("compose version", "ok\n")
            .ok("image exists localhost/software-factory-core:dev", "")
            .ok(
                "image inspect localhost/software-factory-core:dev --format {{.Digest}}",
                "",
            )
            .with(
                "container exists factory-core",
                Ok(CommandOutput::new(Some(1), "", "")),
            );
        let checks = diagnose(&context(&temp), &digest_missing);
        assert!(
            failed_checks(&checks)
                .iter()
                .any(|check| check.name() == "OCI image digest")
        );

        let spawn_failures = FakeRunner::new();
        let mut failing_context = context(&temp);
        failing_context.image = Ok("localhost/software-factory-core:dev".to_owned());
        let checks = diagnose(&failing_context, &spawn_failures);
        assert!(
            failed_checks(&checks)
                .iter()
                .any(|check| check.name() == "Podman executable")
        );
    }

    #[test]
    fn doctor_checks_wsl2_kernel_and_rejects_wsl1() {
        let temp = TempDir::new();
        let runner = FakeRunner::new().successful_doctor();
        let mut wsl1 = context(&temp);
        wsl1.wsl_distro = Some("Ubuntu".to_owned());
        wsl1.osrelease = Some("4.4.0-19041-Microsoft".to_owned());
        let checks = diagnose(&wsl1, &runner);
        assert!(
            failed_checks(&checks)
                .iter()
                .any(|check| check.name() == "WSL2 environment")
        );

        let runner = FakeRunner::new().successful_doctor();
        let mut wsl2 = context(&temp);
        wsl2.wsl_distro = Some("Ubuntu".to_owned());
        wsl2.osrelease = Some("5.15.153.1-microsoft-standard-WSL2".to_owned());
        let checks = diagnose(&wsl2, &runner);
        assert!(
            checks
                .iter()
                .any(|check| check.name() == "WSL2 environment" && !check.is_required_failure())
        );
    }

    #[test]
    fn doctor_rejects_unsafe_workspace_paths_and_mnt_c() {
        let temp = TempDir::new();
        let runner = FakeRunner::new().successful_doctor();
        let mut unsafe_context = context(&temp);
        unsafe_context.current_dir = Some("/mnt/c/Users/operator/project".to_owned());
        let checks = diagnose(&unsafe_context, &runner);
        let policy = checks
            .iter()
            .find(|check| check.name() == "Workspace path policy")
            .expect("path policy check");
        assert!(policy.is_required_failure());

        let mut bad_roots = context(&temp);
        bad_roots.project_roots =
            Err("invalid FACTORY_PROJECT_ROOTS entry: Windows drive path".to_owned());
        let runner = FakeRunner::new().successful_doctor();
        let checks = diagnose(&bad_roots, &runner);
        assert!(
            failed_checks(&checks)
                .iter()
                .any(|check| check.name() == "Workspace path policy")
        );
    }

    #[test]
    fn doctor_rejects_secret_arguments_and_environment_names_without_leaking_values() {
        let temp = TempDir::new();
        let runner = FakeRunner::new().successful_doctor();
        let mut secret_context = context(&temp);
        secret_context.invocation_args =
            vec!["doctor".to_owned(), "--token=super-secret".to_owned()];
        secret_context.env_names = vec!["FACTORY_MODEL_TOKEN".to_owned()];
        let checks = diagnose(&secret_context, &runner);
        let check = checks
            .iter()
            .find(|check| check.name() == "Secret boundary")
            .expect("secret check");
        assert!(check.is_required_failure());
        assert!(check.detail().contains("--token"), "{}", check.detail());
        assert!(
            check.detail().contains("FACTORY_MODEL_TOKEN"),
            "{}",
            check.detail()
        );
        assert!(
            !check.detail().contains("super-secret"),
            "{}",
            check.detail()
        );
    }

    #[test]
    fn doctor_detects_tokens_in_runtime_logs_and_bad_token_files() {
        let temp = TempDir::new();
        let token_path = temp.0.join("core.env");
        let content = [
            "FACTORY_WORKER_BOOTSTRAP_TOKEN=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "FACTORY_VERIFIER_TOKEN=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "FACTORY_REVIEWER_TOKEN=cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "FACTORY_ATTEMPT_GRANT_KEY=dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
            "FACTORY_SUPERVISOR_CAPABILITY_KEY=eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
            "",
        ]
        .join("\n");
        fs::write(&token_path, content).expect("token file");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).expect("chmod");
        }
        let runtime = temp.0.join("runtime");
        fs::create_dir(&runtime).expect("runtime dir");
        fs::write(
            runtime.join("worker.log"),
            "startup ok\ntoken=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
        )
        .expect("log");
        let runner = FakeRunner::new().successful_doctor();
        let mut log_context = context(&temp);
        log_context.token_file = Ok(token_path.clone());
        let checks = diagnose(&log_context, &runner);
        assert!(
            failed_checks(&checks)
                .iter()
                .any(|check| check.name() == "Token file")
        );
        assert!(
            !checks
                .iter()
                .any(|check| check.detail().contains("aaaaaaaaaaaaaaaa"))
        );

        let values = vec!["aaaaaaaaaaaaaaaa".repeat(4)];
        assert_eq!(
            runtime_log_contains_secret(&token_path, &values).as_deref(),
            Some("worker.log")
        );
        fs::write(runtime.join("worker.log"), "clean log\n").expect("rewrite");
        assert_eq!(runtime_log_contains_secret(&token_path, &values), None);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&token_path, fs::Permissions::from_mode(0o644)).expect("chmod");
            let checks = diagnose(&log_context, &runner);
            assert!(
                failed_checks(&checks)
                    .iter()
                    .any(|check| check.name() == "Token file")
            );
        }
    }

    #[test]
    fn doctor_checks_container_network_ports_and_sockets_when_present() {
        let temp = TempDir::new();
        let digest = format!("sha256:{}", "a".repeat(64));
        let base = || {
            FakeRunner::new()
                .ok("--version", "podman version 5.2.0\n")
                .ok("info --format {{.Host.Security.Rootless}}", "true\n")
                .ok("compose version", "ok\n")
                .ok("image exists localhost/software-factory-core:dev", "")
                .with(
                    "image inspect localhost/software-factory-core:dev --format {{.Digest}}",
                    Ok(CommandOutput::new(Some(0), format!("{digest}\n"), "")),
                )
                .with(
                    "container exists factory-core",
                    Ok(CommandOutput::new(Some(0), "", "")),
                )
                .ok(
                    "inspect --format {{.State.Status}} factory-core",
                    "running\n",
                )
                .ok(
                    "inspect --format {{.HostConfig.NetworkMode}} factory-core",
                    "host\n",
                )
                .ok(
                    "inspect --format {{json .HostConfig.PortBindings}} factory-core",
                    r#"{"8765/tcp":[{"HostIp":"0.0.0.0","HostPort":"8765"}]}"#,
                )
                .ok(
                    "inspect --format {{json .Mounts}} factory-core",
                    r#"[{"Source":"/run/podman/podman.sock"}]"#,
                )
        };
        let checks = diagnose(&context(&temp), &base());
        let policy = checks
            .iter()
            .find(|check| check.name() == "Container publication policy")
            .expect("policy check");
        assert!(policy.is_required_failure());
        assert!(policy.detail().contains("host"), "{}", policy.detail());

        let good = FakeRunner::new()
            .ok("--version", "podman version 5.2.0\n")
            .ok("info --format {{.Host.Security.Rootless}}", "true\n")
            .ok("compose version", "ok\n")
            .ok("image exists localhost/software-factory-core:dev", "")
            .with(
                "image inspect localhost/software-factory-core:dev --format {{.Digest}}",
                Ok(CommandOutput::new(Some(0), format!("{digest}\n"), "")),
            )
            .with(
                "container exists factory-core",
                Ok(CommandOutput::new(Some(0), "", "")),
            )
            .ok(
                "inspect --format {{.State.Status}} factory-core",
                "running\n",
            )
            .ok(
                "inspect --format {{.HostConfig.NetworkMode}} factory-core",
                "podman\n",
            )
            .ok(
                "inspect --format {{json .HostConfig.PortBindings}} factory-core",
                r#"{"8765/tcp":[{"HostIp":"127.0.0.1","HostPort":"8765"}]}"#,
            )
            .ok(
                "inspect --format {{json .Mounts}} factory-core",
                r#"[{"Source":"factory-core-data"}]"#,
            );
        let checks = diagnose(&context(&temp), &good);
        assert!(failed_checks(&checks).is_empty(), "{checks:?}");
    }

    #[test]
    fn doctor_audits_generated_container_arguments() {
        let args = vec![
            "run",
            "--name",
            "factory-core",
            "--publish",
            "127.0.0.1:8765:8765",
            "--read-only",
            "--cap-drop=ALL",
            "--security-opt",
            "no-new-privileges",
            "--network=podman",
            "--env-file",
            "/private/core.env",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
        assert!(audit_container_args(&args, 8765).is_ok());

        let mut host = args.clone();
        host.retain(|argument| argument != "--network=podman");
        host.push("--network=host".to_owned());
        assert!(audit_container_args(&host, 8765).is_err());

        let mut public = args.clone();
        public[5] = "0.0.0.0:8765:8765".to_owned();
        assert!(audit_container_args(&public, 8765).is_err());

        let mut socket = args.clone();
        socket.push("--volume".to_owned());
        socket.push("/run/podman/podman.sock:/run/podman/podman.sock".to_owned());
        assert!(audit_container_args(&socket, 8765).is_err());
    }

    #[test]
    fn doctor_requires_host_runtime_binaries_when_host_execution_is_enabled() {
        let temp = TempDir::new();
        let runner = FakeRunner::new().successful_doctor();
        let mut host_context = context(&temp);
        host_context.host_execution = Ok(true);
        host_context.project_roots = Ok(vec![temp.0.clone()]);
        let checks = diagnose(&host_context, &runner);
        assert!(
            failed_checks(&checks)
                .iter()
                .any(|check| check.name() == "Host runtime binaries")
        );

        for name in ["factory-supervisor", "factory-worker"] {
            fs::write(temp.0.join(name), "fake binary").expect("fake binary");
        }
        let runner = FakeRunner::new().successful_doctor();
        let checks = diagnose(&host_context, &runner);
        assert!(failed_checks(&checks).is_empty(), "{checks:?}");
    }

    #[test]
    fn doctor_checks_explicit_core_url_loopback_ipv4_policy() {
        let temp = TempDir::new();
        let runner = FakeRunner::new().successful_doctor();
        let mut ipv6 = context(&temp);
        ipv6.core_url = Ok("http://[::1]:8765".to_owned());
        ipv6.core_url_is_explicit = true;
        ipv6.core_health = Some(Ok(200));
        let checks = diagnose(&ipv6, &runner);
        assert!(
            failed_checks(&checks)
                .iter()
                .any(|check| check.name() == "Container publication policy")
        );
    }

    #[test]
    fn doctor_rejects_explicit_unhealthy_core() {
        let temp = TempDir::new();
        let runner = FakeRunner::new().successful_doctor();
        let mut unhealthy = context(&temp);
        unhealthy.core_url_is_explicit = true;
        unhealthy.core_health = Some(Ok(503));
        let checks = diagnose(&unhealthy, &runner);
        assert!(
            failed_checks(&checks)
                .iter()
                .any(|check| check.name() == "Core health")
        );
    }

    #[test]
    fn doctor_token_scan_is_bounded_to_existing_logs() {
        let temp = TempDir::new();
        let token = temp.0.join("core.env");
        assert_eq!(
            runtime_log_contains_secret(Path::new(&token), &["secret".to_owned()]),
            None
        );
    }
}
