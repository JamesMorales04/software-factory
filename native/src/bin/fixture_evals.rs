//! Deterministic multi-stack fixture evaluation report generator.
//!
//! This binary runs only the embedded fixture corpus. It never contacts a
//! provider or executes a real agent; live-provider evaluation is NOT_TESTED.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let run_id = args
        .first()
        .filter(|value| !value.starts_with('-'))
        .cloned()
        .unwrap_or_else(|| "fixture-eval-local".to_owned());
    let created_at = chrono::Utc::now().to_rfc3339();
    match factory_native::fixture_eval::run_fixture_matrix(&run_id, &created_at) {
        Ok(report) => match serde_json::to_string_pretty(&report) {
            Ok(json) => {
                println!("{json}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("fixture-evals: report encoding failed: {error}");
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            eprintln!("fixture-evals: {error}");
            ExitCode::FAILURE
        }
    }
}
