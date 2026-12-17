//! Trusted host-side E2E bootstrap artifact.
//!
//! This binary is built in the development container and may be executed on the
//! host as a development/UAT convenience. It owns only the existing host
//! Podman/Compose process boundary: project/port/run-root scoping, ownership,
//! startup, status and cleanup. It does not embed Podman, expose a socket or
//! replace the independent Python scenario assertions.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const STAGES: &[(&str, &str)] = &[
    (
        "prepare",
        "create disposable Git fixture, model context and run layout",
    ),
    (
        "start",
        "start the canonical Compose stack and wait for readiness",
    ),
    ("enroll", "perform first-run owner enrollment"),
    ("import", "import the disposable Git repository"),
    (
        "freeze",
        "freeze an Action with functional and negative checks",
    ),
    ("delegate", "create the bounded owner delegation"),
    (
        "settings",
        "configure the deterministic gateway and profile",
    ),
    ("intake", "create the unified intake request"),
    ("assess", "run the bounded Lead assessment"),
    ("approve", "approve the exact frozen plan"),
    (
        "gate",
        "wait for candidate, receipts and deterministic gate",
    ),
    ("restart", "restart Core and verify persistence"),
    ("summary", "write the candidate-bound summary"),
];

const COMPOSE_FILES: &[&str] = &["compose.yaml", "compose.e2e.yaml"];
const DEFAULT_RUN_ROOT: &str = "/var/tmp/factory-e2e";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Options {
    project: String,
    port: u16,
    run_dir: PathBuf,
    build: bool,
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match dispatch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("factory-e2e: {error}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        None | Some("help" | "--help" | "-h") => {
            print_help();
            Ok(())
        }
        Some("list") => {
            print_stages();
            Ok(())
        }
        Some("plan") => plan(&args[1..]),
        Some("doctor") => doctor(),
        Some("up") => {
            let options = parse_options(&args[1..])?;
            up(&options)
        }
        Some("down") => {
            let options = parse_options(&args[1..])?;
            down(&options)
        }
        Some("status") => {
            let options = parse_options(&args[1..])?;
            status(&options)
        }
        Some("restart-core") => {
            let options = parse_options(&args[1..])?;
            restart_core(&options)
        }
        Some("bootstrap-code") => {
            let options = parse_options(&args[1..])?;
            bootstrap_code(&options)
        }
        Some(other) => Err(format!("unknown command {other:?}")),
    }
}

fn print_help() {
    println!(
        "factory-e2e — trusted host bootstrap for the existing Podman/Compose stack

Usage:
  factory-e2e list
  factory-e2e plan [--from STAGE] [--to STAGE]
  factory-e2e doctor
  factory-e2e up   --project NAME --port PORT --run-dir DIR [--build]
  factory-e2e down --project NAME --port PORT --run-dir DIR
  factory-e2e restart-core --project NAME --port PORT --run-dir DIR
  factory-e2e bootstrap-code --project NAME --port PORT --run-dir DIR
  factory-e2e status --project NAME --port PORT --run-dir DIR

This is development/UAT tooling, not the installed product. It never exposes a
Podman socket to a container, never uses a privileged coordinator service and
never becomes a product dependency. Python stage assertions remain independent."
    );
}

fn print_stages() {
    for (name, description) in STAGES {
        println!("{name:<12} {description}");
    }
}

fn optional_flag(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
}

fn plan(args: &[String]) -> Result<(), String> {
    let from = optional_flag(args, "--from").unwrap_or_else(|| STAGES[0].0.into());
    let to = optional_flag(args, "--to").unwrap_or_else(|| STAGES[STAGES.len() - 1].0.into());
    for name in selected_stages(&from, &to)? {
        println!("{name}");
    }
    Ok(())
}

