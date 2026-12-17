//! Candidate-bound scenario manifest for the Rust E2E harness.
//!
//! The manifest schema and status rules mirror `scripts/e2e/common.py`. A
//! partial scenario is PARTIAL, a dirty worktree can never be PASS, and a HEAD
//! change during the run is a FAIL.

#![allow(dead_code)] // Parity surface ported incrementally; unused helpers are exercised by focused tests and the next milestone.
use serde_json::{Value, json};

use super::common::{Config, Result, State, git_output, git_status, now_utc, write_json};

pub const MANIFEST_SCHEMA: &str = "factory-e2e-scenario-manifest-v1";

pub fn completion_status(
    completed: &std::collections::BTreeSet<String>,
    mandatory: &std::collections::BTreeSet<String>,
    summary_status: Option<&str>,
    restart_ok: bool,
    dirty: bool,
) -> &'static str {
    if dirty {
        return "PARTIAL";
    }
    if !mandatory.is_subset(completed) {
        return "PARTIAL";
    }
    if summary_status != Some("PASS") || !restart_ok {
        return "PARTIAL";
    }
    "PASS"
}

pub struct ManifestRequest<'a> {
    pub status: &'a str,
    pub started_at: &'a str,
    pub error: Option<&'a str>,
    pub scenarios_ran: Option<Vec<String>>,
    pub candidate_sha: Option<&'a str>,
    pub cleanup_result: Option<&'a Value>,
}

