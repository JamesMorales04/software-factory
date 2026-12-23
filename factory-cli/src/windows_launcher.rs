//! Portable Windows launcher logic: fail-closed WSL2/Podman Machine preflight,
//! workspace path translation and argument construction for the Linux `factory`
//! CLI.
//!
//! The Windows-only binary entry point in `src/bin/factory-launcher.rs` only
//! supplies the real process runner and exit code. Every decision and failure
//! path is implemented here so it is unit-testable on Linux with a fake
//! [`CommandRunner`].

use crate::{
    command::CommandRunner,
    path_policy::{
        PathPolicyError, TranslatedPath, translate_windows_display_path, validate_distro_name,
        validate_linux_executable_path, validate_linux_workspace_path,
    },
    report::Check,
    secret_boundary::secret_argument_name,
    text::one_line,
};

pub const DEFAULT_MACHINE: &str = "podman-machine-default";
pub const DEFAULT_FACTORY_BIN: &str = "/usr/local/bin/factory";
pub const ENV_DISTRO: &str = "FACTORY_WSL_DISTRO";
pub const ENV_MACHINE: &str = "FACTORY_PODMAN_MACHINE";
pub const ENV_FACTORY_BIN: &str = "FACTORY_WSL_FACTORY_BIN";
pub const ENV_WINDOWS_CWD: &str = "FACTORY_LAUNCHER_WINDOWS_CWD";

const WSL_LIST_ARGS: [&str; 2] = ["--list", "--verbose"];
const WSL_PROGRAM: &str = "wsl.exe";
const PODMAN_PROGRAM: &str = "podman";

/// Environment variables forwarded from the Windows process to `wsl.exe` and
/// `podman.exe`. Everything else (including any Factory/provider secrets) is
/// dropped before spawning a child process.
pub const WINDOWS_ENV_ALLOWLIST: &[&str] = &[
    "APPDATA",
    "COMSPEC",
    "HOMEDRIVE",
    "HOMEPATH",
    "LOCALAPPDATA",
    "PATH",
    "PATHEXT",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "WINDIR",
];

pub const LAUNCHER_HELP: &str = "\
Software Factory Windows launcher

Usage:
  factory-launcher --distro <wsl-distro> [options] <factory-command> [args...]
  factory-launcher --help

Launcher options (before the factory command):
  --distro <name>      WSL distribution name (or FACTORY_WSL_DISTRO)
  --machine <name>     Podman Machine name (default podman-machine-default or
                       FACTORY_PODMAN_MACHINE)
  --factory-bin <path> Linux factory binary inside WSL2
                       (default /usr/local/bin/factory or
                       FACTORY_WSL_FACTORY_BIN)
  --                   End launcher options; pass the rest to factory

Actions:
  Runs WSL2/Podman Machine preflight, then invokes the Linux factory CLI through
  wsl.exe with the caller's working directory mapped only when it is inside
  WSL2 ext4. stdout/stderr stream and the exit code is propagated.
  'doctor' runs the Windows preflight in check-only mode (no machine start) and
  then invokes the Linux 'factory doctor'.
  'open', 'start', 'stop', 'logs', 'status' are forwarded to the Linux CLI.

This launcher owns no Factory authority or secrets; it never falls back to a
Windows-native Factory process, host networking or credentials on the command
line.
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherOptions {
    pub distribution: String,
    pub machine: String,
    pub factory_bin: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherAction {
    Help,
    Run(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLauncher {
    pub options: LauncherOptions,
    pub action: LauncherAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MachineStartMode {
    CheckOnly,
    StartIfStopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WslDistribution {
    pub name: String,
    pub state: String,
    pub version: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineInfo {
    pub name: String,
    pub state: String,
    pub running: bool,
    pub backend: String,
    pub rootful: Option<bool>,
}

fn env_value<'a>(environment: &'a [(String, String)], key: &str) -> Option<&'a str> {
    environment
        .iter()
        .find(|(candidate, _)| candidate.eq_ignore_ascii_case(key))
        .map(|(_, value)| value.as_str())
}

/// Parses launcher arguments and environment without touching the real process
/// state. Options must precede the factory command so arguments to `factory`
/// are forwarded verbatim.
pub fn parse_launcher(
    args: &[String],
    environment: &[(String, String)],
) -> Result<ParsedLauncher, String> {
    if args.is_empty() {
        return Err("missing factory command; run 'factory-launcher --help'".to_owned());
    }
    let mut distro: Option<String> = None;
    let mut machine: Option<String> = None;
    let mut factory_bin: Option<String> = None;
    let mut factory_args: Vec<String> = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let argument = &args[index];
        if argument == "--help" || argument == "-h" {
            if index == 0 && args.len() == 1 {
                return Ok(ParsedLauncher {
                    options: LauncherOptions {
                        distribution: String::new(),
                        machine: String::new(),
                        factory_bin: String::new(),
                    },
                    action: LauncherAction::Help,
                });
            }
            return Err("--help must be used alone".to_owned());
        }
        if argument == "--" {
            factory_args.extend_from_slice(&args[index + 1..]);
            break;
        }
        if let Some(value) = argument.strip_prefix("--distro=") {
            distro = Some(require_nonempty("--distro", value)?);
            index += 1;
            continue;
        }
        if argument == "--distro" {
            let value = args
                .get(index + 1)
                .ok_or_else(|| "--distro requires a WSL distribution name".to_owned())?;
            distro = Some(require_nonempty("--distro", value)?);
            index += 2;
            continue;
        }
        if let Some(value) = argument.strip_prefix("--machine=") {
            machine = Some(require_nonempty("--machine", value)?);
            index += 1;
            continue;
        }
        if argument == "--machine" {
            let value = args
                .get(index + 1)
                .ok_or_else(|| "--machine requires a Podman Machine name".to_owned())?;
            machine = Some(require_nonempty("--machine", value)?);
            index += 2;
            continue;
        }
        if let Some(value) = argument.strip_prefix("--factory-bin=") {
            factory_bin = Some(require_nonempty("--factory-bin", value)?);
            index += 1;
            continue;
        }
        if argument == "--factory-bin" {
            let value = args
                .get(index + 1)
                .ok_or_else(|| "--factory-bin requires a Linux path".to_owned())?;
            factory_bin = Some(require_nonempty("--factory-bin", value)?);
            index += 2;
            continue;
        }
        if argument.starts_with('-') {
            let label = secret_argument_name(argument).unwrap_or_else(|| one_line(argument, 80));
            return Err(format!(
                "unknown launcher option '{label}'; run 'factory-launcher --help'"
            ));
        }
        if argument.starts_with('/') || argument.starts_with('\\') {
            return Err("launcher options must precede the factory command".to_owned());
        }
        factory_args.extend_from_slice(&args[index..]);
        break;
    }

    let distribution = distro
        .or_else(|| env_value(environment, ENV_DISTRO).map(str::to_owned))
        .ok_or_else(|| {
            format!("WSL distribution is required; pass --distro <name> or set {ENV_DISTRO}")
        })?;
    validate_distro_name(&distribution).map_err(|error| error.to_string())?;
    let machine = machine
        .or_else(|| env_value(environment, ENV_MACHINE).map(str::to_owned))
        .unwrap_or_else(|| DEFAULT_MACHINE.to_owned());
    validate_machine_name(&machine)?;
    let factory_bin = factory_bin
        .or_else(|| env_value(environment, ENV_FACTORY_BIN).map(str::to_owned))
        .unwrap_or_else(|| DEFAULT_FACTORY_BIN.to_owned());
    let factory_bin = validate_linux_executable_path(&factory_bin)
        .map_err(|error| format!("invalid --factory-bin: {error}"))?;

    if factory_args.is_empty() {
        return Err("missing factory command; run 'factory-launcher --help'".to_owned());
    }
    for argument in &factory_args {
        if let Some(name) = secret_argument_name(argument) {
            return Err(format!(
                "credentials must not be passed on the launcher command line (found '{name}'); use private env files inside WSL2"
            ));
        }
    }
    Ok(ParsedLauncher {
        options: LauncherOptions {
            distribution,
            machine,
            factory_bin,
        },
        action: LauncherAction::Run(factory_args),
    })
}

fn require_nonempty(option: &str, value: &str) -> Result<String, String> {
    if value.is_empty() {
        return Err(format!("{option} must not be empty"));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("{option} must not contain control characters"));
    }
    Ok(value.to_owned())
}

fn validate_machine_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 64
        || name.starts_with('-')
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(
            "Podman Machine name must be non-empty and contain only ASCII letters, digits, '.', '_' or '-'"
                .to_owned(),
        );
    }
    Ok(())
}

