//! Command-line entrypoint for the Rust environment builder first slice.
//!
//! Implemented: `descriptor`, `self-test`.
//! Not yet ported: `resolve`, `build`, `fetch`, `check`. Those commands fail
//! closed with `ENVIRONMENT_BUILDER_UNAVAILABLE`; the Python entrypoint remains
//! authoritative in the builder image until behavior parity is proven.

use std::process::ExitCode;

use serde::Serialize;
use serde_json::Value;

use crate::planning::environment::{EnvironmentBlockerCode, EnvironmentError};

use super::request;
use super::util::{builder_error, json_spaced};

const USAGE: &str =
    "usage: factory-environment-builder <descriptor|self-test|resolve|build|fetch|check>";

pub fn run(args: impl IntoIterator<Item = String>) -> ExitCode {
    let mut args = args.into_iter();
    let Some(command) = args.next() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let result = match command.as_str() {
        "-h" | "--help" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        "descriptor" => print_value(request::descriptor()),
        "self-test" => request::self_test().and_then(print_value),
        "resolve" | "build" | "fetch" | "check" => Err(not_ported(&command)),
        other => {
            eprintln!("unknown command: {other}");
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if print_value(failure(&error)).is_err() {
                eprintln!("{}: {}", error.code.as_str(), error.message);
            }
            ExitCode::from(2)
        }
    }
}

fn print_value<T: Serialize>(value: T) -> Result<(), EnvironmentError> {
    let text = json_spaced(&value).map_err(|error| {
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

fn not_ported(command: &str) -> EnvironmentError {
    builder_error(
        EnvironmentBlockerCode::EnvironmentBuilderUnavailable,
        format!(
            "the Rust environment-builder first slice does not implement {command}; the Python builder entrypoint remains authoritative until parity"
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unported_commands_fail_closed_with_a_typed_code() {
        let error = not_ported("build");
        assert_eq!(
            error.code,
            EnvironmentBlockerCode::EnvironmentBuilderUnavailable
        );
        assert!(error.message.contains("does not implement build"));
    }

    #[test]
    fn failure_shape_matches_the_python_cli() {
        let value = failure(&not_ported("check"));
        assert_eq!(value["status"], "FAILED");
        assert_eq!(value["blocker"]["code"], "ENVIRONMENT_BUILDER_UNAVAILABLE");
    }
}
