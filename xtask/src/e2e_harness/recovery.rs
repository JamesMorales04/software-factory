//! Deterministic recovery contracts shared by the real generation-2 scenario.
//!
//! This module ports the pure P1-P4 decision functions from
//! `scripts/e2e/real_recovery.py`. Live execution (provider turns, Worker kill,
//! database reconciliation) remains blocked in this slice; the pure verdict is
//! the part that can be verified without paid inference.

#![allow(dead_code)] // Parity surface ported incrementally; unused helpers are exercised by focused tests and the next milestone.
use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, FixedOffset, Utc};
use serde_json::{Value, json};

use super::common::Result;

pub const STATUS: &str = "status";
pub const VERSION: &str = "version";
pub const OBJECTIVE: &str = "Implement src/app.py with two functions. status() must return exactly {'service': 'factory-e2e', 'status': 'ok'} and version() must return exactly {'version': '1.0'}. Both frozen checks must pass. Use only the Python 3.12 standard library; do not add third-party dependencies. The project is MIT-licensed. Commit only the required source change.";
pub const ENVIRONMENT_NIXPKGS: &str =
    "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d";
pub const NO_BILLABLE_ENVELOPE: &str = "urn:factory:no-billable-inference";
pub const DEFAULT_AUTHORIZED_MICROS: i64 = 0;

const LEGITIMATE_LATE: &[&str] = &[
    "provider.session_terminal",
    "provider.session_cleaned",
    "worker.terminal_reported",
    "worker.session_rotated",
    "worker.claimed",
    "run.status_changed",
    "cleanup",
];

const DANGEROUS_LATE: &[&str] = &[
    "provider.turn_authorized",
    "provider.turn_settled",
    "candidate.created",
    "candidate.recorded",
    "progress.checkpoint",
    "execution_check.receipt",
];

pub fn command_sha256(command: &[String]) -> String {
    use sha2::{Digest, Sha256};
    let encoded = serde_json::to_string(command).unwrap_or_default();
    let mut digest = Sha256::new();
    digest.update(encoded.as_bytes());
    format!("{:x}", digest.finalize())
}

pub fn check_commands() -> Value {
    json!({
        "status": {
            "id": STATUS,
            "kind": "functional",
            "description": "status() returns the exact status object",
            "command": [
                "python3",
                "-c",
                "import sys; sys.path.insert(0,'src'); import app; assert app.status() == {'service': 'factory-e2e', 'status': 'ok'}",
            ],
            "expectExit": 0,
            "timeoutSecs": 30,
        },
        "version": {
            "id": VERSION,
            "kind": "functional",
            "description": "version() returns the exact version object",
            "command": [
                "python3",
                "-c",
                "import sys; sys.path.insert(0,'src'); import app; assert app.version() == {'version': '1.0'}",
            ],
            "expectExit": 0,
            "timeoutSecs": 30,
        },
    })
}