fn selected_stages(from: &str, to: &str) -> Result<Vec<&'static str>, String> {
    let from_index = STAGES
        .iter()
        .position(|(name, _)| *name == from)
        .ok_or_else(|| format!("unknown stage: {from:?}"))?;
    let to_index = STAGES
        .iter()
        .position(|(name, _)| *name == to)
        .ok_or_else(|| format!("unknown stage: {to:?}"))?;
    if from_index > to_index {
        return Err(format!("stage range is reversed: {from} -> {to}"));
    }
    Ok(STAGES[from_index..=to_index]
        .iter()
        .map(|(name, _)| *name)
        .collect())
}

fn doctor() -> Result<(), String> {
    for file in COMPOSE_FILES {
        if !Path::new(file).is_file() {
            return Err(format!("missing Compose file: {file}"));
        }
    }
    let podman = Command::new("podman")
        .arg("--version")
        .output()
        .map_err(|error| format!("podman is not available: {error}"))?;
    if !podman.status.success() {
        return Err("podman --version failed".into());
    }
    let info = Command::new("podman")
        .args(["info", "--format", "{{.Host.Security.Rootless}}"])
        .output()
        .map_err(|error| format!("podman info failed: {error}"))?;
    if !info.status.success() || String::from_utf8_lossy(&info.stdout).trim() != "true" {
        return Err("rootless Podman is required".into());
    }
    println!("doctor: PASS (rootless podman, Compose files present)");
    Ok(())
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut project = None;
    let mut port = None;
    let mut run_dir = None;
    let mut build = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--project" => {
                index += 1;
                project = Some(
                    args.get(index)
                        .ok_or_else(|| "--project requires a value".to_string())?
                        .clone(),
                );
            }
            "--port" => {
                index += 1;
                let raw = args
                    .get(index)
                    .ok_or_else(|| "--port requires a value".to_string())?;
                port = Some(
                    raw.parse::<u16>()
                        .map_err(|_| format!("invalid port: {raw:?}"))?,
                );
            }
            "--run-dir" => {
                index += 1;
                run_dir = Some(PathBuf::from(
                    args.get(index)
                        .ok_or_else(|| "--run-dir requires a value".to_string())?,
                ));
            }
            "--build" => build = true,
            other => return Err(format!("unknown option: {other:?}")),
        }
        index += 1;
    }
    let project = validate_project(
        project
            .ok_or_else(|| "missing --project".to_string())?
            .as_str(),
    )?;
    let port = validate_port(port.ok_or_else(|| "missing --port".to_string())?)?;
    let run_dir = run_dir.ok_or_else(|| "missing --run-dir".to_string())?;
    Ok(Options {
        project,
        port,
        run_dir,
        build,
    })
}

fn validate_project(value: &str) -> Result<String, String> {
    let project = value.trim();
    if project.is_empty()
        || project == "software-factory"
        || !project.contains("e2e")
        || !project.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        })
    {
        return Err(
            "project must be dedicated, contain 'e2e' and not be 'software-factory'".into(),
        );
    }
    Ok(project.to_string())
}

fn validate_port(port: u16) -> Result<u16, String> {
    if port == 0 || port == 8893 || port == 18893 {
        return Err("port must be non-zero and must not be 8893/18893".into());
    }
    Ok(port)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RunMarker {
    project: String,
    port: u16,
}

fn parse_run_marker(content: &str) -> Result<RunMarker, String> {
    let mut project = None;
    let mut port = None;
    for line in content.lines().filter(|line| !line.trim().is_empty()) {
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("invalid ownership line: {line:?}"))?;
        match key {
            "project" => {
                if project.replace(value.to_string()).is_some() {
                    return Err("duplicate project in ownership marker".into());
                }
            }
            "port" => {
                let parsed = value
                    .parse::<u16>()
                    .map_err(|_| format!("invalid ownership port: {value:?}"))?;
                if port.replace(parsed).is_some() {
                    return Err("duplicate port in ownership marker".into());
                }
            }
            "created" => {}
            other => return Err(format!("unknown ownership key: {other:?}")),
        }
    }
    Ok(RunMarker {
        project: project.ok_or_else(|| "ownership marker missing project".to_string())?,
        port: port.ok_or_else(|| "ownership marker missing port".to_string())?,
    })
}