/// Decodes `wsl.exe` output, which is often UTF-16LE with a BOM on Windows.
pub fn decode_windows_text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return decode_utf16(&bytes[2..], true);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return decode_utf16(&bytes[2..], false);
    }
    if bytes.len() >= 4 && bytes.len().is_multiple_of(2) {
        let sample = bytes.len().min(40);
        let zeroes_on_odd = bytes[..sample]
            .iter()
            .skip(1)
            .step_by(2)
            .filter(|byte| **byte == 0)
            .count();
        if zeroes_on_odd >= sample / 4 && sample > 0 {
            return decode_utf16(bytes, true);
        }
    }
    String::from_utf8_lossy(bytes)
        .trim_start_matches('\u{feff}')
        .to_owned()
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|chunk| {
            if little_endian {
                u16::from_le_bytes([chunk[0], chunk[1]])
            } else {
                u16::from_be_bytes([chunk[0], chunk[1]])
            }
        })
        .collect();
    char::decode_utf16(units)
        .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect::<String>()
        .trim_end_matches('\0')
        .to_owned()
}

/// Parses `wsl.exe --list --verbose` output.
pub fn parse_wsl_distribution_list(text: &str) -> Result<Vec<WslDistribution>, String> {
    if text.trim().is_empty() {
        return Err("wsl.exe --list --verbose returned no output".to_owned());
    }
    let mut distributions = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() {
            continue;
        }
        let line = line.trim_start_matches('*').trim_start();
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 3 {
            continue;
        }
        let Some(version) = tokens.last().and_then(|value| value.parse::<u8>().ok()) else {
            continue;
        };
        let name = tokens[0].to_owned();
        if name.is_empty() || validate_distro_name(&name).is_err() {
            continue;
        }
        let state = tokens[1..tokens.len() - 1].join(" ");
        distributions.push(WslDistribution {
            name,
            state,
            version,
        });
    }
    Ok(distributions)
}

/// Parses `podman machine ls --format json` (or `inspect`) output for one
/// machine.
pub fn parse_machine_info(output: &[u8], machine: &str) -> Result<MachineInfo, String> {
    let text = decode_windows_text(output);
    let text = text.trim();
    if text.is_empty() {
        return Err("podman machine list returned no JSON output".to_owned());
    }
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| {
        format!(
            "podman machine list returned invalid JSON: {}",
            one_line(&error.to_string(), 160)
        )
    })?;
    let items: Vec<&serde_json::Value> = match &value {
        serde_json::Value::Array(items) => items.iter().collect(),
        serde_json::Value::Object(_) => vec![&value],
        _ => {
            return Err("podman machine list JSON must be an array or object".to_owned());
        }
    };
    let entry = items
        .iter()
        .find(|item| {
            item.as_object()
                .and_then(|object| object.get("Name"))
                .and_then(serde_json::Value::as_str)
                == Some(machine)
        })
        .ok_or_else(|| {
            format!(
                "Podman Machine '{machine}' is not present; initialize it with the WSL2 backend before using the launcher"
            )
        })?;
    let object = entry
        .as_object()
        .ok_or_else(|| "Podman Machine entry is not an object".to_owned())?;
    let backend = ["VMType", "vmType", "Backend", "backend"]
        .iter()
        .find_map(|key| object.get(*key).and_then(serde_json::Value::as_str))
        .ok_or_else(|| {
            format!("Podman Machine '{machine}' does not report a backend type; cannot verify WSL2")
        })?
        .to_owned();
    let state_field = object
        .get("State")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let running_flag = object.get("Running").and_then(serde_json::Value::as_bool);
    let running = running_flag.unwrap_or_else(|| {
        state_field
            .as_deref()
            .is_some_and(|state| state.eq_ignore_ascii_case("running"))
    });
    let state = state_field.unwrap_or_else(|| {
        if running {
            "Running".to_owned()
        } else {
            "Stopped".to_owned()
        }
    });
    let rootful = object.get("Rootful").and_then(serde_json::Value::as_bool);
    Ok(MachineInfo {
        name: machine.to_owned(),
        state,
        running,
        backend,
        rootful,
    })
}

fn wsl_list(runner: &dyn CommandRunner) -> Result<Vec<WslDistribution>, String> {
    let args: Vec<String> = WSL_LIST_ARGS.iter().map(|arg| (*arg).to_owned()).collect();
    let output = runner
        .capture(WSL_PROGRAM, &args)
        .map_err(|error| format!("wsl.exe is unavailable: {error}"))?;
    if !output.success() {
        return Err(format!(
            "wsl.exe {} exited with {}: {}",
            WSL_LIST_ARGS.join(" "),
            output.status_text(),
            output.diagnostic()
        ));
    }
    let text = decode_windows_text(&output.stdout);
    let text = if text.trim().is_empty() {
        decode_windows_text(&output.stderr)
    } else {
        text
    };
    parse_wsl_distribution_list(&text)
}