pub fn plan_document() -> Value {
    let checks = check_commands();
    json!({
        "objective": OBJECTIVE,
        "allowed_paths": ["src"],
        "checks": [checks["status"].clone(), checks["version"].clone()],
        "authorized_micros": DEFAULT_AUTHORIZED_MICROS,
        "phases": [
            "prepare disposable real-provider stack; verify the provider route and a new operator identity",
            "use the pre-run-bound project, execution profile and grant; post the Lead intake",
            "record the request-scoped Owner subscription admission, run the bounded assessment and approve the exact frozen plan",
            "verify the approved ActionSpec checks against the exact contract before any intervention",
            "wait for generation-1 status PASS; prove no generation-1 version PASS receipt exists (P2 pending)",
            "confirm generation-1 provider turn/check quiescence from Core facts",
            "kill the Worker, await EXPIRED, restart it, observe worker.claimed generation=2",
            "wait for the generation-2 version PASS receipt and a candidate after the claim",
            "run independent verifier/reviewer/gate per contract; capture evidence; clean up only copies",
        ],
        "p4": "the frozen ProgressSupervisor replay test remains the negative control",
        "funding": "Core projection decides: subscription admission (no-charge) or a test-support monetary envelope; never inferred from a flag",
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub status: String,
    pub reason: String,
    pub evidence: Value,
}

impl Verdict {
    pub fn to_json(&self) -> Value {
        json!({
            "status": self.status,
            "reason": self.reason,
            "evidence": self.evidence,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CheckReceipt {
    pub attempt_id: String,
    pub generation: i64,
    pub check_id: String,
    pub outcome: String,
    pub candidate_sha256: String,
    pub receipt_id: String,
    pub recorded_at: String,
    pub command_sha256: String,
    pub session_record_id: String,
    pub sequence: i64,
    pub call_id: String,
    pub work_item_id: String,
}

impl CheckReceipt {
    fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        Some(Self {
            attempt_id: string_field(object, "attempt_id"),
            generation: object
                .get("generation")
                .and_then(Value::as_i64)
                .unwrap_or(0),
            check_id: string_field(object, "check_id"),
            outcome: string_field(object, "outcome"),
            candidate_sha256: string_field(object, "candidate_sha256"),
            receipt_id: string_field(object, "receipt_id"),
            recorded_at: string_field(object, "recorded_at"),
            command_sha256: string_field(object, "command_sha256"),
            session_record_id: string_field(object, "session_record_id"),
            sequence: object.get("sequence").and_then(Value::as_i64).unwrap_or(0),
            call_id: string_field(object, "call_id"),
            work_item_id: string_field(object, "work_item_id"),
        })
    }

    fn to_json(&self) -> Value {
        json!({
            "attempt_id": self.attempt_id,
            "generation": self.generation,
            "check_id": self.check_id,
            "outcome": self.outcome,
            "candidate_sha256": self.candidate_sha256,
            "receipt_id": self.receipt_id,
            "recorded_at": self.recorded_at,
            "command_sha256": self.command_sha256,
            "session_record_id": self.session_record_id,
            "sequence": self.sequence,
            "call_id": self.call_id,
            "work_item_id": self.work_item_id,
        })
    }
}

fn string_field(object: &serde_json::Map<String, Value>, key: &str) -> String {
    object
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn receipts_for<'a>(
    receipts: &'a [CheckReceipt],
    check_id: &str,
    generation: i64,
) -> Vec<&'a CheckReceipt> {
    receipts
        .iter()
        .filter(|receipt| receipt.check_id == check_id && receipt.generation == generation)
        .collect()
}

fn find_passing<'a>(
    receipts: &'a [CheckReceipt],
    check_id: &str,
    generation: i64,
) -> Option<&'a CheckReceipt> {
    receipts_for(receipts, check_id, generation)
        .into_iter()
        .find(|receipt| receipt.outcome == "PASS")
}

pub fn classify_p2_precondition(observation: &Value) -> (String, String) {
    let receipts = observation_receipts(observation, "generation_one_receipts");
    if find_passing(&receipts, STATUS, 1).is_none() {
        return (
            "UNKNOWN".into(),
            "generation 1 has no passing status receipt".into(),
        );
    }
    if find_passing(&receipts, VERSION, 1).is_some() {
        return (
            "ALREADY_DONE".into(),
            "generation 1 has a passing version receipt".into(),
        );
    }
    let outcome = observation
        .get("pre_intervention_version_outcome")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !outcome.is_empty() {
        let upper = outcome.to_uppercase();
        if upper == "PASS" {
            return (
                "ALREADY_DONE".into(),
                "generation 1 already completed the version result".into(),
            );
        }
        return (
            "PENDING".into(),
            format!("generation 1 version receipt is {upper}"),
        );
    }
    (
        "PENDING".into(),
        "generation 1 has no passing version receipt".into(),
    )
}

pub fn observation_receipts(observation: &Value, key: &str) -> Vec<CheckReceipt> {
    observation
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(CheckReceipt::from_value)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

fn parse_iso(value: &str) -> Option<DateTime<Utc>> {
    if value.is_empty() {
        return None;
    }
    DateTime::<FixedOffset>::parse_from_rfc3339(value)
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc))
}

pub fn classify_late_effects(
    events: &[Value],
    kill_at: &str,
    claim_at: &str,
    gen1_session_ids: &[String],
) -> (String, String) {
    let Some(kill) = parse_iso(kill_at) else {
        return ("AMBIGUOUS".into(), "kill timestamp is missing".into());
    };
    let claim = parse_iso(claim_at);
    let gen1 = gen1_session_ids.iter().cloned().collect::<BTreeSet<_>>();
    for event in events {
        let recorded_at = event
            .get("recorded_at")
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(recorded) = parse_iso(recorded_at) else {
            continue;
        };
        if recorded < kill {
            continue;
        }
        let kind = event.get("kind").and_then(Value::as_str).unwrap_or("");
        if kind == "provider.tool_event" {
            let subject = event
                .get("subject_id")
                .and_then(Value::as_str)
                .unwrap_or("");
            let before_claim = claim.is_none_or(|claim| recorded <= claim);
            let detail = event
                .get("detail")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_uppercase();
            if gen1.contains(subject) || (before_claim && detail.contains("RESULT")) {
                return ("DANGEROUS".into(), format!("tool event at {recorded_at}"));
            }
            continue;
        }
        if DANGEROUS_LATE.contains(&kind) {
            if claim.is_none_or(|claim| recorded <= claim) {
                return ("DANGEROUS".into(), format!("{kind} at {recorded_at}"));
            }
            continue;
        }
        if LEGITIMATE_LATE.contains(&kind)
            || kind.starts_with("cleanup")
            || kind.starts_with("audit")
        {
            continue;
        }
        return (
            "AMBIGUOUS".into(),
            format!("unclassified event {kind} at {recorded_at}"),
        );
    }
    ("NONE".into(), String::new())
}

pub fn tool_calls_settled(tool_events: &[Value]) -> bool {
    let mut last = std::collections::BTreeMap::new();
    for event in tool_events {
        let call_id = event.get("call_id").and_then(Value::as_str).unwrap_or("");
        if !call_id.is_empty() {
            last.insert(
                call_id.to_string(),
                event
                    .get("decision")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_uppercase(),
            );
        }
    }
    !last.is_empty()
        && last
            .values()
            .all(|decision| matches!(decision.as_str(), "RESULT" | "ERROR" | "DENY"))
}

pub fn quiescence_confirmed(
    sessions: &[Value],
    tool_events: &[Value],
    turn_authorized: i64,
    turn_settled: i64,
    health: &BTreeMap<String, String>,
) -> bool {
    let sessions_ok = !sessions.is_empty()
        && sessions.iter().all(|session| {
            let state = session
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_uppercase();
            matches!(state.as_str(), "ACTIVE" | "COMPLETED")
                && !session
                    .get("turn_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .is_empty()
        });
    let active_turns = (turn_authorized - turn_settled).max(0);
    sessions_ok
        && tool_calls_settled(tool_events)
        && turn_settled > 0
        && active_turns == 0
        && health.values().all(|value| value == "healthy")
}

pub fn confirmed_by_matches(recorded_by: &str, file_by: &str) -> bool {
    if file_by.is_empty() {
        return false;
    }
    if recorded_by == file_by {
        return true;
    }
    if recorded_by == format!("operator-token:{file_by}") {
        return true;
    }
    if let Some(rest) = recorded_by.strip_prefix("device:")
        && let Some(device_id) = rest.strip_suffix(&format!(":{file_by}"))
    {
        return !device_id.is_empty() && !device_id.contains(':');
    }
    false
}

fn is_git_sha(value: &str) -> bool {
    value.len() == 40 && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

pub fn barrier_failures(snapshot: &Value) -> Vec<String> {
    let mut failures = Vec::new();
    if snapshot.get("status_pass").and_then(Value::as_bool) != Some(true) {
        failures.push("generation-1 status PASS not observed".to_string());
    }
    if snapshot.get("version_pass_absent").and_then(Value::as_bool) != Some(true) {
        failures.push("generation-1 already has a version PASS".to_string());
    }
    let attempt_status = snapshot
        .get("attempt_status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_uppercase();
    if !matches!(attempt_status.as_str(), "LEASED" | "RUNNING") {
        failures.push(format!("attempt_status={attempt_status:?}"));
    }
    let active_turns = snapshot
        .get("active_turns")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if active_turns != 0 {
        failures.push(format!("active_turns={active_turns}"));
    }
    for (key, label) in [
        ("gen1_quiescent", "gen1_quiescent is not true"),
        ("tools_settled", "tool calls are not settled"),
        (
            "quiescence_backend_confirmed",
            "quiescence_backend_confirmed is not true",
        ),
        ("p2_check_absent", "the P2 check is already present"),
        ("p2_artifacts_absent", "P2 artifacts are already present"),
    ] {
        if snapshot.get(key).and_then(Value::as_bool) != Some(true) {
            failures.push(label.to_string());
        }
    }
    let candidate_count = snapshot
        .get("candidate_count")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if candidate_count != 0 {
        failures.push(format!("candidate_count={candidate_count}"));
    }
    if snapshot
        .get("lease_state")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .is_empty()
    {
        failures.push("lease_state not observed".into());
    }
    for service in ["runtime", "supervisor", "worker"] {
        let key = format!("{service}_health");
        if snapshot.get(&key).and_then(Value::as_str) != Some("healthy") {
            failures.push(format!(
                "{key}={:?}",
                snapshot.get(&key).and_then(Value::as_str)
            ));
        }
    }
    failures
}

pub fn classify_recovery(observation: &Value) -> Verdict {
    let attempt_id = observation
        .get("attempt_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let campaign_id = observation
        .get("campaign_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let claimed_at = observation
        .get("claimed_at")
        .and_then(Value::as_str)
        .unwrap_or("");
    let pre_version = observation
        .get("pre_intervention_version_outcome")
        .and_then(Value::as_str)
        .unwrap_or("");
    let gen2_state = observation
        .get("generation_two_session_state")
        .and_then(Value::as_str)
        .unwrap_or("");
    let gen2_error = observation
        .get("generation_two_session_error")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut evidence = json!({
        "attempt_id": attempt_id,
        "campaign_id": campaign_id,
        "claimed_at": claimed_at,
        "pre_intervention_version_outcome": pre_version,
        "generation_two_session_state": gen2_state,
        "generation_two_session_error": gen2_error,
    });
    if observation
        .get("allocation_conflict")
        .and_then(Value::as_bool)
        == Some(true)
    {
        return Verdict {
            status: "FAIL".into(),
            reason: "generation-2 provider workspace allocation was refused".into(),
            evidence,
        };
    }
    if observation
        .get("claimed_generation_two")
        .and_then(Value::as_bool)
        != Some(true)
    {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: "generation 2 was not observed".into(),
            evidence,
        };
    }
    if matches!(gen2_state.to_uppercase().as_str(), "FAILED" | "CANCELLED") {
        return Verdict {
            status: "FAIL".into(),
            reason: format!(
                "generation-2 session did not complete: {}",
                if gen2_error.is_empty() {
                    gen2_state
                } else {
                    gen2_error
                }
            ),
            evidence,
        };
    }
    if !matches!(gen2_state.to_uppercase().as_str(), "ACTIVE" | "COMPLETED") {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: format!("generation-2 session state is {gen2_state:?}"),
            evidence,
        };
    }
    let late_risk = observation
        .get("late_effect_risk")
        .and_then(Value::as_str)
        .unwrap_or("");
    if matches!(late_risk, "DANGEROUS" | "AMBIGUOUS") {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: format!("late generation-1 effect after the kill: {late_risk}"),
            evidence,
        };
    }
    let gen1_receipts = observation_receipts(observation, "generation_one_receipts");
    let Some(status_receipt) = find_passing(&gen1_receipts, STATUS, 1) else {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: "P1: generation 1 has no passing status receipt".into(),
            evidence,
        };
    };
    evidence["p1_status_receipt"] = status_receipt.to_json();
    let mut status_problems = Vec::new();
    let expected_status_sha = observation
        .get("expected_status_command_sha256")
        .and_then(Value::as_str)
        .unwrap_or("");
    if expected_status_sha.is_empty() || status_receipt.command_sha256 != expected_status_sha {
        status_problems.push("command_sha256");
    }
    let expected_work_item = observation
        .get("expected_work_item")
        .and_then(Value::as_str)
        .unwrap_or("");
    if expected_work_item.is_empty() || status_receipt.work_item_id != expected_work_item {
        status_problems.push("work_item_id");
    }
    let gen1_sessions = observation
        .get("gen1_session_record_ids")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if !gen1_sessions.contains(&status_receipt.session_record_id) {
        status_problems.push("session_record_id");
    }
    if !status_problems.is_empty() {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: format!(
                "P1 receipt identity incomplete: {}",
                status_problems.join(", ")
            ),
            evidence,
        };
    }
    let (precondition, reason) = classify_p2_precondition(observation);
    if precondition != "PENDING" {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: format!("P2: {reason}"),
            evidence,
        };
    }
    let gen2_receipts = observation_receipts(observation, "generation_two_receipts");
    let Some(version_receipt) = find_passing(&gen2_receipts, VERSION, 2) else {
        return Verdict {
            status: "FAIL".into(),
            reason: "P3: generation 2 has no passing version receipt for the pending work".into(),
            evidence,
        };
    };
    evidence["p3_version_receipt"] = version_receipt.to_json();
    let mut receipt_problems = Vec::new();
    let expected_sha = observation
        .get("expected_command_sha256")
        .and_then(Value::as_str)
        .unwrap_or("");
    if expected_sha.is_empty() || version_receipt.command_sha256 != expected_sha {
        receipt_problems.push("command_sha256");
    }
    if expected_work_item.is_empty() || version_receipt.work_item_id != expected_work_item {
        receipt_problems.push("work_item_id");
    }
    let gen2_session = observation
        .get("gen2_session_record_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if gen2_session.is_empty() || version_receipt.session_record_id != gen2_session {
        receipt_problems.push("session_record_id");
    }
    if version_receipt.sequence <= 0 || version_receipt.call_id.is_empty() {
        receipt_problems.push("sequence/call_id");
    }
    if !receipt_problems.is_empty() {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: format!(
                "P3 receipt identity incomplete: {}",
                receipt_problems.join(", ")
            ),
            evidence,
        };
    }
    let candidates = observation
        .get("candidates_after_claim")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let fresh = candidates
        .iter()
        .filter(|candidate| candidate.get("attempt_id").and_then(Value::as_str) == Some(attempt_id))
        .collect::<Vec<_>>();
    if fresh.is_empty() {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: "no candidate exists for the attempt after the generation-2 claim".into(),
            evidence,
        };
    }
    if fresh.len() != 1 {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: format!(
                "{} candidates exist for the attempt after the claim",
                fresh.len()
            ),
            evidence,
        };
    }
    let candidate = fresh[0];
    evidence["candidate"] = candidate.clone();
    for field in ["provider", "model", "provider_mode"] {
        let actual = observation
            .get(format!("gen2_{field}"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let expected = observation
            .get(format!("expected_{field}"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if actual.is_empty() || (!expected.is_empty() && actual != expected) {
            return Verdict {
                status: "NOT_TESTED".into(),
                reason: format!("gen2 session route {field}={actual:?} expected {expected:?}"),
                evidence,
            };
        }
    }
    let candidate_sha = observation
        .get("candidate_sha")
        .and_then(Value::as_str)
        .unwrap_or("");
    let candidate_tree = observation
        .get("candidate_tree")
        .and_then(Value::as_str)
        .unwrap_or("");
    let candidate_base = observation
        .get("candidate_base")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !is_git_sha(candidate_sha) || !is_git_sha(candidate_tree) || !is_git_sha(candidate_base) {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: "candidate sha/tree/base are not exact Git object ids".into(),
            evidence,
        };
    }
    let expected_base = observation
        .get("expected_base_commit")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !expected_base.is_empty() && candidate_base != expected_base {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: format!(
                "candidate base {candidate_base} differs from the frozen ActionSpec base {expected_base}"
            ),
            evidence,
        };
    }
    let candidate_id = observation
        .get("candidate_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if candidate_id.is_empty() || candidate.get("id").and_then(Value::as_str) != Some(candidate_id)
    {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: "the candidate detail is not the same post-claim candidate".into(),
            evidence,
        };
    }
    if observation.get("gate_candidate_id").and_then(Value::as_str) != Some(candidate_id) {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: "the gate does not reference the same candidate".into(),
            evidence,
        };
    }
    let expected_action = observation
        .get("expected_action")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !expected_action.is_empty()
        && observation.get("campaign_action").and_then(Value::as_str) != Some(expected_action)
    {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: "the campaign does not reference the expected action".into(),
            evidence,
        };
    }
    let campaign_detail_id = observation
        .get("campaign_detail_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !campaign_detail_id.is_empty() && campaign_detail_id != campaign_id {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: "the Campaign detail is not the expected Campaign".into(),
            evidence,
        };
    }
    if campaign_detail_id.is_empty() {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: "the Campaign detail has no id".into(),
            evidence,
        };
    }
    let campaign_status = observation
        .get("campaign_status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_uppercase();
    if matches!(
        campaign_status.as_str(),
        "FAILED" | "BLOCKED" | "CANCELLED" | "REJECTED" | "WITHDRAWN"
    ) {
        return Verdict {
            status: "FAIL".into(),
            reason: format!("Campaign status is {campaign_status}"),
            evidence,
        };
    }
    if !matches!(
        campaign_status.as_str(),
        "AUTHORIZED" | "RUNNING" | "COMPLETED"
    ) {
        return Verdict {
            status: "NOT_TESTED".into(),
            reason: format!("Campaign status is {campaign_status:?}"),
            evidence,
        };
    }
    let mut missing = Vec::new();
    if observation.get("gate_outcome").and_then(Value::as_str) != Some("ACCEPTED") {
        missing.push(format!(
            "quality gate={}",
            observation
                .get("gate_outcome")
                .and_then(Value::as_str)
                .unwrap_or("missing")
        ));
    }
    if observation.get("restart_required").and_then(Value::as_bool) == Some(true)
        && observation.get("restart_observed").and_then(Value::as_bool) != Some(true)
    {
        missing.push("required restart not observed".into());
    }
    if !missing.is_empty() {
        return Verdict {
            status: "OK_SCOPED".into(),
            reason: format!(
                "P1-P3 recovered and verified; not full acceptance: {}",
                missing.join("; ")
            ),
            evidence,
        };
    }
    Verdict {
        status: "ACCEPTED".into(),
        reason: "generation-1 verified, pending work completed and verified in generation 2, \
                 candidate after the claim, Gate/Campaign satisfied"
            .into(),
        evidence,
    }
}

