//! Repository engineering automation. Xtask coordinates existing tools; it is
//! not a product runtime, policy engine or test framework.

use std::env;
use std::process::{Command, ExitCode};

mod check;
mod e2e;
mod governance;
mod process;
mod stage_telemetry;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_help();
        return ExitCode::SUCCESS;
    }
    let result = match (args[0].as_str(), args.get(1).map(String::as_str)) {
        ("check", None) => check::check(),
        ("check-container", None) => check::check_container(),
        ("test", None) => check::test(),
        ("migrate", None) => check::migrate(),
        ("sqlx-check", None) => check::sqlx_offline("check"),
        ("sqlx-prepare", None) => check::sqlx_offline("prepare"),
        ("security", None) => check::security(),
        ("office", None) => check::office(),
        ("stage-telemetry", Some("codegen")) => stage_telemetry::codegen(),
        ("stage-telemetry", Some("node")) => stage_telemetry::node(),
        ("stage-telemetry", Some("both")) => stage_telemetry::both(),
        ("stage-telemetry", Some(_)) => {
            eprintln!("unknown stage-telemetry command: {}", args.join(" "));
            return ExitCode::FAILURE;
        }
        ("stage-telemetry", None) => {
            eprintln!("usage: cargo xtask stage-telemetry <codegen|node|both>");
            return ExitCode::FAILURE;
        }
        ("validate-architecture", None) => governance::architecture(),
        ("governance", None) => governance::governance(),
        ("e2e", Some("recovery")) => e2e::recovery(),
        ("e2e", Some("dispatch")) => e2e::dispatch(),
        ("e2e", Some("office")) => e2e::office(),
        ("e2e", Some("intake")) => e2e::intake(),
        ("e2e", Some("intake-full")) => e2e::intake_full(),
        ("e2e", Some("negatives")) => e2e::negatives(),
        ("e2e", Some("provider")) => e2e::provider(),
        ("e2e", Some("scenario")) => e2e::scenario(&args[2..]),
        ("e2e", Some(_)) => e2e::unsupported(args.get(1).map(String::as_str).unwrap_or_default()),
        ("e2e", None) => e2e::list(),
        _ => {
            eprintln!("unknown xtask command: {}", args.join(" "));
            print_help();
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

fn print_help() {
    println!(
        "Software Factory engineering automation

Usage: cargo xtask <command>

Commands:
  check                   fmt --check, strict Clippy, tests, build, docs, audit
  check-container         containerized gates; skips host-userns bwrap boundary tests
  test                    cargo test --workspace --locked
  migrate                 verify migrations against a disposable SQLite database
  sqlx-check              verify committed SQLx offline metadata against a migrated schema
  sqlx-prepare            regenerate committed SQLx offline metadata
  security                sandbox isolation tests and repository hygiene audit
  office                  Office typecheck, lint and production build
  stage-telemetry codegen Rust ts-rs export + generated TS drift gate
  stage-telemetry node    Focused StageTelemetry parser/UI Node checks
  stage-telemetry both    Codegen first, then focused Node checks
  validate-architecture   native architecture and capability consistency
  governance              architecture consistency plus legacy inventory
  e2e recovery            process-level Core restart and durable-state recovery
  e2e dispatch            fixture Campaign, Worker, candidate, receipts and gate
  e2e office              real Chromium journey against the Rust Core Office
  e2e intake              unified intake with a deterministic fake model gateway
  e2e intake-full         unified intake through Worker, candidate, verifier, reviewer, gate and restart
  e2e negatives           deterministic scope, verification, authorization and lease negatives
  e2e provider            deterministic fake-provider Attempt through Core, Worker, Supervisor and gate
  e2e scenario [args...]  stage-addressed Compose scenario; run with --list/--doctor
  e2e                     list available deterministic E2E suites

Xtask coordinates existing tools. It never starts a paid provider session and
is not part of the installed Factory runtime."
    );
}

pub(crate) fn cargo() -> Command {
    Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
}