/// Checks that the configured distribution is installed as WSL2. In
/// `StartIfStopped` mode it also starts/executes a trivial command inside the
/// distribution; `CheckOnly` never starts anything.
pub fn check_wsl_distribution(
    runner: &dyn CommandRunner,
    options: &LauncherOptions,
    mode: MachineStartMode,
) -> Check {
    let distributions = match wsl_list(runner) {
        Ok(distributions) => distributions,
        Err(error) => return Check::fail("WSL2 distribution", one_line(&error, 400)),
    };
    let Some(distribution) = distributions
        .iter()
        .find(|candidate| candidate.name.eq_ignore_ascii_case(&options.distribution))
    else {
        let names: Vec<&str> = distributions
            .iter()
            .take(8)
            .map(|candidate| candidate.name.as_str())
            .collect();
        let found = if names.is_empty() {
            "none".to_owned()
        } else {
            names.join(", ")
        };
        return Check::fail(
            "WSL2 distribution",
            format!(
                "distribution '{}' is not installed (found: {found})",
                options.distribution
            ),
        );
    };
    if distribution.version != 2 {
        return Check::fail(
            "WSL2 distribution",
            format!(
                "distribution '{}' uses WSL version {}; WSL2 is required",
                distribution.name, distribution.version
            ),
        );
    }
    match mode {
        MachineStartMode::StartIfStopped => {
            let args = vec![
                "-d".to_owned(),
                distribution.name.clone(),
                "--exec".to_owned(),
                "/bin/true".to_owned(),
            ];
            match runner.capture(WSL_PROGRAM, &args) {
                Ok(output) if output.success() => Check::pass(
                    "WSL2 distribution",
                    format!(
                        "{} (WSL2, version 2, {})",
                        distribution.name, distribution.state
                    ),
                ),
                Ok(output) => Check::fail(
                    "WSL2 distribution",
                    format!(
                        "cannot execute inside '{}' ({}): {}",
                        distribution.name,
                        output.status_text(),
                        output.diagnostic()
                    ),
                ),
                Err(error) => Check::fail(
                    "WSL2 distribution",
                    format!(
                        "cannot start or execute inside '{}': {}",
                        distribution.name,
                        one_line(&error, 200)
                    ),
                ),
            }
        }
        MachineStartMode::CheckOnly => {
            if distribution.state.eq_ignore_ascii_case("running") {
                Check::pass(
                    "WSL2 distribution",
                    format!(
                        "{} (WSL2, version 2, {})",
                        distribution.name, distribution.state
                    ),
                )
            } else {
                Check::fail(
                    "WSL2 distribution",
                    format!(
                        "distribution '{}' is {}; it must be running for doctor (the launcher starts it for regular commands)",
                        distribution.name, distribution.state
                    ),
                )
            }
        }
    }
}

fn machine_list(runner: &dyn CommandRunner, machine: &str) -> Result<MachineInfo, String> {
    let args = vec![
        "machine".to_owned(),
        "ls".to_owned(),
        "--format".to_owned(),
        "json".to_owned(),
    ];
    let output = runner
        .capture(PODMAN_PROGRAM, &args)
        .map_err(|error| format!("podman executable is unavailable: {error}"))?;
    if !output.success() {
        return Err(format!(
            "podman machine ls exited with {}: {}",
            output.status_text(),
            output.diagnostic()
        ));
    }
    parse_machine_info(&output.stdout, machine)
}

/// Checks the Podman Machine backend/state. `StartIfStopped` may run
/// `podman machine start`; `CheckOnly` (used by doctor) never mutates.
pub fn check_podman_machine(
    runner: &dyn CommandRunner,
    options: &LauncherOptions,
    mode: MachineStartMode,
) -> Vec<Check> {
    let mut checks = Vec::new();
    let version = match runner.capture(PODMAN_PROGRAM, &["--version".to_owned()]) {
        Ok(output) if output.success() => {
            let version = output.first_nonempty();
            checks.push(Check::pass(
                "Podman executable",
                if version.is_empty() {
                    "available".to_owned()
                } else {
                    one_line(&version, 160)
                },
            ));
            true
        }
        Ok(output) => {
            checks.push(Check::fail(
                "Podman executable",
                format!(
                    "podman --version exited with {}: {}",
                    output.status_text(),
                    output.diagnostic()
                ),
            ));
            false
        }
        Err(error) => {
            checks.push(Check::fail(
                "Podman executable",
                format!(
                    "podman executable is unavailable: {}",
                    one_line(&error, 200)
                ),
            ));
            false
        }
    };
    if !version {
        checks.push(Check::blocked(
            "Podman Machine",
            "podman executable is unavailable",
        ));
        checks.push(Check::blocked(
            "Podman rootless",
            "podman executable is unavailable",
        ));
        checks.push(Check::blocked(
            "Podman Compose",
            "podman executable is unavailable",
        ));
        return checks;
    }

    let mut info = match machine_list(runner, &options.machine) {
        Ok(info) => info,
        Err(error) => {
            checks.push(Check::fail("Podman Machine", one_line(&error, 400)));
            checks.push(Check::blocked(
                "Podman rootless",
                "Podman Machine is unavailable",
            ));
            checks.push(check_compose(runner));
            return checks;
        }
    };
    if !info.running && !info.state.eq_ignore_ascii_case("running") {
        match mode {
            MachineStartMode::StartIfStopped => {
                let args = vec![
                    "machine".to_owned(),
                    "start".to_owned(),
                    options.machine.clone(),
                ];
                match runner.capture(PODMAN_PROGRAM, &args) {
                    Ok(output) if output.success() => {}
                    Ok(output) => {
                        checks.push(Check::fail(
                            "Podman Machine",
                            format!(
                                "podman machine start '{}' exited with {}: {}",
                                options.machine,
                                output.status_text(),
                                output.diagnostic()
                            ),
                        ));
                        checks.push(Check::blocked(
                            "Podman rootless",
                            "Podman Machine did not start",
                        ));
                        checks.push(check_compose(runner));
                        return checks;
                    }
                    Err(error) => {
                        checks.push(Check::fail(
                            "Podman Machine",
                            format!(
                                "podman machine start '{}' could not run: {}",
                                options.machine,
                                one_line(&error, 200)
                            ),
                        ));
                        checks.push(Check::blocked(
                            "Podman rootless",
                            "Podman Machine did not start",
                        ));
                        checks.push(check_compose(runner));
                        return checks;
                    }
                }
                info = match machine_list(runner, &options.machine) {
                    Ok(info) => info,
                    Err(error) => {
                        checks.push(Check::fail(
                            "Podman Machine",
                            format!(
                                "cannot verify Podman Machine after start: {}",
                                one_line(&error, 300)
                            ),
                        ));
                        checks.push(Check::blocked(
                            "Podman rootless",
                            "Podman Machine state is unknown",
                        ));
                        checks.push(check_compose(runner));
                        return checks;
                    }
                };
                if !info.running && !info.state.eq_ignore_ascii_case("running") {
                    checks.push(Check::fail(
                        "Podman Machine",
                        format!(
                            "Podman Machine '{}' is not running after start (state {})",
                            options.machine, info.state
                        ),
                    ));
                    checks.push(Check::blocked(
                        "Podman rootless",
                        "Podman Machine is not running",
                    ));
                    checks.push(check_compose(runner));
                    return checks;
                }
            }
            MachineStartMode::CheckOnly => {
                checks.push(Check::fail(
                    "Podman Machine",
                    format!(
                        "Podman Machine '{}' is not running (state {}); start it or use the launcher for preflight",
                        options.machine, info.state
                    ),
                ));
                checks.push(Check::blocked(
                    "Podman rootless",
                    "Podman Machine is not running",
                ));
                checks.push(check_compose(runner));
                return checks;
            }
        }
    }
    let backend = info.backend.to_ascii_lowercase();
    if !matches!(backend.as_str(), "wsl" | "wsl2") {
        checks.push(Check::fail(
            "Podman Machine",
            format!(
                "Podman Machine '{}' uses backend '{}'; the WSL2 backend is required",
                info.name, info.backend
            ),
        ));
    } else {
        checks.push(Check::pass(
            "Podman Machine",
            format!(
                "{} (backend={}, state={})",
                info.name, info.backend, info.state
            ),
        ));
    }

    checks.push(check_rootless(runner, &info));
    checks.push(check_compose(runner));
    checks
}