pub fn authorization_problems(
    record: &Value,
    campaign_id: &str,
    provider: &str,
    model: &str,
    provider_mode: &str,
    allowed_paths: &[String],
) -> Vec<String> {
    let schema_version = record.get("schemaVersion").cloned().unwrap_or(Value::Null);
    let authorization_id = record
        .get("authorizationId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let row_campaign = record
        .get("campaignId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let risk_class = record
        .get("riskClass")
        .and_then(Value::as_str)
        .unwrap_or("");
    let execution_mode = record
        .get("executionMode")
        .and_then(Value::as_str)
        .unwrap_or("");
    let delegation_id = record
        .get("delegationId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let row_provider = record.get("provider").and_then(Value::as_str).unwrap_or("");
    let row_model = record.get("model").and_then(Value::as_str).unwrap_or("");
    let row_mode = record
        .get("providerMode")
        .and_then(Value::as_str)
        .unwrap_or("");
    let paths = record
        .get("authorizedPaths")
        .cloned()
        .unwrap_or(Value::Null);
    let policy = record.get("policy");
    let envelope = policy
        .and_then(|policy| policy.get("monetaryEnvelopeId"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut problems = Vec::new();
    if schema_version != json!(2) {
        problems.push(format!("schemaVersion={schema_version:?}"));
    }
    if authorization_id.is_empty() {
        problems.push("authorizationId missing".into());
    }
    if row_campaign != campaign_id {
        problems.push(format!("campaignId={row_campaign:?}"));
    }
    if risk_class != "R0" {
        problems.push(format!("riskClass={risk_class:?}"));
    }
    if execution_mode != "TRUSTED_LOCAL_PROVIDER" {
        problems.push(format!("executionMode={execution_mode:?}"));
    }
    if row_provider != provider || row_model != model || row_mode != provider_mode {
        problems.push(format!("route={row_provider}/{row_model}/{row_mode}"));
    }
    if delegation_id.is_empty() {
        problems.push("delegationId missing".into());
    }
    let paths_match = match &paths {
        Value::Array(items) => {
            let mut observed = items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>();
            let mut expected = allowed_paths.to_vec();
            observed.sort();
            expected.sort();
            observed == expected
        }
        _ => false,
    };
    if !paths_match {
        problems.push(format!("authorizedPaths={paths:?}"));
    }
    if !policy.is_some_and(Value::is_object) {
        problems.push("policy missing".into());
    }
    if envelope.is_empty() {
        problems.push("policy.monetaryEnvelopeId missing".into());
    }
    problems
}

fn plan_binding(entry: &Value, camel: &str, legacy: &str) -> String {
    if let Some(value) = entry.get(camel) {
        return value.as_str().unwrap_or_default().to_string();
    }
    entry
        .get(legacy)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub fn environment_binding_problems(
    spec: &Value,
    checks: &[Value],
    environment: &Value,
) -> Vec<String> {
    let spec_sha = environment
        .get("specSha256")
        .and_then(Value::as_str)
        .unwrap_or("");
    if spec_sha.is_empty() {
        return vec!["environment review has no frozen spec".into()];
    }
    let plan_id = environment
        .get("planId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut problems = Vec::new();
    if plan_binding(spec, "environmentPlanId", "environment_plan_id") != plan_id {
        problems.push("ActionSpec environmentPlanId".into());
    }
    if plan_binding(spec, "environmentSpecSha256", "environment_spec_sha256") != spec_sha {
        problems.push("ActionSpec environmentSpecSha256".into());
    }
    for check in checks {
        let id = check.get("id").and_then(Value::as_str).unwrap_or("");
        if plan_binding(check, "environmentPlanId", "environment_plan_id") != plan_id {
            problems.push(format!("check {id:?} environmentPlanId"));
        }
        if plan_binding(check, "environmentSpecSha256", "environment_spec_sha256") != spec_sha {
            problems.push(format!("check {id:?} environmentSpecSha256"));
        }
    }
    problems
}

pub fn contract_mismatch(approved_checks: &[Value]) -> String {
    let checks = check_commands();
    let by_id = approved_checks
        .iter()
        .filter_map(|check| {
            check
                .get("id")
                .and_then(Value::as_str)
                .map(|id| (id.to_string(), check))
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    for wanted in [STATUS, VERSION] {
        let Some(actual) = by_id.get(wanted) else {
            return format!("approved ActionSpec has no {wanted:?} check");
        };
        let command = actual
            .get("command")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        let expected = checks[wanted]["command"].clone();
        if command != expected {
            return format!(
                "approved {wanted:?} check command differs from the exact contract: {command:?}"
            );
        }
        if actual.get("expectExit").and_then(Value::as_i64) != Some(0) {
            return format!("approved {wanted:?} check expectExit is not 0");
        }
    }
    String::new()
}

pub fn run_plan() -> Value {
    plan_document()
}

pub fn run_classify(observation: &Value) -> Value {
    classify_recovery(observation).to_json()
}

pub fn run_validate_checks(checks: &Value) -> Result<Value> {
    let array = checks
        .as_array()
        .ok_or_else(|| "checks must be an array".to_string())?;
    let mismatch = contract_mismatch(array);
    Ok(json!({
        "status": if mismatch.is_empty() { "PASS" } else { "FAIL" },
        "mismatch": mismatch,
        "statusCommandSha256": command_sha256(
            check_commands()[STATUS]["command"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
                .as_slice()
        ),
        "versionCommandSha256": command_sha256(
            check_commands()[VERSION]["command"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
                .as_slice()
        ),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::path::Path;

    fn fixture(name: &str) -> Value {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../scripts/e2e/fixtures/parity")
            .join(name);
        super::super::common::read_json(&path).unwrap()
    }

    #[test]
    fn plan_matches_the_python_fixture() {
        assert_eq!(plan_document(), fixture("recovery-plan.json"));
    }

    #[test]
    fn classify_matches_python_verdicts_on_the_fixture_matrix() {
        let fixture = fixture("recovery-verdicts.json");
        for case in fixture["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let observed = classify_recovery(&case["observation"]);
            let expected = &case["expected"];
            assert_eq!(
                observed.status,
                expected["status"].as_str().unwrap(),
                "{name}: status"
            );
            assert_eq!(
                observed.reason,
                expected["reason"].as_str().unwrap(),
                "{name}: reason"
            );
        }
    }

    #[test]
    fn barrier_failures_are_exact_and_causal() {
        let snapshot = json!({
            "status_pass": true,
            "version_pass_absent": true,
            "attempt_status": "LEASED",
            "active_turns": 0,
            "gen1_quiescent": true,
            "tools_settled": true,
            "quiescence_backend_confirmed": true,
            "p2_check_absent": true,
            "p2_artifacts_absent": true,
            "candidate_count": 0,
            "lease_state": "LEASED",
            "runtime_health": "healthy",
            "supervisor_health": "healthy",
            "worker_health": "healthy",
        });
        assert!(barrier_failures(&snapshot).is_empty());
        let mut bad = snapshot;
        bad["attempt_status"] = json!("COMPLETED");
        bad["active_turns"] = json!(1);
        let failures = barrier_failures(&bad);
        assert!(failures.iter().any(|failure| failure.contains("COMPLETED")));
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("active_turns=1"))
        );
    }

    #[test]
    fn quiescence_requires_settled_tools_and_a_balanced_turn() {
        let sessions = vec![json!({"state": "ACTIVE", "turn_id": "turn-1"})];
        let settled = vec![json!({"call_id": "c1", "decision": "RESULT"})];
        let health = [
            ("runtime".to_string(), "healthy".to_string()),
            ("supervisor".to_string(), "healthy".to_string()),
        ]
        .into_iter()
        .collect::<BTreeMap<_, _>>();
        assert!(quiescence_confirmed(&sessions, &settled, 1, 1, &health));
        assert!(!quiescence_confirmed(&sessions, &settled, 2, 1, &health));
        let in_flight = vec![json!({"call_id": "c1", "decision": "ALLOW"})];
        assert!(!quiescence_confirmed(&sessions, &in_flight, 1, 1, &health));
    }

    #[test]
    fn late_effects_distinguish_generation_one_from_generation_two() {
        let gen1 = vec!["session-1".to_string()];
        let dangerous = vec![json!({
            "kind": "provider.tool_event",
            "subject_id": "session-1",
            "recorded_at": "2026-11-25T12:01:00Z",
            "detail": "RESULT",
        })];
        assert_eq!(
            classify_late_effects(
                &dangerous,
                "2026-11-25T12:00:00Z",
                "2026-11-25T12:00:30Z",
                &gen1
            )
            .0,
            "DANGEROUS"
        );
        let legitimate = vec![json!({
            "kind": "worker.claimed",
            "recorded_at": "2026-11-25T12:01:00Z",
        })];
        assert_eq!(
            classify_late_effects(
                &legitimate,
                "2026-11-25T12:00:00Z",
                "2026-11-25T12:00:30Z",
                &gen1
            )
            .0,
            "NONE"
        );
    }

    #[test]
    fn check_contract_is_exact() {
        let checks = vec![
            json!({"id": "status", "command": check_commands()["status"]["command"], "expectExit": 0}),
            json!({"id": "version", "command": check_commands()["version"]["command"], "expectExit": 0}),
        ];
        assert!(contract_mismatch(&checks).is_empty());
        let mut altered = checks;
        altered[0]["command"] = json!(["true"]);
        assert!(contract_mismatch(&altered).contains("status"));
    }

    #[test]
    fn authorization_and_environment_bindings_are_exact() {
        let record = json!({
            "schemaVersion": 2,
            "authorizationId": "a",
            "campaignId": "c",
            "riskClass": "R0",
            "executionMode": "TRUSTED_LOCAL_PROVIDER",
            "delegationId": "d",
            "provider": "opencode-go",
            "model": "deepseek-v4.1-flash",
            "providerMode": "subscription",
            "authorizedPaths": ["src"],
            "policy": {"monetaryEnvelopeId": "urn:factory:no-billable-inference"},
        });
        assert!(
            authorization_problems(
                &record,
                "c",
                "opencode-go",
                "deepseek-v4.1-flash",
                "subscription",
                &["src".to_string()]
            )
            .is_empty()
        );
        let environment = json!({"planId": "p", "specSha256": "s"});
        let spec = json!({"environmentPlanId": "p", "environmentSpecSha256": "s"});
        let checks =
            vec![json!({"id": "status", "environmentPlanId": "p", "environmentSpecSha256": "s"})];
        assert!(environment_binding_problems(&spec, &checks, &environment).is_empty());
    }

    #[test]
    fn confirmed_by_accepts_only_core_recorded_forms() {
        assert!(confirmed_by_matches("file", "file"));
        assert!(confirmed_by_matches("operator-token:file", "file"));
        assert!(confirmed_by_matches("device:abc:file", "file"));
        assert!(!confirmed_by_matches("device::file", "file"));
        assert!(!confirmed_by_matches("device:a:b:file", "file"));
        assert!(!confirmed_by_matches("file2", "file"));
    }
}
