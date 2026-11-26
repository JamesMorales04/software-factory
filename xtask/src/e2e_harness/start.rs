//! The `start` stage: one canonical Compose bring-up plus every readiness
//! boundary used by the canonical Python stage.

#![allow(dead_code)] // Parity surface ported incrementally; unused helpers are exercised by focused tests and the next milestone.
use std::time::Duration;

use serde_json::Value;

use super::common::{
    Config, Result, State, ensure_dir, log, require_owned_run, wait_url, write_json,
};
use super::host::Host;
use super::http::get_json_unauthenticated;

pub fn start(config: &Config, state: &mut State, host: &Host<'_>, restore: bool) -> Result<()> {
    state.require(&["git_server", "model_dir"])?;
    if restore {
        host.restore_volumes()?;
    } else {
        // Ownership is validated before the destructive down. A failed down is
        // logged and the bring-up continues: Compose may legitimately report
        // nothing to remove on a first run.
        require_owned_run(config)?;
        let down = host.down(true)?;
        if down.timed_out || !down.success {
            return Err(format!(
                "start aborted: Compose down -v failed ({:?}, timed_out={}): {}",
                down.code,
                down.timed_out,
                super::common::tail(&down.stderr, 2000)
            ));
        }
    }
    host.up(!config.no_build, &[])?;
    log("start: Compose bring-up passed");
    for service in [
        "init",
        "provider-bundle",
        "dependency-bundle",
        "environment-builder-bundle",
    ] {
        host.wait_oneshot(service, config.readiness_timeout)?;
    }
    let core = host.core_container()?;
    if core.is_empty() {
        return Err("Core container was not created".into());
    }
    state.set("core_container", Value::String(core));
    state.save()?;
    log("start: one-shot prerequisites and Core container ready");

    wait_url(
        &format!("{}/health", config.base()),
        config.readiness_timeout,
    )?;
    wait_url(
        &format!("{}/core-api/health", config.base()),
        config.readiness_timeout,
    )?;
    host.wait_core("http://supervisor:8766/health", config.readiness_timeout)?;
    host.wait_core("http://runtime:8770/health", config.readiness_timeout)?;
    record_builder_readiness(config)?;
    host.wait_core(
        "http://git-fixture:8080/repo.git/HEAD",
        config.readiness_timeout,
    )?;
    host.wait_core("http://model-fixture:8080/health", config.readiness_timeout)?;
    log("start: all readiness boundaries passed");
    Ok(())
}

fn record_builder_readiness(config: &Config) -> Result<()> {
    let directory = ensure_dir(&config.artifacts_dir.join("diagnostics"))?;
    let health = get_json_unauthenticated(
        &format!("{}/health", config.base()),
        config.operation_timeout,
    )?;
    let builder = health
        .get("environmentBuilder")
        .cloned()
        .unwrap_or_else(|| Value::Object(Default::default()));
    let body = serde_json::json!({
        "at": super::common::now_utc(),
        "status": builder.get("status").cloned().unwrap_or(Value::Null),
        "digest": builder.get("digest").cloned().unwrap_or(Value::Null),
    });
    write_json(&directory.join("builder-readiness.json"), &body)?;
    Ok(())
}

pub fn operation_deadline(config: &Config) -> Option<std::time::Instant> {
    config
        .run_timeout
        .map(|timeout| std::time::Instant::now() + timeout)
}

pub fn default_readiness() -> Option<Duration> {
    Some(Duration::from_secs(
        super::common::DEFAULT_READINESS_TIMEOUT_SECS,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::common::{
        CommandOutput, CommandRunner, RunRequest, State, ensure_run_identity,
    };
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeRunner {
        calls: Mutex<Vec<String>>,
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, request: &RunRequest) -> Result<CommandOutput> {
            self.calls.lock().unwrap().push(request.args.join(" "));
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
        let root =
            std::env::temp_dir().join(format!("factory-e2e-start-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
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
            no_build: true,
            operation_timeout: Duration::from_secs(5),
            readiness_timeout: Some(Duration::from_secs(1)),
            run_timeout: Some(Duration::from_secs(5)),
        }
    }

    #[test]
    fn start_refuses_a_missing_ownership_marker_before_any_compose_command() {
        let config = config("unowned");
        let runner = FakeRunner::default();
        let host = Host::new(&config, &runner);
        let mut state = State::load_or_create(&config.state_path()).unwrap();
        state.set("git_server", serde_json::json!("/run/git/server"));
        state.set("model_dir", serde_json::json!("/run/model"));
        let error = start(&config, &mut state, &host, false).unwrap_err();
        assert!(error.contains("run.json"), "{error}");
        assert!(runner.calls.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(config.root);
    }

    #[test]
    fn start_aborts_when_down_fails() {
        struct DownFailRunner {
            calls: Mutex<Vec<String>>,
        }
        impl CommandRunner for DownFailRunner {
            fn run(&self, request: &RunRequest) -> Result<CommandOutput> {
                let joined = request.args.join(" ");
                self.calls.lock().unwrap().push(joined.clone());
                if joined.contains("down -v") {
                    return Ok(CommandOutput {
                        success: false,
                        code: Some(1),
                        stdout: String::new(),
                        stderr: "down failed".into(),
                        timed_out: false,
                    });
                }
                Ok(CommandOutput {
                    success: true,
                    code: Some(0),
                    stdout: String::new(),
                    stderr: String::new(),
                    timed_out: false,
                })
            }
        }
        let config = config("down-fail");
        let runner = DownFailRunner {
            calls: Mutex::new(Vec::new()),
        };
        let host = Host::new(&config, &runner);
        let mut state = State::load_or_create(&config.state_path()).unwrap();
        ensure_run_identity(&config, &mut state).unwrap();
        state.set("git_server", serde_json::json!("/run/git/server"));
        state.set("model_dir", serde_json::json!("/run/model"));
        let error = start(&config, &mut state, &host, false).unwrap_err();
        assert!(error.contains("Compose down -v failed"), "{error}");
        assert!(
            !runner
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|call| call.contains("up -d"))
        );
        let _ = std::fs::remove_dir_all(config.root);
    }

    #[test]
    fn start_requires_the_prepare_identities_before_touching_compose() {
        let config = config("unprepared");
        let runner = FakeRunner::default();
        let host = Host::new(&config, &runner);
        let mut state = State::load_or_create(&config.state_path()).unwrap();
        let mut state_with_identity = State::load_or_create(&config.state_path()).unwrap();
        ensure_run_identity(&config, &mut state_with_identity).unwrap();
        let error = start(&config, &mut state, &host, false).unwrap_err();
        assert!(error.contains("git_server"), "{error}");
        assert!(runner.calls.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(config.root);
    }
}