fn check_rootless(runner: &dyn CommandRunner, info: &MachineInfo) -> Check {
    if info.rootful == Some(true) {
        return Check::fail(
            "Podman rootless",
            "Podman Machine is configured rootful; rootless Podman is required",
        );
    }
    let args = vec![
        "info".to_owned(),
        "--format".to_owned(),
        "{{.Host.Security.Rootless}}".to_owned(),
    ];
    match runner.capture(PODMAN_PROGRAM, &args) {
        Ok(output) if output.success() => match output.first_nonempty().as_str() {
            "true" => Check::pass("Podman rootless", "true"),
            "false" => Check::fail(
                "Podman rootless",
                "rootless=false; rootful Podman is not supported",
            ),
            other => Check::fail(
                "Podman rootless",
                format!(
                    "podman info returned an unexpected rootless value: {:?}",
                    one_line(other, 80)
                ),
            ),
        },
        Ok(output) => Check::fail(
            "Podman rootless",
            format!(
                "podman info exited with {}: {}",
                output.status_text(),
                output.diagnostic()
            ),
        ),
        Err(error) => Check::fail(
            "Podman rootless",
            format!("podman info could not run: {}", one_line(&error, 200)),
        ),
    }
}

fn check_compose(runner: &dyn CommandRunner) -> Check {
    let args = vec!["compose".to_owned(), "version".to_owned()];
    match runner.capture(PODMAN_PROGRAM, &args) {
        Ok(output) if output.success() => {
            let detail = output.first_nonempty();
            Check::pass(
                "Podman Compose",
                if detail.is_empty() {
                    "available".to_owned()
                } else {
                    one_line(&detail, 160)
                },
            )
        }
        Ok(output) => Check::fail(
            "Podman Compose",
            format!(
                "podman compose version exited with {}: {}",
                output.status_text(),
                output.diagnostic()
            ),
        ),
        Err(error) => Check::fail(
            "Podman Compose",
            format!(
                "podman compose version could not run: {}",
                one_line(&error, 200)
            ),
        ),
    }
}

/// Runs every Windows-side launcher preflight check.
pub fn preflight_checks(
    runner: &dyn CommandRunner,
    options: &LauncherOptions,
    mode: MachineStartMode,
) -> Vec<Check> {
    let mut checks = vec![check_wsl_distribution(runner, options, mode)];
    checks.extend(check_podman_machine(runner, options, mode));
    checks
}

fn has_required_failure(checks: &[Check]) -> bool {
    checks.iter().any(Check::is_required_failure)
}

/// Translates the caller's Windows working directory to a WSL2 Linux path.
/// Only `\\wsl.localhost\<distro>\...` / `\\wsl$\<distro>\...` paths for the
/// configured distribution inside WSL2 ext4 are accepted.
pub fn translate_working_directory(
    windows_cwd: &str,
    expected_distribution: &str,
) -> Result<String, String> {
    let translated: TranslatedPath =
        translate_windows_display_path(windows_cwd).map_err(|error| {
            format!(
                "working directory '{}' is not a safe WSL2 ext4 path: {}",
                one_line(windows_cwd, 200),
                error
            )
        })?;
    if !translated
        .distribution
        .eq_ignore_ascii_case(expected_distribution)
    {
        return Err(format!(
            "working directory belongs to WSL distribution '{}' but launcher is configured for '{}'",
            translated.distribution, expected_distribution
        ));
    }
    Ok(translated.linux_path)
}

/// Builds the `wsl.exe` argument vector that invokes the Linux factory CLI.
pub fn wsl_factory_args(
    options: &LauncherOptions,
    linux_cwd: &str,
    factory_args: &[String],
) -> Result<Vec<String>, PathPolicyError> {
    validate_distro_name(&options.distribution)?;
    let cwd = validate_linux_workspace_path(linux_cwd)?;
    let binary = validate_linux_executable_path(&options.factory_bin)?;
    let mut args = vec![
        "-d".to_owned(),
        options.distribution.clone(),
        "--cd".to_owned(),
        cwd,
        "--exec".to_owned(),
        binary,
    ];
    args.extend(factory_args.iter().cloned());
    Ok(args)
}

/// Selects the environment variables that may be forwarded to Windows child
/// processes (`wsl.exe`/`podman.exe`). Secrets are never included.
pub fn forwarded_windows_environment(environment: &[(String, String)]) -> Vec<(String, String)> {
    environment
        .iter()
        .filter(|(key, _)| {
            WINDOWS_ENV_ALLOWLIST
                .iter()
                .any(|allowed| key.eq_ignore_ascii_case(allowed))
        })
        .cloned()
        .collect()
}

/// Returns true when a process environment variable name is safe to forward to
/// the Windows children spawned by the launcher.
pub fn is_forwarded_windows_env_name(name: &str) -> bool {
    WINDOWS_ENV_ALLOWLIST
        .iter()
        .any(|allowed| name.eq_ignore_ascii_case(allowed))
}

fn emit_checks(checks: &[Check], emit: &mut dyn FnMut(&str)) {
    for check in checks {
        emit(&check.line());
    }
}

fn build_failure_json(checks: &[Check], required_failures: usize) -> String {
    let json = serde_json::json!({
        "schema": "factory.doctor.launcher.v1",
        "result": "FAIL",
        "required_failures": required_failures,
        "checks": checks.iter().map(Check::to_json).collect::<Vec<_>>(),
    });
    serde_json::to_string_pretty(&json).unwrap_or_else(|_| "{}".to_owned())
}

fn merge_linux_doctor_json(windows_checks: &[Check], captured: &[u8]) -> (String, i32) {
    let text = decode_windows_text(captured);
    let parsed: serde_json::Value = match serde_json::from_str(text.trim()) {
        Ok(value) => value,
        Err(_) => {
            let mut checks = windows_checks.to_vec();
            checks.push(Check::fail(
                "Linux factory doctor",
                "did not return valid JSON diagnostics",
            ));
            return (build_failure_json(&checks, 1), 1);
        }
    };
    let mut combined: Vec<serde_json::Value> = windows_checks.iter().map(Check::to_json).collect();
    if let Some(linux_checks) = parsed.get("checks").and_then(serde_json::Value::as_array) {
        combined.extend(linux_checks.iter().cloned());
    } else {
        combined.push(serde_json::json!({
            "state": "FAIL",
            "name": "Linux factory doctor",
            "detail": "diagnostics JSON has no checks array",
            "required": true,
        }));
    }
    let required_failures = combined
        .iter()
        .filter(|check| {
            check.get("required").and_then(serde_json::Value::as_bool) != Some(false)
                && check.get("state").and_then(serde_json::Value::as_str) != Some("PASS")
        })
        .count();
    let result = if required_failures == 0 {
        "PASS"
    } else {
        "FAIL"
    };
    let json = serde_json::json!({
        "schema": parsed
            .get("schema")
            .cloned()
            .unwrap_or_else(|| serde_json::json!("factory.doctor.v1")),
        "result": result,
        "required_failures": required_failures,
        "checks": combined,
    });
    (
        serde_json::to_string_pretty(&json).unwrap_or_else(|_| "{}".to_owned()),
        if required_failures == 0 { 0 } else { 1 },
    )
}