pub fn write_manifest(
    config: &Config,
    state: &State,
    request: ManifestRequest<'_>,
) -> Result<Value> {
    let head = git_output(&config.root, &["rev-parse", "HEAD"]);
    let frozen = request
        .candidate_sha
        .map(str::to_string)
        .or_else(|| state.get_string("candidate_sha"))
        .unwrap_or_else(|| head.clone());
    let mut base = git_output(&config.root, &["merge-base", "HEAD", "origin/main"]);
    if base == "unknown" {
        base = head.clone();
    }
    let live_dirty = !git_status(&config.root)?.is_empty();
    let dirty = live_dirty || state.get("dirty").and_then(Value::as_bool) == Some(true);
    let head_changed = frozen != head;
    let mut status = request.status.to_string();
    let mut error = request.error.map(str::to_string);
    if status == "PASS"
        && let Some(cleanup) = request.cleanup_result
        && !matches!(
            cleanup.get("status").and_then(Value::as_str),
            Some("PASS" | "KEPT")
        )
    {
        status = "FAIL".into();
        if error.is_none() {
            error = Some(format!(
                "Compose cleanup did not complete: {}",
                cleanup
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("UNKNOWN")
            ));
        }
    }
    if status == "PASS" && (head_changed || dirty) {
        status = "FAIL".into();
        if error.is_none() {
            error = Some(if head_changed {
                format!("manifest HEAD changed: bound {frozen}, observed {head}")
            } else {
                "manifest observed a dirty worktree".into()
            });
        }
    }
    let stages = state
        .get("stage_results")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let mut selected_state = serde_json::Map::new();
    if let Some(object) = state.object() {
        for key in [
            "project_id",
            "action_id",
            "profile_id",
            "profile_revision_id",
            "intake_id",
            "intake_action_id",
            "intake_lead_request_id",
            "plan_hash",
            "campaign_id",
            "attempt_id",
            "candidate_id",
            "candidate_commit",
            "gate_outcome",
            "verifier_receipt_id",
            "reviewer_receipt_id",
            "cassette_sha256",
            "scenario_sha256",
            "restart_persistence",
            "summary",
        ] {
            if let Some(value) = object.get(key) {
                selected_state.insert(key.to_string(), value.clone());
            }
        }
    }
    let manifest = json!({
        "schema": MANIFEST_SCHEMA,
        "status": status,
        "scenario": config.scenario,
        "scenarioSha256": state.get("scenario_sha256").cloned().unwrap_or(Value::Null),
        "runId": config.run_id,
        "startedAt": request.started_at,
        "finishedAt": now_utc(),
        "base": base,
        "candidate": if dirty { format!("{frozen}-dirty") } else { frozen.clone() },
        "head": head,
        "headChanged": head_changed,
        "dirty": dirty,
        "project": config.project,
        "port": config.port,
        "provider": config.provider,
        "cassetteSha256": state.get("cassette_sha256").cloned().unwrap_or(Value::Null),
        "github": config.github,
        "browser": config.browser,
        "paidInference": false,
        "security": {
            "mode": "TRUSTED_LOCAL",
            "isolated": false,
            "certified": false,
        },
        "stages": stages,
        "scenariosRan": request
            .scenarios_ran
            .unwrap_or_else(|| vec![config.from_stage.clone(), config.to_stage.clone()]),
        "state": selected_state,
        "cleanup": request.cleanup_result.cloned().unwrap_or(Value::Null),
        "error": error,
        "limitations": [
            "Development harness only; not independent acceptance.",
            "TRUSTED_LOCAL; no isolation or certification claim.",
            "Provider is a deterministic local fixture or validated cassette; no paid inference ran.",
            "GitHub is not contacted by this scenario.",
            "A partial scenario is PARTIAL, never PASS.",
        ],
        "artifacts": {
            "manifest": "manifest.json",
            "commands": "logs/commands.log",
            "diagnostics": "diagnostics",
        },
    });
    write_json(&config.artifacts_dir.join("manifest.json"), &manifest)?;
    write_json(&config.run_dir.join("manifest.json"), &manifest)?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::env;
    use std::fs;
    use std::time::Duration;

    fn config(label: &str) -> Config {
        let root = env::temp_dir().join(format!(
            "factory-e2e-manifest-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .unwrap();
        std::process::Command::new("git")
            .args(["config", "user.email", "test@example.invalid"])
            .current_dir(&root)
            .status()
            .unwrap();
        std::process::Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(&root)
            .status()
            .unwrap();
        fs::write(root.join("seed.txt"), "seed\n").unwrap();
        std::process::Command::new("git")
            .args(["add", "seed.txt"])
            .current_dir(&root)
            .status()
            .unwrap();
        std::process::Command::new("git")
            .args(["commit", "-qm", "seed"])
            .current_dir(&root)
            .status()
            .unwrap();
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
            no_build: false,
            operation_timeout: Duration::from_secs(5),
            readiness_timeout: Some(Duration::from_secs(5)),
            run_timeout: Some(Duration::from_secs(5)),
        }
    }

    #[test]
    fn partial_manifest_never_claims_pass() {
        let config = config("partial");
        let state = State::load_or_create(&config.state_path()).unwrap();
        let manifest = write_manifest(
            &config,
            &state,
            ManifestRequest {
                status: "PARTIAL",
                started_at: "2026-11-12T00:00:00Z",
                error: None,
                scenarios_ran: Some(vec!["prepare".into(), "gate".into()]),
                candidate_sha: None,
                cleanup_result: None,
            },
        )
        .unwrap();
        assert_eq!(manifest["status"], "PARTIAL");
        assert_eq!(manifest["paidInference"], false);
        assert_eq!(manifest["security"]["isolated"], false);
        assert_eq!(manifest["security"]["certified"], false);
        assert_eq!(manifest["provider"], "fixture");
        assert_eq!(manifest["github"], "fake");
        assert_eq!(manifest["browser"], "none");
        assert!(config.artifacts_dir.join("manifest.json").is_file());
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn a_dirty_worktree_cannot_pass_and_a_failed_cleanup_fails() {
        let config = config("dirty");
        let state = State::load_or_create(&config.state_path()).unwrap();
        let head = super::super::common::git_head(&config.root).unwrap();
        let cleanup_failure = write_manifest(
            &config,
            &state,
            ManifestRequest {
                status: "PASS",
                started_at: "2026-11-12T00:00:00Z",
                error: None,
                scenarios_ran: None,
                candidate_sha: Some(head.as_str()),
                cleanup_result: Some(&json!({"status": "FAIL"})),
            },
        )
        .unwrap();
        assert_eq!(cleanup_failure["status"], "FAIL");
        assert!(
            cleanup_failure["error"]
                .as_str()
                .unwrap_or_default()
                .contains("cleanup")
        );
        fs::write(config.root.join("dirty.txt"), "dirty\n").unwrap();
        let dirty = write_manifest(
            &config,
            &state,
            ManifestRequest {
                status: "PASS",
                started_at: "2026-11-12T00:00:00Z",
                error: None,
                scenarios_ran: None,
                candidate_sha: Some(head.as_str()),
                cleanup_result: None,
            },
        )
        .unwrap();
        assert_eq!(dirty["status"], "FAIL");
        assert_eq!(dirty["dirty"], true);
        assert!(dirty["candidate"].as_str().unwrap().ends_with("-dirty"));
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn completion_status_requires_every_mandatory_stage_and_restart() {
        let completed = ["prepare", "gate", "summary"]
            .into_iter()
            .map(str::to_string)
            .collect::<BTreeSet<_>>();
        let mandatory = ["prepare", "gate", "summary"]
            .into_iter()
            .map(str::to_string)
            .collect::<BTreeSet<_>>();
        assert_eq!(
            completion_status(&completed, &mandatory, Some("PASS"), true, false),
            "PASS"
        );
        assert_eq!(
            completion_status(&completed, &mandatory, Some("PARTIAL"), true, false),
            "PARTIAL"
        );
        assert_eq!(
            completion_status(&completed, &mandatory, Some("PASS"), false, false),
            "PARTIAL"
        );
        assert_eq!(
            completion_status(&completed, &mandatory, Some("PASS"), true, true),
            "PARTIAL"
        );
    }
}
