use std::fmt;

use clap::{
    Arg, ArgAction, Command as ClapCommand,
    error::{ContextKind, ContextValue, Error as ClapError, ErrorKind},
};

const KNOWN_COMMANDS: &[&str] = &[
    "open", "doctor", "start", "stop", "logs", "status", "install", "restart", "update", "dev",
];

const HELP: &str = "\
Software Factory CLI

Usage:
  factory <command> [options]
  factory --help

Commands:
  open             Open the loopback Office/Core URL in the default browser
                   after verifying Core /health (read-only; no container changes)
  doctor [--json]  Fail-closed preflight for host/Podman/Compose, workspace
                   path policy, image digest, publication policy and secrets
  start            Create or reuse the data volume, start the Core container
                   and wait for Core /health through the loopback publication
  stop [--purge]   Stop and remove the Core container; --purge also removes the
                   data volume after explicit confirmation
  logs             Follow the Core container logs
  status           Show container state and Core health

NOT_IMPLEMENTED commands (exit non-zero):
  install
  restart
  update
  dev

Configuration:
  FACTORY_CORE_URL       Loopback HTTP origin (default http://127.0.0.1:8765)
  FACTORY_IMAGE          OCI runtime image (default localhost/software-factory-core:dev)
  FACTORY_CONTAINER_NAME Container name (default factory-core)
  FACTORY_VOLUME         Data volume name (default factory-core-data)
  FACTORY_ENV_FILE       Private token env file (default
                         $XDG_CONFIG_HOME/factory/core.env)
  FACTORY_CORE_MODEL_ENV_FILE
                         Optional 0600 Core-only model gateway env file; passed
                         to the Core container as an additional --env-file
  FACTORY_PROVIDER_ENV_FILE
                         Optional 0600 Worker-only provider env file; parsed and
                         passed only to the host Worker (default unset)

Security:
  Start publishes only 127.0.0.1, drops all capabilities, uses a read-only root
  filesystem, and never mounts the Podman socket. Container checks do not
  certify isolation. Tokens are generated into the private env file and are
  never printed. Optional live route files must be absolute 0600 regular files;
  route status is redacted and no provider credential is passed to Core or the
  Supervisor. Doctor never starts, stops or creates containers.
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lifecycle {
    Install,
    Restart,
    Update,
    Dev,
}

impl Lifecycle {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "install" => Some(Self::Install),
            "restart" => Some(Self::Restart),
            "update" => Some(Self::Update),
            "dev" => Some(Self::Dev),
            _ => None,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Restart => "restart",
            Self::Update => "update",
            Self::Dev => "dev",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Open,
    Doctor { json: bool },
    Start,
    Stop { purge: bool },
    Logs,
    Status,
    Help,
    NotImplemented(Lifecycle),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParseError(String);

impl ParseError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

pub(crate) fn parse<I, S>(args: I) -> Result<Command, ParseError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let args: Vec<String> = args
        .into_iter()
        .map(|argument| argument.as_ref().to_owned())
        .collect();
    let Some(first) = args.first() else {
        return Ok(Command::Help);
    };
    // Preserve the pre-clap contract: the first token is a command, and an
    // option-looking first token is an unknown command rather than a global
    // flag. Help forms reject trailing arguments instead of silently ignoring
    // them.
    if first.starts_with('-') && !matches!(first.as_str(), "-h" | "--help") {
        return Err(unknown_command(first));
    }
    if matches!(first.as_str(), "-h" | "--help" | "help") {
        if let Some(extra) = args.get(1) {
            return Err(unexpected_argument(extra, false));
        }
        return Ok(Command::Help);
    }
    if !KNOWN_COMMANDS.contains(&first.as_str()) {
        return Err(unknown_command(first));
    }
    if first == "stop"
        && let Some(argument) = args[1..]
            .iter()
            .find(|argument| argument.starts_with("--purge="))
    {
        return Err(unexpected_argument(argument.as_str(), true));
    }
    // Reject a duplicate --purge before clap so the error remains the exact
    // caller-facing message rather than a clap occurrence diagnostic. Stop at
    // the first non-purge argument so an earlier unexpected argument still
    // wins, matching the previous parser's order.
    if first == "stop" {
        let mut seen = false;
        for argument in &args[1..] {
            if argument == "--purge" {
                if seen {
                    return Err(ParseError::new("duplicate option '--purge'"));
                }
                seen = true;
            } else {
                break;
            }
        }
    }
    if let Some(argument) = args[1..].iter().find(|argument| argument.as_str() == "--") {
        return Err(unexpected_argument(argument.as_str(), first == "stop"));
    }
    let matches = command_spec()
        .try_get_matches_from(std::iter::once("factory".to_owned()).chain(args.iter().cloned()))
        .map_err(|error| map_clap_error(error, &args))?;
    let Some((name, subcommand)) = matches.subcommand() else {
        return Err(unknown_command(first));
    };
    match name {
        "open" => Ok(Command::Open),
        "doctor" => Ok(Command::Doctor {
            json: subcommand.get_flag("json"),
        }),
        "start" => Ok(Command::Start),
        "stop" => Ok(Command::Stop {
            purge: subcommand.get_count("purge") > 0,
        }),
        "logs" => Ok(Command::Logs),
        "status" => Ok(Command::Status),
        other => Lifecycle::parse(other)
            .map(Command::NotImplemented)
            .ok_or_else(|| unknown_command(other)),
    }
}

fn bare_command(name: &'static str) -> ClapCommand {
    ClapCommand::new(name)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .disable_help_subcommand(true)
}

fn command_spec() -> ClapCommand {
    bare_command("factory")
        .arg_required_else_help(false)
        .subcommand(
            bare_command("doctor").arg(Arg::new("json").long("json").action(ArgAction::SetTrue)),
        )
        .subcommand(bare_command("open"))
        .subcommand(bare_command("start"))
        .subcommand(
            bare_command("stop").arg(Arg::new("purge").long("purge").action(ArgAction::Count)),
        )
        .subcommand(bare_command("logs"))
        .subcommand(bare_command("status"))
        .subcommand(bare_command("install"))
        .subcommand(bare_command("restart"))
        .subcommand(bare_command("update"))
        .subcommand(bare_command("dev"))
}

fn map_clap_error(error: ClapError, args: &[String]) -> ParseError {
    let stop = args.first().map(String::as_str) == Some("stop");
    match error.kind() {
        ErrorKind::InvalidSubcommand => {
            let name = error
                .get(ContextKind::InvalidSubcommand)
                .and_then(context_string)
                .or_else(|| args.first().map(String::as_str))
                .unwrap_or_default();
            unknown_command(name)
        }
        ErrorKind::UnknownArgument
        | ErrorKind::TooManyValues
        | ErrorKind::ArgumentConflict
        | ErrorKind::InvalidValue
        | ErrorKind::NoEquals
        | ErrorKind::WrongNumberOfValues
        | ErrorKind::TooFewValues => {
            let fallback = error.get(ContextKind::InvalidArg).and_then(context_string);
            if stop {
                let unexpected = args
                    .iter()
                    .skip(1)
                    .find(|argument| argument.as_str() != "--purge")
                    .map(String::as_str)
                    .or(fallback)
                    .unwrap_or_default();
                unexpected_argument(unexpected, true)
            } else {
                let unexpected = args
                    .get(1)
                    .map(String::as_str)
                    .or(fallback)
                    .unwrap_or_default();
                unexpected_argument(unexpected, false)
            }
        }
        _ => ParseError::new(error.to_string()),
    }
}

fn context_string(value: &ContextValue) -> Option<&str> {
    match value {
        ContextValue::String(value) => Some(value.as_str()),
        _ => None,
    }
}

fn unknown_command(name: &str) -> ParseError {
    let name = factory_cli::secret_boundary::redact_secret_argument(name);
    ParseError::new(format!("unknown command '{name}'; run 'factory --help'"))
}

fn unexpected_argument(argument: &str, stop: bool) -> ParseError {
    let argument = factory_cli::secret_boundary::redact_secret_argument(argument);
    if stop {
        ParseError::new(format!(
            "unexpected argument '{argument}' for 'factory stop'; usage: factory stop [--purge]"
        ))
    } else {
        ParseError::new(format!(
            "unexpected argument '{argument}'; run 'factory --help'"
        ))
    }
}

pub(crate) fn print_help() {
    print!("{HELP}");
}

#[cfg(test)]
mod tests {
    use super::{Command, Lifecycle, parse};

    #[test]
    fn parses_implemented_commands() {
        assert_eq!(parse(["open"]), Ok(Command::Open));
        assert_eq!(parse(["doctor"]), Ok(Command::Doctor { json: false }));
        assert_eq!(
            parse(["doctor", "--json"]),
            Ok(Command::Doctor { json: true })
        );
        assert_eq!(parse(["start"]), Ok(Command::Start));
        assert_eq!(parse(["logs"]), Ok(Command::Logs));
        assert_eq!(parse(["status"]), Ok(Command::Status));
        assert_eq!(parse(["stop"]), Ok(Command::Stop { purge: false }));
        assert_eq!(
            parse(["stop", "--purge"]),
            Ok(Command::Stop { purge: true })
        );
    }

    #[test]
    fn parses_help_forms() {
        assert_eq!(parse(std::iter::empty::<&str>()), Ok(Command::Help));
        assert_eq!(parse(["--help"]), Ok(Command::Help));
        assert_eq!(parse(["-h"]), Ok(Command::Help));
        assert_eq!(parse(["help"]), Ok(Command::Help));
    }

    #[test]
    fn parses_unimplemented_lifecycle_commands() {
        for (name, expected) in [
            ("install", Lifecycle::Install),
            ("restart", Lifecycle::Restart),
            ("update", Lifecycle::Update),
            ("dev", Lifecycle::Dev),
        ] {
            assert_eq!(
                parse([name]),
                Ok(Command::NotImplemented(expected)),
                "command {name}"
            );
        }
    }

    #[test]
    fn rejects_unknown_and_extra_arguments() {
        assert!(parse(["launch"]).is_err());
        assert!(parse(["doctor", "extra"]).is_err());
        assert!(parse(["--help", "extra"]).is_err());
        assert!(parse(["stop", "--purge", "--purge"]).is_err());
        assert!(parse(["stop", "--force"]).is_err());
        assert!(parse(["logs", "extra"]).is_err());
        assert!(parse(["doctor", "--"]).is_err());
        assert!(parse(["stop", "--"]).is_err());
    }

    #[test]
    fn preserves_caller_facing_usage_messages() {
        assert_eq!(
            parse(["launch"]).expect_err("unknown command").to_string(),
            "unknown command 'launch'; run 'factory --help'"
        );
        assert_eq!(
            parse(["--version"])
                .expect_err("option first is unknown")
                .to_string(),
            "unknown command '--version'; run 'factory --help'"
        );
        assert_eq!(
            parse(["doctor", "extra"])
                .expect_err("extra argument")
                .to_string(),
            "unexpected argument 'extra'; run 'factory --help'"
        );
        assert_eq!(
            parse(["stop", "--purge", "--purge"])
                .expect_err("duplicate purge")
                .to_string(),
            "duplicate option '--purge'"
        );
        assert_eq!(
            parse(["stop", "--force"])
                .expect_err("stop option")
                .to_string(),
            "unexpected argument '--force' for 'factory stop'; usage: factory stop [--purge]"
        );
        assert_eq!(
            parse(["start", "--help"])
                .expect_err("subcommand help is not a global help form")
                .to_string(),
            "unexpected argument '--help'; run 'factory --help'"
        );
        assert_eq!(
            parse(["stop", "--help"])
                .expect_err("stop help is not a global help form")
                .to_string(),
            "unexpected argument '--help' for 'factory stop'; usage: factory stop [--purge]"
        );
        assert_eq!(
            parse(["stop", "--purge=true"])
                .expect_err("purge does not take a value")
                .to_string(),
            "unexpected argument '--purge=true' for 'factory stop'; usage: factory stop [--purge]"
        );
    }

    #[test]
    fn rejects_extra_arguments_for_open_and_bad_doctor_json_forms() {
        assert!(parse(["open", "extra"]).is_err());
        assert!(parse(["doctor", "--json=true"]).is_err());
        assert!(parse(["doctor", "--json", "extra"]).is_err());
        assert!(parse(["doctor", "--json", "--json"]).is_err());
    }

    #[test]
    fn redacts_secret_bearing_arguments_in_usage_errors() {
        let error = parse(["doctor", "--token=super-secret"])
            .expect_err("secret option")
            .to_string();
        assert!(!error.contains("super-secret"), "{error}");
        assert!(error.contains("--token=<redacted>"), "{error}");

        let error = parse(["stop", "--password=super-secret"])
            .expect_err("secret stop option")
            .to_string();
        assert!(!error.contains("super-secret"), "{error}");
        assert!(error.contains("--password=<redacted>"), "{error}");

        let error = parse(["--api-key=super-secret"])
            .expect_err("secret command")
            .to_string();
        assert!(!error.contains("super-secret"), "{error}");
        assert!(error.contains("--api-key=<redacted>"), "{error}");
    }
}