fn validate_owned_run(options: &Options) -> Result<(), String> {
    let marker = options.run_dir.join("run.json");
    if !marker.is_file() {
        return Err(format!(
            "refusing unowned run directory: {}",
            options.run_dir.display()
        ));
    }
    let content = fs::read_to_string(&marker)
        .map_err(|error| format!("cannot read ownership marker: {error}"))?;
    let parsed = parse_run_marker(&content)?;
    if parsed.project != options.project || parsed.port != options.port {
        return Err("run directory belongs to another project or port".into());
    }
    Ok(())
}

fn e2e_run_root() -> PathBuf {
    env::var_os("FACTORY_E2E_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_RUN_ROOT))
}

fn resolve_allow_missing(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("path is empty".into());
    }
    if path
        .components()
        .any(|component| component == std::path::Component::ParentDir)
    {
        return Err(format!("path must not contain '..': {}", path.display()));
    }
    let mut current = path.to_path_buf();
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    loop {
        match current.canonicalize() {
            Ok(mut resolved) => {
                for component in suffix.iter().rev() {
                    resolved.push(component);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let name = current
                    .file_name()
                    .ok_or_else(|| {
                        format!("cannot resolve {}: no existing ancestor", path.display())
                    })?
                    .to_os_string();
                suffix.push(name);
                if !current.pop() {
                    return Err(format!(
                        "cannot resolve {}: reached the filesystem root",
                        path.display()
                    ));
                }
            }
            Err(error) => return Err(format!("cannot resolve {}: {error}", path.display())),
        }
    }
}

fn validate_run_root(run_dir: &Path, root: &Path) -> Result<(), String> {
    let canonical_root = resolve_allow_missing(root)
        .map_err(|error| format!("cannot resolve E2E run root {}: {error}", root.display()))?;
    let canonical_run = resolve_allow_missing(run_dir).map_err(|error| {
        format!(
            "cannot resolve run directory {} before use: {error}",
            run_dir.display()
        )
    })?;
    if canonical_run == canonical_root || !canonical_run.starts_with(&canonical_root) {
        return Err(format!(
            "refusing run directory outside the E2E run root: {} (root {})",
            canonical_run.display(),
            canonical_root.display()
        ));
    }
    Ok(())
}

fn reject_root_identity(euid: u32) -> Result<(), String> {
    if euid == 0 {
        return Err(
            "refusing lifecycle command as root: bootstrap code and run directories must be owned by the invoking non-root developer user"
                .into(),
        );
    }
    Ok(())
}

fn require_non_root_identity() -> Result<(), String> {
    let (uid, _gid) = validate_dev_identity()?;
    reject_root_identity(uid)
}

fn require_owned_run_in_root(options: &Options, root: &Path) -> Result<(), String> {
    validate_owned_run(options)?;
    validate_run_root(&options.run_dir, root)
}

fn host_identity() -> (u32, u32) {
    unsafe { (libc::geteuid(), libc::getegid()) }
}

fn validate_dev_identity_values(
    host_uid: u32,
    host_gid: u32,
    dev_uid: Option<&str>,
    dev_gid: Option<&str>,
) -> Result<(), String> {
    for (name, observed, expected) in [
        ("DEV_UID", dev_uid, host_uid),
        ("DEV_GID", dev_gid, host_gid),
    ] {
        if let Some(observed) = observed {
            let parsed = observed
                .trim()
                .parse::<u32>()
                .map_err(|_| format!("{name} must be numeric: {observed:?}"))?;
            if parsed != expected {
                return Err(format!(
                    "{name}={parsed} does not match the invoking host id {expected}; refusing to map a different container user"
                ));
            }
        }
    }
    Ok(())
}

fn validate_dev_identity() -> Result<(u32, u32), String> {
    let (uid, gid) = host_identity();
    validate_dev_identity_values(
        uid,
        gid,
        env::var("DEV_UID").ok().as_deref(),
        env::var("DEV_GID").ok().as_deref(),
    )?;
    Ok((uid, gid))
}

fn ensure_run_dir(options: &Options) -> Result<(), String> {
    if options.run_dir.exists() {
        return validate_owned_run(options);
    }
    for directory in [
        options.run_dir.join("logs"),
        options.run_dir.join("git/server"),
        options.run_dir.join("model"),
    ] {
        fs::create_dir_all(directory)
            .map_err(|error| format!("cannot create run directory: {error}"))?;
    }
    let mut marker = fs::File::create(options.run_dir.join("run.json"))
        .map_err(|error| format!("cannot create ownership marker: {error}"))?;
    writeln!(marker, "project={}", options.project)
        .and_then(|()| writeln!(marker, "port={}", options.port))
        .and_then(|()| writeln!(marker, "created={}", timestamp()))
        .map_err(|error| format!("cannot write ownership marker: {error}"))
}

fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

fn compose(options: &Options, arguments: &[&str]) -> Command {
    let (uid, gid) = host_identity();
    let mut command = Command::new("podman");
    command.arg("compose").arg("-p").arg(&options.project);
    for file in COMPOSE_FILES {
        command.arg("-f").arg(file);
    }
    command.args(arguments);
    command
        .current_dir(env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
        .env("COMPOSE_PROJECT_NAME", &options.project)
        .env("DEV_UID", uid.to_string())
        .env("DEV_GID", gid.to_string())
        .env("FACTORY_PORT", options.port.to_string())
        .env("FACTORY_E2E_ROOT", e2e_run_root())
        .env("FACTORY_E2E_RUN_DIR", &options.run_dir)
        .env("FACTORY_E2E_GIT_DIR", options.run_dir.join("git/server"))
        .env("FACTORY_E2E_MODEL_DIR", options.run_dir.join("model"))
        .env("FACTORY_E2E_PROVIDER", "fixture")
        .env("FACTORY_PROVIDER_KIND", "fixture")
        .env("FACTORY_E2E_GITHUB", "fake")
        .env("FACTORY_E2E_BROWSER", "none");
    command
}

fn up(options: &Options) -> Result<(), String> {
    require_non_root_identity()?;
    validate_run_root(&options.run_dir, &e2e_run_root())?;
    ensure_run_dir(options)?;
    let mode = if options.build {
        "--build"
    } else {
        "--no-build"
    };
    let status = compose(options, &["up", "-d", mode])
        .status()
        .map_err(|error| format!("cannot start Compose: {error}"))?;
    if !status.success() {
        return Err("Compose up failed".into());
    }
    wait_ready(options.port)?;
    println!(
        "factory-e2e: stack ready project={} port={}",
        options.project, options.port
    );
    Ok(())
}

fn down(options: &Options) -> Result<(), String> {
    require_non_root_identity()?;
    require_owned_run_in_root(options, &e2e_run_root())?;
    let status = compose(options, &["down", "-v", "--remove-orphans"])
        .status()
        .map_err(|error| format!("cannot stop Compose: {error}"))?;
    if !status.success() {
        return Err("Compose down failed".into());
    }
    verify_project_empty(options)?;
    fs::remove_dir_all(&options.run_dir).map_err(|error| {
        format!(
            "cannot remove owned run directory {}: {error}",
            options.run_dir.display()
        )
    })?;
    println!("factory-e2e: stack stopped project={}", options.project);
    Ok(())
}

fn verify_project_empty(options: &Options) -> Result<(), String> {
    let filter = format!("label=com.docker.compose.project={}", options.project);
    let checks = [
        (
            "containers",
            vec![
                "ps".to_string(),
                "-a".to_string(),
                "--filter".to_string(),
                filter.clone(),
                "--format".to_string(),
                "{{.Names}}".to_string(),
            ],
        ),
        (
            "volumes",
            vec![
                "volume".to_string(),
                "ls".to_string(),
                "--filter".to_string(),
                filter.clone(),
                "--format".to_string(),
                "{{.Name}}".to_string(),
            ],
        ),
        (
            "networks",
            vec![
                "network".to_string(),
                "ls".to_string(),
                "--filter".to_string(),
                filter,
                "--format".to_string(),
                "{{.Name}}".to_string(),
            ],
        ),
    ];
    for (label, arguments) in checks {
        let output = Command::new("podman")
            .args(arguments)
            .output()
            .map_err(|error| format!("cannot inspect {label}: {error}"))?;
        if !output.status.success() {
            return Err(format!("podman {label} inspection failed"));
        }
        let remaining = String::from_utf8_lossy(&output.stdout);
        if !remaining.trim().is_empty() {
            return Err(format!(
                "project still has {label} after down: {}",
                remaining.trim()
            ));
        }
    }
    Ok(())
}

fn restart_core(options: &Options) -> Result<(), String> {
    require_non_root_identity()?;
    require_owned_run_in_root(options, &e2e_run_root())?;
    let status = compose(options, &["restart", "core"])
        .status()
        .map_err(|error| format!("cannot restart Core: {error}"))?;
    if !status.success() {
        return Err("Compose restart core failed".into());
    }
    wait_ready(options.port)?;
    println!("factory-e2e: core restarted project={}", options.project);
    Ok(())
}

fn bootstrap_code(options: &Options) -> Result<(), String> {
    require_non_root_identity()?;
    require_owned_run_in_root(options, &e2e_run_root())?;
    let output = compose(
        options,
        &[
            "exec",
            "-T",
            "core",
            "/usr/local/bin/factory-core",
            "issue-bootstrap-code",
        ],
    )
    .output()
    .map_err(|error| format!("cannot execute fixed bootstrap-code command: {error}"))?;
    if !output.status.success() {
        return Err("fixed bootstrap-code command failed; stdout was not logged".into());
    }
    let code =
        String::from_utf8(output.stdout).map_err(|_| "bootstrap code was not UTF-8".to_string())?;
    let code = code.trim();
    if code.is_empty() || code == "OWNER_ALREADY_ENROLLED" {
        return Err("bootstrap code was empty or the owner was already enrolled".into());
    }
    let path = options.run_dir.join("bootstrap-code");
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)
            .map_err(|error| {
                format!(
                    "cannot create bootstrap code securely (0600, create_new, no-follow): {error}"
                )
            })?;
        file.write_all(code.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|error| format!("cannot write bootstrap code file: {error}"))?;
    }
    #[cfg(not(unix))]
    {
        return Err("secure bootstrap code channel requires unix".into());
    }
    println!("factory-e2e: bootstrap code written to {}", path.display());
    Ok(())
}