/// Executes a parsed launcher invocation. All output is passed to `emit` except
/// the streamed Linux factory output (which is inherited by `run_inherit` in the
/// real Windows process runner). Returns the process exit code to propagate.
pub fn run_launcher(
    runner: &dyn CommandRunner,
    parsed: &ParsedLauncher,
    windows_cwd: &str,
    emit: &mut dyn FnMut(&str),
) -> i32 {
    let LauncherAction::Run(factory_args) = &parsed.action else {
        for line in LAUNCHER_HELP.lines() {
            emit(line);
        }
        return 0;
    };

    let is_doctor = factory_args.first().map(String::as_str) == Some("doctor");
    if is_doctor {
        let json_output = factory_args
            .iter()
            .skip(1)
            .any(|argument| argument == "--json");
        let checks = preflight_checks(runner, &parsed.options, MachineStartMode::CheckOnly);
        let required_failures = checks
            .iter()
            .filter(|check| check.is_required_failure())
            .count();
        if json_output {
            if required_failures > 0 {
                emit(&build_failure_json(&checks, required_failures));
                return 1;
            }
            let linux_cwd =
                match translate_working_directory(windows_cwd, &parsed.options.distribution) {
                    Ok(path) => path,
                    Err(error) => {
                        let mut checks = checks;
                        checks.push(Check::fail("Workspace path policy", error));
                        emit(&build_failure_json(&checks, 1));
                        return 1;
                    }
                };
            let args = match wsl_factory_args(&parsed.options, &linux_cwd, factory_args) {
                Ok(args) => args,
                Err(error) => {
                    let mut checks = checks;
                    checks.push(Check::fail("Workspace path policy", error.to_string()));
                    emit(&build_failure_json(&checks, 1));
                    return 1;
                }
            };
            match runner.capture(WSL_PROGRAM, &args) {
                Ok(output) if output.success() => {
                    let (json, code) = merge_linux_doctor_json(&checks, &output.stdout);
                    emit(&json);
                    code
                }
                Ok(output) => {
                    let mut checks = checks;
                    checks.push(Check::fail(
                        "Linux factory doctor",
                        format!(
                            "wsl.exe exited with {}: {}",
                            output.status_text(),
                            output.diagnostic()
                        ),
                    ));
                    emit(&build_failure_json(&checks, 1));
                    1
                }
                Err(error) => {
                    let mut checks = checks;
                    checks.push(Check::fail(
                        "Linux factory doctor",
                        format!("wsl.exe could not run: {}", one_line(&error, 200)),
                    ));
                    emit(&build_failure_json(&checks, 1));
                    1
                }
            }
        } else {
            emit("Windows launcher preflight");
            emit_checks(&checks, emit);
            if required_failures > 0 {
                emit(&format!(
                    "doctor: FAIL ({required_failures} required Windows launcher prerequisite check(s) failed)"
                ));
                return 1;
            }
            let linux_cwd =
                match translate_working_directory(windows_cwd, &parsed.options.distribution) {
                    Ok(path) => path,
                    Err(error) => {
                        emit(&format!("FAIL    Workspace path policy: {error}"));
                        emit("doctor: FAIL (1 required prerequisite check failed)");
                        return 1;
                    }
                };
            let args = match wsl_factory_args(&parsed.options, &linux_cwd, factory_args) {
                Ok(args) => args,
                Err(error) => {
                    emit(&format!("FAIL    Workspace path policy: {error}"));
                    emit("doctor: FAIL (1 required prerequisite check failed)");
                    return 1;
                }
            };
            match runner.run_inherit(WSL_PROGRAM, &args) {
                Ok(code) => code.clamp(0, 255),
                Err(error) => {
                    emit(&format!(
                        "factory-launcher: wsl.exe could not run: {}",
                        one_line(&error, 200)
                    ));
                    1
                }
            }
        }
    } else {
        let checks = preflight_checks(runner, &parsed.options, MachineStartMode::StartIfStopped);
        if has_required_failure(&checks) {
            emit_checks(&checks, emit);
            let required_failures = checks
                .iter()
                .filter(|check| check.is_required_failure())
                .count();
            emit(&format!(
                "factory-launcher: BLOCKED ({required_failures} Windows prerequisite check(s) failed)"
            ));
            return 1;
        }
        let linux_cwd = match translate_working_directory(windows_cwd, &parsed.options.distribution)
        {
            Ok(path) => path,
            Err(error) => {
                emit(&format!("factory-launcher: {error}"));
                return 1;
            }
        };
        let args = match wsl_factory_args(&parsed.options, &linux_cwd, factory_args) {
            Ok(args) => args,
            Err(error) => {
                emit(&format!("factory-launcher: {error}"));
                return 1;
            }
        };
        match runner.run_inherit(WSL_PROGRAM, &args) {
            Ok(code) => code.clamp(0, 255),
            Err(error) => {
                emit(&format!(
                    "factory-launcher: wsl.exe could not run: {}",
                    one_line(&error, 200)
                ));
                1
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::VecDeque};

    use super::{
        DEFAULT_FACTORY_BIN, DEFAULT_MACHINE, LauncherAction, LauncherOptions, MachineStartMode,
        WINDOWS_ENV_ALLOWLIST, decode_windows_text, forwarded_windows_environment, parse_launcher,
        parse_machine_info, parse_wsl_distribution_list, preflight_checks, run_launcher,
        translate_working_directory, wsl_factory_args,
    };
    use crate::command::{CommandOutput, CommandRunner};

    struct Recorded {
        program: String,
        args: Vec<String>,
    }

    struct FakeRunner {
        recorded: RefCell<Vec<Recorded>>,
        captures: RefCell<VecDeque<Result<CommandOutput, String>>>,
        inherit_status: RefCell<VecDeque<i32>>,
    }

    impl FakeRunner {
        fn new() -> Self {
            Self {
                recorded: RefCell::new(Vec::new()),
                captures: RefCell::new(VecDeque::new()),
                inherit_status: RefCell::new(VecDeque::new()),
            }
        }

        fn push_capture(self, output: Result<CommandOutput, String>) -> Self {
            self.captures.borrow_mut().push_back(output);
            self
        }

        fn push_inherit(self, code: i32) -> Self {
            self.inherit_status.borrow_mut().push_back(code);
            self
        }

        fn calls(&self) -> Vec<String> {
            self.recorded
                .borrow()
                .iter()
                .map(|call| format!("{} {}", call.program, call.args.join(" ")))
                .collect()
        }
    }

    impl CommandRunner for FakeRunner {
        fn capture(&self, program: &str, args: &[String]) -> Result<CommandOutput, String> {
            self.recorded.borrow_mut().push(Recorded {
                program: program.to_owned(),
                args: args.to_vec(),
            });
            self.captures
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err(format!("unexpected capture: {program} {args:?}")))
        }

        fn run_inherit(&self, program: &str, args: &[String]) -> Result<i32, String> {
            self.recorded.borrow_mut().push(Recorded {
                program: program.to_owned(),
                args: args.to_vec(),
            });
            Ok(self.inherit_status.borrow_mut().pop_front().unwrap_or(0))
        }
    }

    fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn options() -> LauncherOptions {
        LauncherOptions {
            distribution: "Ubuntu".to_owned(),
            machine: DEFAULT_MACHINE.to_owned(),
            factory_bin: DEFAULT_FACTORY_BIN.to_owned(),
        }
    }

    fn wsl_list_output() -> CommandOutput {
        CommandOutput::new(
            Some(0),
            "  NAME                   STATE           VERSION\n* Ubuntu                 Running         2\n  Other                  Stopped         2\n",
            "",
        )
    }

    fn machine_output() -> CommandOutput {
        CommandOutput::new(
            Some(0),
            r#"[{"Name":"podman-machine-default","VMType":"wsl","State":"Running","Rootful":false}]"#,
            "",
        )
    }

    fn json_bytes(text: &str) -> Vec<u8> {
        text.as_bytes().to_vec()
    }

    fn success(output: &str) -> Result<CommandOutput, String> {
        Ok(CommandOutput::new(Some(0), output, ""))
    }

    #[test]
    fn parses_launcher_options_from_arguments_and_environment() {
        let parsed = parse_launcher(
            &[
                "--distro".to_owned(),
                "Ubuntu".to_owned(),
                "--machine=work".to_owned(),
                "doctor".to_owned(),
                "--json".to_owned(),
            ],
            &[],
        )
        .expect("parse");
        assert_eq!(parsed.options.distribution, "Ubuntu");
        assert_eq!(parsed.options.machine, "work");
        assert_eq!(parsed.options.factory_bin, DEFAULT_FACTORY_BIN);
        assert_eq!(
            parsed.action,
            LauncherAction::Run(vec!["doctor".to_owned(), "--json".to_owned()])
        );

        let parsed = parse_launcher(
            &["start".to_owned()],
            &[
                ("FACTORY_WSL_DISTRO".to_owned(), "Debian".to_owned()),
                ("FACTORY_PODMAN_MACHINE".to_owned(), "dev".to_owned()),
                (
                    "FACTORY_WSL_FACTORY_BIN".to_owned(),
                    "/opt/factory/bin/factory".to_owned(),
                ),
            ],
        )
        .expect("env parse");
        assert_eq!(parsed.options.distribution, "Debian");
        assert_eq!(parsed.options.machine, "dev");
        assert_eq!(parsed.options.factory_bin, "/opt/factory/bin/factory");

        let parsed = parse_launcher(
            &[
                "--distro=Ubuntu".to_owned(),
                "--".to_owned(),
                "--help".to_owned(),
            ],
            &[],
        )
        .expect("double dash");
        assert_eq!(
            parsed.action,
            LauncherAction::Run(vec!["--help".to_owned()])
        );
        assert_eq!(
            parse_launcher(&["--help".to_owned()], &[])
                .expect("help")
                .action,
            LauncherAction::Help
        );
    }

    #[test]
    fn rejects_unsafe_or_incomplete_launcher_arguments() {
        for args in [
            vec![],
            vec!["--distro".to_owned(), "Ubuntu".to_owned()],
            vec!["doctor".to_owned()],
            vec!["--distro".to_owned(), "..".to_owned(), "doctor".to_owned()],
            vec![
                "--distro=Ubuntu".to_owned(),
                "--factory-bin=/mnt/c/Users/me/factory".to_owned(),
                "doctor".to_owned(),
            ],
            vec![
                "--distro=Ubuntu".to_owned(),
                "--machine=-bad".to_owned(),
                "doctor".to_owned(),
            ],
            vec![
                "--distro=Ubuntu".to_owned(),
                "start".to_owned(),
                "--token=super-secret".to_owned(),
            ],
            vec![
                "--distro=Ubuntu".to_owned(),
                "FACTORY_MODEL_TOKEN=super-secret".to_owned(),
            ],
            vec!["--distro=Ubuntu".to_owned(), "/home/user/src".to_owned()],
            vec![
                "--distro=Ubuntu".to_owned(),
                "--unknown".to_owned(),
                "doctor".to_owned(),
            ],
            vec!["--help".to_owned(), "doctor".to_owned()],
        ] {
            let error = parse_launcher(&args, &[]).expect_err(&format!("must reject {args:?}"));
            assert!(!error.contains("super-secret"), "{error}");
        }
    }

    #[test]
    fn decodes_utf16_windows_output() {
        let text = "NAME STATE VERSION\r\n* Ubuntu Running 2\r\n";
        let mut utf16 = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_windows_text(&utf16), text);
        assert_eq!(decode_windows_text(b"plain text"), "plain text");
    }

    #[test]
    fn parses_wsl_distribution_lists() {
        let parsed = parse_wsl_distribution_list(
            "  NAME            STATE           VERSION\n* Ubuntu          Running         2\n  Legacy          Stopped         1\n",
        )
        .expect("parse");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "Ubuntu");
        assert_eq!(parsed[0].state, "Running");
        assert_eq!(parsed[0].version, 2);
        assert_eq!(parsed[1].version, 1);
        assert!(parse_wsl_distribution_list("").is_err());
    }

    #[test]
    fn parses_podman_machine_json_and_rejects_missing_or_malformed_machines() {
        let info = parse_machine_info(
            json_bytes(r#"[{"Name":"podman-machine-default","VMType":"wsl","State":"Running","Rootful":false}]"#).as_slice(),
            "podman-machine-default",
        )
        .expect("machine");
        assert!(info.running);
        assert_eq!(info.backend, "wsl");
        assert_eq!(info.rootful, Some(false));

        assert!(parse_machine_info(b"not json", "m").is_err());
        assert!(parse_machine_info(json_bytes("[]").as_slice(), "m").is_err());
        assert!(
            parse_machine_info(
                json_bytes(r#"[{"Name":"m","State":"Running"}]"#).as_slice(),
                "m"
            )
            .is_err()
        );
        let stopped = parse_machine_info(
            json_bytes(r#"[{"Name":"m","VMType":"wsl","Running":false}]"#).as_slice(),
            "m",
        )
        .expect("stopped");
        assert!(!stopped.running);
        assert_eq!(stopped.state, "Stopped");
    }

    #[test]
    fn translates_only_working_directories_for_the_configured_wsl2_distribution() {
        assert_eq!(
            translate_working_directory(
                "\\\\wsl.localhost\\Ubuntu\\home\\operator\\src\\software-factory",
                "Ubuntu",
            ),
            Ok("/home/operator/src/software-factory".to_owned())
        );
        assert_eq!(
            translate_working_directory("\\\\wsl$\\Ubuntu\\workspaces\\repo", "Ubuntu"),
            Ok("/workspaces/repo".to_owned())
        );
        for cwd in [
            "C:\\Users\\operator\\src\\software-factory",
            "\\\\?\\C:\\src",
            "\\\\fileserver\\share\\src",
            "\\\\wsl.localhost\\Ubuntu\\mnt\\c\\Users\\operator\\src",
            "\\\\wsl.localhost\\Debian\\home\\operator\\src",
            "\\\\wsl.localhost\\Ubuntu\\home\\operator\\OneDrive\\src",
            "\\\\wsl.localhost\\Ubuntu\\..\\etc",
        ] {
            assert!(
                translate_working_directory(cwd, "Ubuntu").is_err(),
                "must reject {cwd}"
            );
        }
    }

    #[test]
    fn builds_wsl_factory_command_without_windows_fallback() {
        let args = wsl_factory_args(&options(), "/home/operator/src/app", &["start".to_owned()])
            .expect("args");
        assert_eq!(
            args,
            vec![
                "-d",
                "Ubuntu",
                "--cd",
                "/home/operator/src/app",
                "--exec",
                "/usr/local/bin/factory",
                "start",
            ]
        );
        assert!(
            wsl_factory_args(&options(), "/mnt/c/Users/me/src", &["start".to_owned()]).is_err()
        );
    }

    #[test]
    fn forwards_only_allowlisted_windows_environment_variables() {
        let environment = env(&[
            ("PATH", r"C:\Windows\System32"),
            ("SystemRoot", r"C:\Windows"),
            ("USERPROFILE", r"C:\Users\operator"),
            ("FACTORY_MODEL_TOKEN", "super-secret"),
            ("FACTORY_PROVIDER_PASSWORD", "super-secret"),
            ("GITHUB_TOKEN", "super-secret"),
            ("AWS_SECRET_ACCESS_KEY", "super-secret"),
            ("WSLENV", "FACTORY_MODEL_TOKEN/u"),
        ]);
        let forwarded = forwarded_windows_environment(&environment);
        let keys: Vec<&str> = forwarded.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys, vec!["PATH", "SystemRoot", "USERPROFILE"]);
        assert!(forwarded.iter().all(|(key, _)| !key.contains("TOKEN")
            && !key.contains("SECRET")
            && !key.contains("PASSWORD")));
        assert!(
            WINDOWS_ENV_ALLOWLIST
                .iter()
                .all(|name| !name.contains("FACTORY"))
        );
    }

    #[test]
    fn preflight_passes_with_a_wsl2_machine_and_rootless_podman() {
        let runner = FakeRunner::new()
            .push_capture(Ok(wsl_list_output()))
            .push_capture(Ok(CommandOutput::new(Some(0), "", "")))
            .push_capture(success("podman version 5.2.0\n"))
            .push_capture(Ok(machine_output()))
            .push_capture(success("true\n"))
            .push_capture(success("podman compose version 1.2.0\n"));
        let checks = preflight_checks(&runner, &options(), MachineStartMode::StartIfStopped);
        assert!(
            checks.iter().all(|check| !check.is_required_failure()),
            "{checks:?}"
        );
        assert_eq!(checks.len(), 5);
    }

    #[test]
    fn preflight_rejects_wsl1_missing_distribution_and_wsl_failures() {
        let wsl1 = FakeRunner::new().push_capture(Ok(CommandOutput::new(
            Some(0),
            "NAME STATE VERSION\n* Ubuntu Running 1\n",
            "",
        )));
        let checks = preflight_checks(&wsl1, &options(), MachineStartMode::CheckOnly);
        assert!(checks[0].is_required_failure());
        assert!(checks[0].detail().contains("WSL2 is required"));

        let missing = FakeRunner::new().push_capture(Ok(wsl_list_output()));
        let mut missing_options = options();
        missing_options.distribution = "Debian".to_owned();
        let checks = preflight_checks(&missing, &missing_options, MachineStartMode::CheckOnly);
        assert!(checks[0].is_required_failure());
        assert!(checks[0].detail().contains("not installed"));

        let unavailable = FakeRunner::new().push_capture(Err("cannot execute wsl.exe".to_owned()));
        let checks = preflight_checks(&unavailable, &options(), MachineStartMode::CheckOnly);
        assert!(checks[0].is_required_failure());
        assert!(checks[0].detail().contains("unavailable"));
    }

    #[test]
    fn doctor_preflight_never_starts_a_stopped_machine_but_launcher_does() {
        let stopped = r#"[{"Name":"podman-machine-default","VMType":"wsl","State":"Stopped","Rootful":false}]"#;
        let check_runner = FakeRunner::new()
            .push_capture(Ok(wsl_list_output()))
            .push_capture(success("podman version 5.2.0\n"))
            .push_capture(Ok(CommandOutput::new(Some(0), stopped, "")))
            .push_capture(success("podman compose version 1.2.0\n"));
        let checks = preflight_checks(&check_runner, &options(), MachineStartMode::CheckOnly);
        assert!(
            checks
                .iter()
                .any(|check| { check.name() == "Podman Machine" && check.is_required_failure() })
        );
        assert!(
            !check_runner
                .calls()
                .iter()
                .any(|call| call.contains("machine start")),
            "{:?}",
            check_runner.calls()
        );

        let start_runner = FakeRunner::new()
            .push_capture(Ok(wsl_list_output()))
            .push_capture(Ok(CommandOutput::new(Some(0), "", "")))
            .push_capture(success("podman version 5.2.0\n"))
            .push_capture(Ok(CommandOutput::new(Some(0), stopped, "")))
            .push_capture(success(""))
            .push_capture(Ok(machine_output()))
            .push_capture(success("true\n"))
            .push_capture(success("podman compose version 1.2.0\n"));
        let checks = preflight_checks(&start_runner, &options(), MachineStartMode::StartIfStopped);
        assert!(
            checks.iter().all(|check| !check.is_required_failure()),
            "{checks:?}"
        );
        assert!(
            start_runner
                .calls()
                .iter()
                .any(|call| call == "podman machine start podman-machine-default"),
            "{:?}",
            start_runner.calls()
        );
    }

    #[test]
    fn preflight_rejects_non_wsl_backends_rootful_and_missing_compose() {
        let tf = FakeRunner::new()
            .push_capture(Ok(wsl_list_output()))
            .push_capture(Ok(CommandOutput::new(Some(0), "", "")))
            .push_capture(success("podman version 5.2.0\n"))
            .push_capture(Ok(CommandOutput::new(
                Some(0),
                r#"[{"Name":"podman-machine-default","VMType":"qemu","State":"Running","Rootful":false}]"#,
                "",
            )))
            .push_capture(success("true\n"))
            .push_capture(success("compose ok\n"));
        let checks = preflight_checks(&tf, &options(), MachineStartMode::StartIfStopped);
        let machine = checks
            .iter()
            .find(|check| check.name() == "Podman Machine")
            .expect("machine check");
        assert!(machine.is_required_failure());
        assert!(machine.detail().contains("WSL2 backend"));

        let rootful = FakeRunner::new()
            .push_capture(Ok(wsl_list_output()))
            .push_capture(Ok(CommandOutput::new(Some(0), "", "")))
            .push_capture(success("podman version 5.2.0\n"))
            .push_capture(Ok(machine_output()))
            .push_capture(success("true\n"))
            .push_capture(Ok(CommandOutput::new(Some(1), "", "compose unavailable")));
        // Rootful field in machine_output is false, so simulate true explicitly.
        let checks = preflight_checks(&rootful, &options(), MachineStartMode::StartIfStopped);
        assert!(
            checks
                .iter()
                .any(|check| check.name() == "Podman Compose" && check.is_required_failure())
        );

        let rootful_machine = FakeRunner::new()
            .push_capture(Ok(wsl_list_output()))
            .push_capture(Ok(CommandOutput::new(Some(0), "", "")))
            .push_capture(success("podman version 5.2.0\n"))
            .push_capture(Ok(CommandOutput::new(
                Some(0),
                r#"[{"Name":"podman-machine-default","VMType":"wsl","State":"Running","Rootful":true}]"#,
                "",
            )))
            .push_capture(success("true\n"))
            .push_capture(success("compose ok\n"));
        let checks = preflight_checks(
            &rootful_machine,
            &options(),
            MachineStartMode::StartIfStopped,
        );
        assert!(
            checks
                .iter()
                .any(|check| check.name() == "Podman rootless" && check.is_required_failure())
        );

        let non_rootless = FakeRunner::new()
            .push_capture(Ok(wsl_list_output()))
            .push_capture(Ok(CommandOutput::new(Some(0), "", "")))
            .push_capture(success("podman version 5.2.0\n"))
            .push_capture(Ok(machine_output()))
            .push_capture(success("false\n"))
            .push_capture(success("compose ok\n"));
        let checks = preflight_checks(&non_rootless, &options(), MachineStartMode::StartIfStopped);
        assert!(
            checks
                .iter()
                .any(|check| check.name() == "Podman rootless" && check.is_required_failure())
        );
    }

    #[test]
    fn launcher_runs_linux_factory_via_wsl_and_propagates_exit_code() {
        let runner = FakeRunner::new()
            .push_capture(Ok(wsl_list_output()))
            .push_capture(Ok(CommandOutput::new(Some(0), "", "")))
            .push_capture(success("podman version 5.2.0\n"))
            .push_capture(Ok(machine_output()))
            .push_capture(success("true\n"))
            .push_capture(success("compose ok\n"))
            .push_inherit(7);
        let parsed = parse_launcher(&["--distro=Ubuntu".to_owned(), "status".to_owned()], &[])
            .expect("parse");
        let mut lines = Vec::new();
        let code = run_launcher(
            &runner,
            &parsed,
            "\\\\wsl.localhost\\Ubuntu\\home\\operator\\src\\app",
            &mut |line| lines.push(line.to_owned()),
        );
        assert_eq!(code, 7);
        assert!(lines.is_empty());
        let calls = runner.calls();
        assert_eq!(
            calls.last().map(String::as_str),
            Some(
                "wsl.exe -d Ubuntu --cd /home/operator/src/app --exec /usr/local/bin/factory status"
            )
        );
        assert!(
            !calls
                .iter()
                .any(|call| call.contains("factory.exe") || call.contains("cmd.exe")),
            "{calls:?}"
        );
    }

    #[test]
    fn launcher_fails_closed_before_invoking_factory_when_preflight_or_cwd_is_unsafe() {
        let runner = FakeRunner::new()
            .push_capture(Ok(wsl_list_output()))
            .push_capture(Ok(CommandOutput::new(Some(0), "", "")))
            .push_capture(Ok(CommandOutput::new(Some(1), "", "podman missing")));
        let parsed = parse_launcher(&["--distro=Ubuntu".to_owned(), "start".to_owned()], &[])
            .expect("parse");
        let mut lines = Vec::new();
        let code = run_launcher(
            &runner,
            &parsed,
            "\\\\wsl.localhost\\Ubuntu\\home\\operator\\src",
            &mut |line| lines.push(line.to_owned()),
        );
        assert_eq!(code, 1);
        assert!(
            runner
                .calls()
                .iter()
                .all(|call| !call.contains("/usr/local/bin/factory")),
            "{:?}",
            runner.calls()
        );
        assert!(
            lines.iter().any(|line| line.contains("BLOCKED")),
            "{lines:?}"
        );

        let ok_runner = FakeRunner::new()
            .push_capture(Ok(wsl_list_output()))
            .push_capture(Ok(CommandOutput::new(Some(0), "", "")))
            .push_capture(success("podman version 5.2.0\n"))
            .push_capture(Ok(machine_output()))
            .push_capture(success("true\n"))
            .push_capture(success("compose ok\n"));
        let mut lines = Vec::new();
        let code = run_launcher(
            &ok_runner,
            &parsed,
            "C:\\Users\\operator\\src\\app",
            &mut |line| lines.push(line.to_owned()),
        );
        assert_eq!(code, 1);
        assert!(
            lines
                .iter()
                .any(|line| line.contains("not a safe WSL2 ext4 path"))
        );
        assert!(
            ok_runner
                .calls()
                .iter()
                .all(|call| !call.contains("/usr/local/bin/factory")),
            "{:?}",
            ok_runner.calls()
        );
    }

    #[test]
    fn launcher_doctor_runs_check_only_preflight_then_linux_doctor() {
        let runner = FakeRunner::new()
            .push_capture(Ok(wsl_list_output()))
            .push_capture(success("podman version 5.2.0\n"))
            .push_capture(Ok(machine_output()))
            .push_capture(success("true\n"))
            .push_capture(success("compose ok\n"))
            .push_inherit(1);
        let parsed = parse_launcher(&["--distro=Ubuntu".to_owned(), "doctor".to_owned()], &[])
            .expect("parse");
        let mut lines = Vec::new();
        let code = run_launcher(
            &runner,
            &parsed,
            "\\\\wsl.localhost\\Ubuntu\\home\\operator\\src",
            &mut |line| lines.push(line.to_owned()),
        );
        assert_eq!(code, 1);
        assert_eq!(lines[0], "Windows launcher preflight");
        assert!(lines.iter().any(|line| line.contains("WSL2 distribution")));
        assert!(
            !runner
                .calls()
                .iter()
                .any(|call| call.contains("machine start")),
            "{:?}",
            runner.calls()
        );
        assert!(
            runner
                .calls()
                .iter()
                .any(|call| call.starts_with("wsl.exe -d Ubuntu --cd") && call.ends_with(" doctor")),
            "{:?}",
            runner.calls()
        );
    }

    #[test]
    fn launcher_doctor_json_merges_windows_and_linux_checks() {
        let linux_json = serde_json::json!({
            "schema": "factory.doctor.v1",
            "result": "PASS",
            "required_failures": 0,
            "checks": [{"state": "PASS", "name": "Core URL", "detail": "ok", "required": true}],
        })
        .to_string();
        let runner = FakeRunner::new()
            .push_capture(Ok(wsl_list_output()))
            .push_capture(success("podman version 5.2.0\n"))
            .push_capture(Ok(machine_output()))
            .push_capture(success("true\n"))
            .push_capture(success("compose ok\n"))
            .push_capture(success(&linux_json));
        let parsed = parse_launcher(
            &[
                "--distro=Ubuntu".to_owned(),
                "doctor".to_owned(),
                "--json".to_owned(),
            ],
            &[],
        )
        .expect("parse");
        let mut lines = Vec::new();
        let code = run_launcher(
            &runner,
            &parsed,
            "\\\\wsl.localhost\\Ubuntu\\home\\operator\\src",
            &mut |line| lines.push(line.to_owned()),
        );
        assert_eq!(code, 0);
        assert_eq!(lines.len(), 1);
        let merged: serde_json::Value = serde_json::from_str(&lines[0]).expect("json");
        assert_eq!(merged["result"], "PASS");
        let names: Vec<&str> = merged["checks"]
            .as_array()
            .expect("checks")
            .iter()
            .filter_map(|check| check["name"].as_str())
            .collect();
        assert!(names.contains(&"WSL2 distribution"));
        assert!(names.contains(&"Podman Machine"));
        assert!(names.contains(&"Core URL"));
    }
}
