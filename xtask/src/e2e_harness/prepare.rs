//! Host-side `prepare`: disposable Git fixture, model directory and run layout.

#![allow(dead_code)] // Parity surface ported incrementally; unused helpers are exercised by focused tests and the next milestone.
use std::fs;
use std::path::Path;

use serde_json::Value;

use super::common::{Config, Result, State, ensure_dir, now_utc, set_mode, write_json};

pub fn prepare(config: &Config, state: &mut State, cassette: Option<&Path>) -> Result<()> {
    ensure_dir(&config.run_dir)?;
    ensure_dir(&config.artifacts_dir)?;
    ensure_dir(&config.git_dir())?;
    ensure_dir(&config.model_dir())?;
    ensure_dir(&config.run_dir.join("tmp"))?;
    set_mode(&config.model_dir(), 0o755)?;
    if let Some(cassette) = cassette {
        let target = config.model_dir().join("cassette.json");
        fs::copy(cassette, &target).map_err(|error| format!("cannot copy cassette: {error}"))?;
        set_mode(&target, 0o644)?;
        state.set(
            "cassette",
            Value::String(target.to_string_lossy().into_owned()),
        );
    }
    let source = config.git_dir().join("source");
    let server = config.git_dir().join("server");
    ensure_dir(&source.join("src"))?;
    ensure_dir(&server)?;
    if !source.join(".git").exists() {
        git(&source, &["init", "-q"])?;
        git(&source, &["config", "user.name", "Compose E2E"])?;
        git(
            &source,
            &["config", "user.email", "compose-e2e@example.invalid"],
        )?;
        fs::write(source.join("src/seed.txt"), "seed\n")
            .map_err(|error| format!("cannot seed Git fixture: {error}"))?;
        git(&source, &["add", "src/seed.txt"])?;
        git(&source, &["commit", "-qm", "seed"])?;
    }
    let repository = server.join("repo.git");
    if !repository.exists() {
        git(
            &server,
            &[
                "clone",
                "-q",
                "--bare",
                source.to_string_lossy().as_ref(),
                repository.to_string_lossy().as_ref(),
            ],
        )?;
        git(&repository, &["update-server-info"])?;
    }
    state.set(
        "git_server",
        Value::String(repository.to_string_lossy().into_owned()),
    );
    state.set(
        "model_dir",
        Value::String(config.model_dir().to_string_lossy().into_owned()),
    );
    state.set(
        "run_dir",
        Value::String(config.run_dir.to_string_lossy().into_owned()),
    );
    state.set("prepared_at", Value::String(now_utc()));
    state.save()?;
    write_json(
        &config.artifacts_dir.join("prepare.json"),
        &serde_json::json!({
            "status": "PASS",
            "gitServer": repository,
            "modelDir": config.model_dir(),
            "at": now_utc(),
        }),
    )?;
    Ok(())
}

fn git(cwd: &Path, arguments: &[&str]) -> Result<()> {
    let output = std::process::Command::new("git")
        .args(arguments)
        .current_dir(cwd)
        .output()
        .map_err(|error| format!("git {:?} failed: {error}", arguments))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "git {:?} failed: {}",
            arguments,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}