fn status(options: &Options) -> Result<(), String> {
    let output = Command::new("podman")
        .args([
            "ps",
            "-a",
            "--filter",
            &format!("label=com.docker.compose.project={}", options.project),
            "--format",
            "{{.Names}} {{.Status}}",
        ])
        .output()
        .map_err(|error| format!("cannot inspect containers: {error}"))?;
    if !output.status.success() {
        return Err("podman ps failed".into());
    }
    print!("{}", String::from_utf8_lossy(&output.stdout));
    Ok(())
}

fn wait_ready(port: u16) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(120);
    while Instant::now() < deadline {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    Err(format!("Core port {port} did not become ready"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_args() -> Vec<String> {
        vec![
            "--project".into(),
            "factory-e2e-test".into(),
            "--port".into(),
            "19091".into(),
            "--run-dir".into(),
            "/tmp/factory-e2e-test-run".into(),
        ]
    }

    #[test]
    fn rejects_shared_and_foreign_projects() {
        assert!(validate_project("software-factory").is_err());
        assert!(validate_project("other").is_err());
        assert!(validate_project("bad project").is_err());
        assert_eq!(
            validate_project("factory-e2e-test").unwrap(),
            "factory-e2e-test"
        );
    }

    #[test]
    fn rejects_reserved_ports() {
        assert!(validate_port(0).is_err());
        assert!(validate_port(8893).is_err());
        assert!(validate_port(18893).is_err());
        assert_eq!(validate_port(19091).unwrap(), 19091);
    }

    #[test]
    fn selects_an_inclusive_stage_range() {
        assert_eq!(
            selected_stages("start", "gate").unwrap(),
            vec![
                "start", "enroll", "import", "freeze", "delegate", "settings", "intake", "assess",
                "approve", "gate"
            ]
        );
        assert!(selected_stages("gate", "start").is_err());
        assert!(selected_stages("missing", "summary").is_err());
    }

    #[test]
    fn dev_identity_must_match_the_invoking_host_ids() {
        assert!(validate_dev_identity_values(1000, 1000, None, None).is_ok());
        assert!(validate_dev_identity_values(1000, 1000, Some("1000"), Some("1000")).is_ok());
        assert!(validate_dev_identity_values(1000, 1000, Some("1001"), Some("1000")).is_err());
        assert!(validate_dev_identity_values(1000, 1000, Some("1000"), Some("1001")).is_err());
        assert!(validate_dev_identity_values(1000, 1000, Some("abc"), None).is_err());
    }

    #[test]
    fn ownership_marker_is_project_and_port_scoped() {
        let run_dir = env::temp_dir().join(format!(
            "factory-e2e-ownership-{}-{}",
            std::process::id(),
            timestamp()
        ));
        let options = parse_options(&base_args()).unwrap();
        let mut options = Options {
            run_dir: run_dir.clone(),
            ..options
        };
        ensure_run_dir(&options).unwrap();
        ensure_run_dir(&options).unwrap();
        options.project = "factory-e2e-other".into();
        assert!(ensure_run_dir(&options).is_err());
        let mut prefix = parse_options(&base_args()).unwrap();
        prefix.run_dir = run_dir.clone();
        prefix.project = "factory-e2e-test-prefix".into();
        assert!(validate_owned_run(&prefix).is_err());
        let mut port_prefix = parse_options(&base_args()).unwrap();
        port_prefix.run_dir = run_dir.clone();
        port_prefix.port = 1909;
        assert!(validate_owned_run(&port_prefix).is_err());
        let _ = fs::remove_dir_all(run_dir);
    }

    #[test]
    fn down_refuses_run_directories_outside_the_e2e_root() {
        let root = env::temp_dir().join(format!(
            "factory-e2e-root-{}-{}",
            std::process::id(),
            timestamp()
        ));
        fs::create_dir_all(root.join("owned")).unwrap();
        assert!(validate_run_root(&root.join("owned"), &root).is_ok());
        assert!(validate_run_root(&root.join("created-later"), &root).is_ok());
        assert!(validate_run_root(&root, &root).is_err());
        let outside = parse_options(&[
            "--project".into(),
            "factory-e2e-test".into(),
            "--port".into(),
            "19091".into(),
            "--run-dir".into(),
            "/tmp".into(),
        ])
        .unwrap();
        assert!(validate_run_root(&outside.run_dir, &root).is_err());
        let outside_dir = env::temp_dir().join(format!(
            "factory-e2e-outside-{}-{}",
            std::process::id(),
            timestamp()
        ));
        let mut outside_owned = parse_options(&base_args()).unwrap();
        outside_owned.run_dir = outside_dir.clone();
        ensure_run_dir(&outside_owned).unwrap();
        let error = require_owned_run_in_root(&outside_owned, &root).unwrap_err();
        assert!(error.contains("outside the E2E run root"), "{error}");
        let _ = fs::remove_dir_all(outside_dir);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn lifecycle_commands_refuse_root_identity() {
        assert!(reject_root_identity(0).is_err());
        assert!(reject_root_identity(1000).is_ok());
    }
}
