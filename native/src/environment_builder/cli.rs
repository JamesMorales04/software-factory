//! Command-line entrypoint for the Rust environment builder.
//!
//! Implemented: `descriptor`, `self-test`, `resolve`, `build`, `fetch`, `check`, `install`.
//! This binary is the builder image entrypoint since the 2026-11-25 cutover.

use std::process::ExitCode;

use serde::Serialize;
use serde_json::Value;

use crate::planning::environment::{EnvironmentBlockerCode, EnvironmentError};

use super::commands::{self, CheckOutcome};
use super::request;
use super::util::{builder_error, json_spaced_ascii};

const USAGE: &str =
    "usage: factory-environment-builder <descriptor|self-test|resolve|build|fetch|check|install>";

pub fn run(args: impl IntoIterator<Item = String>) -> ExitCode {
    let args: Vec<String> = args.into_iter().collect();
    let Some(command) = args.first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let rest = &args[1..];
    match command.as_str() {
        "-h" | "--help" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        "descriptor" => match print_value(request::descriptor()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => report_error(&error),
        },
        "self-test" => match request::self_test().and_then(print_value) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => report_error(&error),
        },
        "check" => {
            if let Err(message) = commands::validate_check_cli(rest) {
                eprintln!("{USAGE}");
                eprintln!("{message}");
                return ExitCode::from(2);
            }
            match commands::check(rest) {
                Ok(CheckOutcome::Passed) => ExitCode::SUCCESS,
                Ok(CheckOutcome::Failed) => ExitCode::from(1),
                Err(error) => report_error(&error),
            }
        }
        "resolve" => {
            if let Err(message) = commands::validate_operation_cli(rest) {
                eprintln!("{USAGE}");
                eprintln!("{message}");
                return ExitCode::from(2);
            }
            match commands::resolve(rest) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => report_error(&error),
            }
        }
        "build" => {
            if let Err(message) = commands::validate_build_cli(rest, None) {
                eprintln!("{USAGE}");
                eprintln!("{message}");
                return ExitCode::from(2);
            }
            match commands::build(rest, None) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => report_error(&error),
            }
        }
        "fetch" => {
            if let Err(message) = commands::validate_build_cli(rest, Some("fetch")) {
                eprintln!("{USAGE}");
                eprintln!("{message}");
                return ExitCode::from(2);
            }
            match commands::build(rest, Some("fetch")) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => report_error(&error),
            }
        }
        "install" => {
            if let Err(message) = commands::validate_install_cli(rest) {
                eprintln!("{USAGE}");
                eprintln!("{message}");
                return ExitCode::from(2);
            }
            match commands::install(rest) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => report_error(&error),
            }
        }
        other => {
            eprintln!("unknown command: {other}");
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn report_error(error: &EnvironmentError) -> ExitCode {
    if print_value(failure(error)).is_err() {
        eprintln!("{}: {}", error.code.as_str(), error.message);
    }
    ExitCode::from(2)
}

fn print_value<T: Serialize>(value: T) -> Result<(), EnvironmentError> {
    let text = json_spaced_ascii(&value).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuilderUnavailable,
            format!("cannot serialize builder output: {error}"),
        )
    })?;
    println!("{text}");
    Ok(())
}

fn failure(error: &EnvironmentError) -> Value {
    serde_json::json!({
        "status": "FAILED",
        "blocker": {
            "code": error.code.as_str(),
            "message": &error.message,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_shape_matches_the_python_cli() {
        let error = builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            "offline miss",
        );
        let value = failure(&error);
        assert_eq!(value["status"], "FAILED");
        assert_eq!(value["blocker"]["code"], "ENVIRONMENT_NETWORK_DENIED");
    }
}
