//! Durable-row loader for the deterministic per-stage telemetry projection.
//!
//! The loader performs one bounded, read-only SQLite snapshot and maps existing
//! rows into [`crate::stage_telemetry::RawStage`] facts. Classification lives
//! in `stage_telemetry`; this module only reads and aggregates durable records.
//! It never writes, never calls a model and never invents a missing row.

use super::*;

use std::collections::BTreeMap;

use sqlx::row::Row;
use sqlx::transaction::Transaction;

use crate::stage_telemetry::{
    self, CampaignStageTelemetry, RawStage, Stage, StageExpectation, StageUsage, WaitTarget,
};

const MAX_RUNS: usize = 200;
const MAX_ATTEMPTS: usize = 400;
const MAX_CANDIDATES: usize = 400;
const MAX_RECEIPTS: usize = 1_000;
const MAX_MODEL_CALLS: usize = 1_000;
const MAX_PROVIDER_TURNS: usize = 2_000;
const MAX_SESSIONS: usize = 400;
const MAX_DELIVERY_ATTEMPTS: usize = 200;
const MAX_RUN_EVENTS: usize = 1_000;
const MAX_DETAIL_CHARS: usize = 500;

const DEFAULT_STAGE_TELEMETRY_WINDOW: usize = 500;

/// Runtime-configurable technical window for stage telemetry queries. The
/// default matches the historical bounded technical window; configured values
/// scale each per-table limit proportionally with a floor of one row.
#[derive(Debug, Clone, Copy)]
struct StageWindow {
    runs: usize,
    attempts: usize,
    candidates: usize,
    receipts: usize,
    model_calls: usize,
    provider_turns: usize,
    sessions: usize,
    delivery_attempts: usize,
    run_events: usize,
}

impl StageWindow {
    fn from_limit(limit: usize) -> Self {
        let limit = limit.clamp(1, crate::runtime_config::STORAGE_PAGE_SIZE_HARD_MAX);
        let scale = |base: usize| -> usize {
            if limit == DEFAULT_STAGE_TELEMETRY_WINDOW {
                base
            } else {
                base.saturating_mul(limit)
                    .saturating_div(DEFAULT_STAGE_TELEMETRY_WINDOW)
                    .max(1)
            }
        };
        Self {
            runs: scale(MAX_RUNS),
            attempts: scale(MAX_ATTEMPTS),
            candidates: scale(MAX_CANDIDATES),
            receipts: scale(MAX_RECEIPTS),
            model_calls: scale(MAX_MODEL_CALLS),
            provider_turns: scale(MAX_PROVIDER_TURNS),
            sessions: scale(MAX_SESSIONS),
            delivery_attempts: scale(MAX_DELIVERY_ATTEMPTS),
            run_events: scale(MAX_RUN_EVENTS),
        }
    }
}

#[derive(Debug, Clone)]
struct RunRow {
    id: String,
    status: String,
    created_at: String,
}

#[derive(Debug, Clone)]
struct AttemptRow {
    id: String,
    run_id: String,
    status: String,
    created_at: String,
}

#[derive(Debug, Clone)]
struct CandidateRow {
    id: String,
    attempt_id: String,
    created_at: String,
}

#[derive(Debug, Clone)]
struct ReceiptRow {
    receipt_id: String,
    candidate_id: String,
    role: String,
    result: String,
    mechanism: String,
    received_at: String,
    usage_known: bool,
    input_tokens: u64,
    output_tokens: u64,
    cost_micros: u64,
}

#[derive(Debug, Clone)]
struct GateRow {
    candidate_id: String,
    outcome: String,
    decided_at: String,
}

#[derive(Debug, Clone)]
struct ModelCallRow {
    purpose: String,
    state: String,
    usage_known: bool,
    input_tokens: u64,
    output_tokens: u64,
    cost_micros: u64,
}

#[derive(Debug, Clone)]
struct TurnRow {
    attempt_id: String,
    state: String,
    usage_known: bool,
    input_tokens: u64,
    output_tokens: u64,
    cost_micros: u64,
}

#[derive(Debug, Clone)]
struct SessionRow {
    attempt_id: String,
    state: String,
    error: String,
    cleanup_receipt: String,
    updated_at: String,
}

#[derive(Debug, Clone)]
struct DeliveryRow {
    attempt_id: String,
    candidate_id: String,
    state: String,
    blocker_detail: String,
    created_at: String,
    updated_at: String,
    merged_at: Option<String>,
}

impl Database {
    /// Load a bounded, consistent, read-only stage-telemetry projection for one
    /// Campaign. The same durable rows always produce the same result.
    pub async fn campaign_stage_telemetry(
        &self,
        campaign_id: &str,
    ) -> Result<CampaignStageTelemetry, Error> {
        crate::workflow::validate_identifier("campaign id", campaign_id)?;
        let storage = self.runtime_config().await?.storage;
        let window = StageWindow::from_limit(storage.stage_telemetry_limit());
        let mut transaction = self.pool.begin().await?;

        let campaign: Option<(String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT c.id,c.action_id,c.status,COALESCE(a.project_id,'')
                 FROM campaigns c LEFT JOIN actions a ON a.id=c.action_id
                 WHERE c.id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((campaign_id, action_id, campaign_status, project_id)) = campaign else {
            return Err(Error::NotFound);
        };
        let project_id = (!project_id.is_empty()).then_some(project_id);

        let intake: Option<(String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT id,lead_request_id,created_at,updated_at
                 FROM intake_requests WHERE campaign_id=?1
                 ORDER BY created_at DESC,id DESC LIMIT 1",
        )
        .bind(&campaign_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let request_id = intake.as_ref().map(|row| row.0.clone());

        let mut lead: Option<(String, String, Option<String>, String, String)> =
            sqlx::query_as::query_as(
                "SELECT id,state,failure_reason,created_at,updated_at
                 FROM lead_requests WHERE campaign_id=?1
                 ORDER BY created_at DESC,id DESC LIMIT 1",
            )
            .bind(&campaign_id)
            .fetch_optional(&mut *transaction)
            .await?;
        let lead_request_id = intake
            .as_ref()
            .map(|row| row.1.clone())
            .or_else(|| lead.as_ref().map(|row| row.0.clone()));
        if lead.is_none()
            && let Some(lead_id) = lead_request_id.as_deref()
        {
            lead = sqlx::query_as::query_as(
                "SELECT id,state,failure_reason,created_at,updated_at
                 FROM lead_requests WHERE id=?1",
            )
            .bind(lead_id)
            .fetch_optional(&mut *transaction)
            .await?;
        }

        let frozen_plan: Option<(String, String, String)> =
            if let Some(lead_id) = lead_request_id.as_deref() {
                sqlx::query_as::query_as(
                    "SELECT id,plan_hash,created_at FROM frozen_lead_plans
                 WHERE request_id=?1 LIMIT 1",
                )
                .bind(lead_id)
                .fetch_optional(&mut *transaction)
                .await?
            } else {
                None
            };

        let spec_json: Option<(String,)> =
            sqlx::query_as::query_as("SELECT spec_json FROM action_specs WHERE action_id=?1")
                .bind(&action_id)
                .fetch_optional(&mut *transaction)
                .await?;
        let spec_parse_failed = spec_json
            .as_ref()
            .is_some_and(|(json,)| serde_json::from_str::<ActionSpec>(json).is_err());
        let environment_required = spec_json
            .as_ref()
            .and_then(|(json,)| serde_json::from_str::<ActionSpec>(json).ok())
            .is_some_and(|spec| spec.environment_required);

        let environment_plan: Option<(String, String, String, i64, String, String)> =
            sqlx::query_as::query_as(
                "SELECT id,plan_id,plan_sha256,revision,status,created_at
                 FROM environment_plans
                 WHERE campaign_id=?1 OR (?2 <> '' AND request_id=?2)
                 ORDER BY revision DESC,created_at DESC,id DESC LIMIT 1",
            )
            .bind(&campaign_id)
            .bind(request_id.as_deref().unwrap_or(""))
            .fetch_optional(&mut *transaction)
            .await?;
        let campaign_environment: Option<(String, String, String)> = sqlx::query_as::query_as(
            "SELECT spec_id,spec_sha256,bound_at FROM campaign_environments
                 WHERE campaign_id=?1",
        )
        .bind(&campaign_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let environment_spec: Option<(String, String, String)> =
            if let Some((_, plan_sha, _, _, _, _)) = environment_plan.as_ref() {
                sqlx::query_as::query_as(
                    "SELECT id,status,frozen_at FROM environment_specs
                 WHERE plan_sha256=?1 ORDER BY frozen_at DESC,id DESC LIMIT 1",
                )
                .bind(plan_sha)
                .fetch_optional(&mut *transaction)
                .await?
            } else {
                None
            };
        let environment_build: Option<(String, String)> =
            if let Some((_, _, spec_sha)) = environment_spec.as_ref() {
                sqlx::query_as::query_as(
                    "SELECT status,created_at FROM environment_build_receipts
                 WHERE spec_sha256=?1 ORDER BY created_at DESC,id DESC LIMIT 1",
                )
                .bind(spec_sha)
                .fetch_optional(&mut *transaction)
                .await?
            } else {
                None
            };

        let authorization: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT authorization_id,created_at FROM campaign_authorizations
             WHERE campaign_id=?1",
        )
        .bind(&campaign_id)
        .fetch_optional(&mut *transaction)
        .await?;

        let runs = load_runs(&mut transaction, &campaign_id, window).await?;
        let attempts = load_attempts(&mut transaction, &campaign_id, window).await?;
        let candidates = load_candidates(&mut transaction, &campaign_id, window).await?;
        let receipts = load_receipts(&mut transaction, &campaign_id, window).await?;
        let gates = load_gates(&mut transaction, &campaign_id, window).await?;
        let gate_revisions = load_gate_revision_counts(&mut transaction, &campaign_id).await?;
        let model_calls = load_model_calls(&mut transaction, &campaign_id, window).await?;
        let turns = load_provider_turns(&mut transaction, &campaign_id, window).await?;
        let sessions = load_sessions(&mut transaction, &campaign_id, window).await?;
        let worker_receipts = load_worker_receipts(&mut transaction, &campaign_id, window).await?;
        let leases = load_leases(&mut transaction, &campaign_id, window).await?;
        let run_events = load_run_events(&mut transaction, &campaign_id, window).await?;
        let delivery_attempts = load_delivery(&mut transaction, &campaign_id, window).await?;
        let ledger_sequence: (i64,) =
            sqlx::query_as::query_as("SELECT COALESCE(MAX(sequence),0) FROM events")
                .fetch_one(&mut *transaction)
                .await?;
        let runs_truncated = runs.len() == window.runs;
        let attempts_truncated = attempts.len() == window.attempts;
        let candidates_truncated = candidates.len() == window.candidates;
        let receipts_truncated = receipts.len() == window.receipts;
        let model_calls_truncated = model_calls.len() == window.model_calls;
        let turns_truncated = turns.len() == window.provider_turns;
        let sessions_truncated = sessions.len() == window.sessions;
        let worker_receipts_truncated = worker_receipts.len() == window.receipts;
        let leases_truncated = leases.len() == window.attempts;
        let run_events_truncated = run_events.len() == window.run_events;
        let gates_truncated = gates.len() == window.candidates;
        let delivery_truncated = delivery_attempts.len() == window.delivery_attempts;
        let required_reviewers: Option<(i64,)> = sqlx::query_as::query_as(
            "SELECT reviewer_count FROM campaign_review_requirements WHERE campaign_id=?1",
        )
        .bind(&campaign_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let required_reviewers = required_reviewers
            .and_then(|(count,)| u32::try_from(count).ok())
            .unwrap_or(1)
            .max(1);

        let open_hold_count: (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM progress_holds
             WHERE campaign_id=?1 AND resolved_at IS NULL",
        )
        .bind(&campaign_id)
        .fetch_one(&mut *transaction)
        .await?;
        let open_hold_count = u32::try_from(open_hold_count.0).unwrap_or(u32::MAX);
        let holds: Vec<(String, String, String)> = sqlx::query_as::query_as(
            "SELECT work_item_id,state,created_at FROM progress_holds
             WHERE campaign_id=?1 AND resolved_at IS NULL
             ORDER BY created_at,hold_id LIMIT ?2",
        )
        .bind(&campaign_id)
        .bind(limit_i64(
            crate::stage_telemetry::MAX_EXPOSED_HOLDS.saturating_add(1),
        ))
        .fetch_all(&mut *transaction)
        .await?;
        let decision_rows: Vec<(String, i64)> = sqlx::query_as::query_as(
            "SELECT decision,COUNT(*) FROM progress_checkpoints
             WHERE campaign_id=?1 GROUP BY decision",
        )
        .bind(&campaign_id)
        .fetch_all(&mut *transaction)
        .await?;
        let decisions = decision_rows
            .into_iter()
            .map(|(decision, count)| (decision, u64::try_from(count).unwrap_or(u64::MAX)))
            .collect::<BTreeMap<_, _>>();
        let stagnant: (i64, Option<String>) = sqlx::query_as::query_as(
            "SELECT COUNT(*),MAX(created_at) FROM progress_checkpoints
             WHERE campaign_id=?1 AND classification='STAGNANT'",
        )
        .bind(&campaign_id)
        .fetch_one(&mut *transaction)
        .await?;
        let latest_checkpoint: (Option<String>,) = sqlx::query_as::query_as(
            "SELECT MAX(created_at) FROM progress_checkpoints WHERE campaign_id=?1",
        )
        .bind(&campaign_id)
        .fetch_one(&mut *transaction)
        .await?;
        let recovery = stage_telemetry::recovery_telemetry(
            open_hold_count,
            &holds,
            &decisions,
            u64::try_from(stagnant.0).unwrap_or(u64::MAX),
            latest_checkpoint.0,
        );

        transaction.commit().await?;

        let latest_run = runs.first();
        let latest_attempt = attempts.first();
        let latest_candidate = candidates.first();
        let latest_run_event = latest_run.and_then(|run| {
            run_events
                .iter()
                .find(|(subject_id, _, _, _)| subject_id == &run.id)
        });
        let latest_attempt_session = latest_attempt.and_then(|attempt| {
            sessions
                .iter()
                .find(|session| session.attempt_id == attempt.id)
        });
        let latest_attempt_receipt = latest_attempt.and_then(|attempt| {
            worker_receipts
                .iter()
                .find(|(attempt_id, _)| attempt_id == &attempt.id)
        });
        let latest_attempt_lease = latest_attempt.and_then(|attempt| {
            leases
                .iter()
                .find(|(attempt_id, _)| attempt_id == &attempt.id)
        });
        let latest_gate = latest_candidate
            .and_then(|candidate| gates.iter().find(|gate| gate.candidate_id == candidate.id));
        let latest_gate_revisions = latest_candidate
            .and_then(|candidate| gate_revisions.get(&candidate.id).copied())
            .unwrap_or(0);
        let latest_candidate_receipts = |role: &str| {
            latest_candidate
                .map(|candidate| {
                    receipts
                        .iter()
                        .filter(|receipt| {
                            receipt.candidate_id == candidate.id && receipt.role == role
                        })
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        let verifier_receipts = latest_candidate_receipts("verifier");
        let reviewer_receipts = latest_candidate_receipts("reviewer");
        let lead_model_calls = model_calls
            .iter()
            .filter(|call| !call.purpose.starts_with("agent:reviewer:"))
            .filter(|call| stage_telemetry::lead_purpose_stage(&call.purpose) == Stage::Lead)
            .cloned()
            .collect::<Vec<_>>();
        let environment_model_calls = model_calls
            .iter()
            .filter(|call| stage_telemetry::lead_purpose_stage(&call.purpose) == Stage::Environment)
            .cloned()
            .collect::<Vec<_>>();
        let reviewer_model_calls = model_calls
            .iter()
            .filter(|call| call.purpose.starts_with("agent:reviewer:"))
            .cloned()
            .collect::<Vec<_>>();

        let mut stages = Vec::with_capacity(Stage::ORDER.len());

        let mut request = RawStage::new(Stage::Request, StageExpectation::Required);
        if let Some((id, _, created_at, updated_at)) = intake.as_ref() {
            request.records = 1;
            request.record_id = Some(id.clone());
            request.source_status = Some("LINKED".into());
            request.started_at = Some(created_at.clone());
            request.finished_at = Some(updated_at.clone());
        }
        stages.push(request);

        let mut lead_stage = RawStage::new(
            Stage::Lead,
            if intake.is_none() && lead.is_none() {
                StageExpectation::NotRequired
            } else {
                StageExpectation::Required
            },
        );
        if let Some((id, state, failure_reason, created_at, updated_at)) = lead.as_ref() {
            lead_stage.records = 1;
            lead_stage.record_id = Some(id.clone());
            lead_stage.source_status = Some(state.clone());
            lead_stage.started_at = Some(created_at.clone());
            lead_stage.failure_detail = failure_reason.as_deref().and_then(bounded_redacted);
            lead_stage.finished_at = match state.as_str() {
                "FROZEN" | "READY" | "RUNNING" => frozen_plan
                    .as_ref()
                    .map(|plan| plan.2.clone())
                    .or_else(|| Some(updated_at.clone())),
                "BLOCKED" | "FAILED" => Some(updated_at.clone()),
                _ => None,
            };
            if frozen_plan.is_some() {
                lead_stage.timing_basis = crate::stage_telemetry::TimingBasis::Mixed;
            }
            lead_stage.wait = match state.as_str() {
                "SUBMITTED" | "PLANNED" => WaitTarget::Operator,
                "ASSESSING" => WaitTarget::Model,
                _ => WaitTarget::None,
            };
            lead_stage.waiting_since =
                (lead_stage.wait != WaitTarget::None).then(|| updated_at.clone());
        }
        apply_model_state(
            &mut lead_stage,
            &lead_model_calls,
            &["SUBMITTED", "ASSESSING"],
        );
        lead_stage.usage = if lead_stage.records == 0 {
            StageUsage::provider_free()
        } else {
            usage_from_models(&lead_model_calls, !model_calls_truncated)
        };
        lead_stage.truncated = model_calls_truncated;
        lead_stage.retries = count_saturating_minus_one(lead_model_calls.len());
        stages.push(lead_stage);

        let mut plan_stage = RawStage::new(
            Stage::Plan,
            if lead.is_some() {
                StageExpectation::Required
            } else {
                StageExpectation::NotRequired
            },
        );
        if let Some((id, _plan_hash, created_at)) = frozen_plan.as_ref() {
            plan_stage.records = 1;
            plan_stage.record_id = Some(id.clone());
            plan_stage.source_status = Some("FROZEN".into());
            plan_stage.finished_at = Some(created_at.clone());
        } else if lead.as_ref().is_some_and(|row| row.1 == "PLANNED") {
            plan_stage.records = 1;
            plan_stage.record_id = lead.as_ref().map(|row| row.0.clone());
            plan_stage.source_status = Some("PROPOSED".into());
            plan_stage.wait = WaitTarget::Operator;
            plan_stage.waiting_since = lead.as_ref().map(|row| row.4.clone());
        } else if lead
            .as_ref()
            .is_some_and(|row| matches!(row.1.as_str(), "FROZEN" | "READY" | "RUNNING"))
        {
            plan_stage.records = 1;
            plan_stage.contradiction = true;
        }
        stages.push(plan_stage);

        let mut environment = RawStage::new(
            Stage::Environment,
            if environment_required {
                StageExpectation::Required
            } else {
                StageExpectation::NotRequired
            },
        );
        environment.inconsistent = spec_parse_failed;
        if let Some((_, spec_id, bound_at)) = campaign_environment.as_ref() {
            environment.records = 1;
            environment.record_id = Some(spec_id.clone());
            environment.source_status = Some("BOUND".into());
            environment.started_at = environment_plan.as_ref().map(|row| row.5.clone());
            environment.finished_at = Some(bound_at.clone());
            environment.timing_basis = crate::stage_telemetry::TimingBasis::Mixed;
        } else if let Some((_, status, frozen_at)) = environment_spec.as_ref() {
            environment.records = 1;
            environment.record_id = environment_spec.as_ref().map(|row| row.0.clone());
            environment.source_status = Some(status.clone());
            environment.started_at = environment_plan.as_ref().map(|row| row.5.clone());
            environment.finished_at = Some(frozen_at.clone());
            environment.timing_basis = crate::stage_telemetry::TimingBasis::Mixed;
        } else if let Some((_, _, _, _, status, created_at)) = environment_plan.as_ref() {
            environment.records = 1;
            environment.record_id = environment_plan.as_ref().map(|row| row.0.clone());
            environment.source_status = Some(if status == "FROZEN" {
                "MISSING_SPEC".into()
            } else {
                status.clone()
            });
            environment.started_at = Some(created_at.clone());
            environment.wait = if matches!(
                status.as_str(),
                "DRAFT" | "CORE_VALIDATED" | "LEAD_APPROVED"
            ) {
                WaitTarget::Operator
            } else {
                WaitTarget::None
            };
            environment.waiting_since =
                (environment.wait != WaitTarget::None).then(|| created_at.clone());
        } else if spec_parse_failed {
            environment.records = 1;
            environment.source_status = Some("INVALID".into());
        } else if environment_required {
            environment.records = 1;
            environment.source_status = Some("MISSING".into());
        } else {
            environment.source_status = Some("NOT_REQUIRED".into());
        }
        if let Some((status, _created_at)) = environment_build.as_ref()
            && matches!(
                status.as_str(),
                "BUILDING" | "FAILED" | "SUCCEEDED" | "READY"
            )
            && environment.source_status.as_deref() != Some("BOUND")
        {
            environment.source_status = Some(match status.as_str() {
                "BUILDING" => "BUILDING".into(),
                "FAILED" => "BUILD_FAILED".into(),
                _ => "SUCCEEDED".into(),
            });
        }
        apply_model_state(
            &mut environment,
            &environment_model_calls,
            &["DRAFT", "CORE_VALIDATED", "LEAD_APPROVED", "BUILDING"],
        );
        environment.usage = if environment.records == 0 {
            StageUsage::provider_free()
        } else {
            usage_from_models(&environment_model_calls, !model_calls_truncated)
        };
        environment.retries = count_saturating_minus_one(environment_model_calls.len());
        environment.truncated = model_calls_truncated;
        stages.push(environment);

        let mut authorization_stage =
            RawStage::new(Stage::Authorization, StageExpectation::Required);
        if let Some((authorization_id, created_at)) = authorization.as_ref() {
            authorization_stage.records = 1;
            authorization_stage.record_id = Some(authorization_id.clone());
            authorization_stage.source_status = Some("AUTHORIZED".into());
            authorization_stage.finished_at = Some(created_at.clone());
        } else if matches!(
            campaign_status.as_str(),
            "AUTHORIZED" | "RUNNING" | "SUCCEEDED" | "ACCEPTED"
        ) {
            authorization_stage.records = 1;
            authorization_stage.contradiction = true;
        } else {
            authorization_stage.records = 1;
            authorization_stage.source_status = Some("MISSING".into());
        }
        stages.push(authorization_stage);

        let mut run_stage = RawStage::new(Stage::Run, StageExpectation::Required);
        if let Some(run) = latest_run {
            run_stage.records = u32::try_from(runs.len()).unwrap_or(u32::MAX);
            run_stage.retries = count_saturating_minus_one(runs.len());
            run_stage.truncated = runs_truncated || run_events_truncated;
            run_stage.record_id = Some(run.id.clone());
            run_stage.run_id = Some(run.id.clone());
            run_stage.source_status = Some(run.status.clone());
            run_stage.started_at = if runs_truncated {
                None
            } else {
                runs.iter().map(|run| run.created_at.clone()).min()
            };
            run_stage.failure_detail =
                latest_run_event.and_then(|(_, _, detail, _)| extract_reason(detail));
            let terminal_run_event = latest_run_event.filter(|(_, _, detail, _)| {
                run_event_status(detail).is_some_and(is_terminal_run_status)
            });
            run_stage.finished_at = if is_terminal_run_status(&run.status) {
                later_time(
                    terminal_run_event.map(|(_, _, _, recorded_at)| recorded_at.as_str()),
                    latest_gate.map(|gate| gate.decided_at.as_str()),
                )
            } else {
                None
            };
            run_stage.timing_basis = if run_stage.finished_at.is_some() {
                crate::stage_telemetry::TimingBasis::Mixed
            } else if run_stage.started_at.is_some() {
                crate::stage_telemetry::TimingBasis::Record
            } else {
                crate::stage_telemetry::TimingBasis::Unknown
            };
            run_stage.wait = run_wait(run, open_hold_count, latest_attempt_session);
            run_stage.waiting_since = match run_stage.wait {
                WaitTarget::Recovery => holds.first().map(|row| row.2.clone()),
                WaitTarget::Worker | WaitTarget::Lease => Some(run.created_at.clone()),
                WaitTarget::External => latest_attempt_session.map(|row| row.updated_at.clone()),
                _ => None,
            };
            if run_stage.wait == WaitTarget::External
                && let Some(status) = run_stage.source_status.take()
            {
                run_stage.source_status = Some(format!("{status}_EXTERNAL"));
            }
        } else {
            run_stage.records = 0;
            run_stage.wait = if open_hold_count > 0 {
                WaitTarget::Recovery
            } else {
                WaitTarget::None
            };
            run_stage.waiting_since = match run_stage.wait {
                WaitTarget::Recovery => holds.first().map(|row| row.2.clone()),
                _ => None,
            };
        }
        stages.push(run_stage);

        let mut attempt_stage = RawStage::new(Stage::Attempt, StageExpectation::Required);
        if let Some(attempt) = latest_attempt {
            attempt_stage.records = u32::try_from(attempts.len()).unwrap_or(u32::MAX);
            attempt_stage.retries = count_saturating_minus_one(attempts.len());
            attempt_stage.truncated = attempts_truncated
                || turns_truncated
                || sessions_truncated
                || worker_receipts_truncated
                || leases_truncated;
            attempt_stage.record_id = Some(attempt.id.clone());
            attempt_stage.attempt_id = Some(attempt.id.clone());
            attempt_stage.run_id = Some(attempt.run_id.clone());
            attempt_stage.source_status = Some(attempt.status.clone());
            attempt_stage.started_at = if attempts_truncated {
                None
            } else {
                attempts
                    .iter()
                    .map(|attempt| attempt.created_at.clone())
                    .min()
            };
            attempt_stage.failure_detail = latest_attempt_session
                .and_then(|session| bounded_redacted(&session.error))
                .or_else(|| latest_run_event.and_then(|(_, _, detail, _)| extract_reason(detail)));
            let attempt_finish = later_time(
                latest_candidate.map(|candidate| candidate.created_at.as_str()),
                latest_attempt_receipt.map(|(_, recorded_at)| recorded_at.as_str()),
            );
            attempt_stage.finished_at = attempt_finish.or_else(|| {
                latest_attempt_session
                    .filter(|session| {
                        matches!(
                            session.state.as_str(),
                            "COMPLETED" | "FAILED" | "CANCELLED" | "CLEANED" | "ORPHANED"
                        )
                    })
                    .map(|session| session.updated_at.clone())
            });
            if attempt_stage.finished_at.is_some() {
                attempt_stage.timing_basis = crate::stage_telemetry::TimingBasis::Mixed;
            }
            attempt_stage.wait = attempt_wait(
                attempt,
                open_hold_count,
                latest_attempt_session,
                latest_attempt_lease,
            );
            attempt_stage.waiting_since = match attempt_stage.wait {
                WaitTarget::Recovery => holds.first().map(|row| row.2.clone()),
                WaitTarget::Worker | WaitTarget::Lease => Some(attempt.created_at.clone()),
                WaitTarget::External => latest_attempt_session.map(|row| row.updated_at.clone()),
                _ => None,
            };
            if attempt_stage.wait == WaitTarget::External
                && let Some(status) = attempt_stage.source_status.take()
            {
                attempt_stage.source_status = Some(format!("{status}_EXTERNAL"));
            }
            let attempt_turns = turns
                .iter()
                .filter(|turn| turn.attempt_id == attempt.id)
                .cloned()
                .collect::<Vec<_>>();
            attempt_stage.usage = if attempt_turns.is_empty()
                && sessions
                    .iter()
                    .any(|session| session.attempt_id == attempt.id)
            {
                let mut usage = StageUsage::observed(false);
                usage.recompute_coverage();
                usage
            } else {
                usage_from_turns(&attempt_turns, !turns_truncated)
            };
            attempt_stage.cleanup = cleanup_state(latest_attempt_session);
        } else {
            attempt_stage.records = 0;
            attempt_stage.contradiction =
                latest_run.is_some_and(|run| matches!(run.status.as_str(), "RUNNING" | "LEASED"));
            attempt_stage.wait = if open_hold_count > 0 {
                WaitTarget::Recovery
            } else if latest_run.is_some_and(|run| run.status == "QUEUED") {
                WaitTarget::Worker
            } else {
                WaitTarget::None
            };
            attempt_stage.waiting_since = match attempt_stage.wait {
                WaitTarget::Recovery => holds.first().map(|row| row.2.clone()),
                _ => None,
            };
        }
        stages.push(attempt_stage);

        let mut candidate_stage = RawStage::new(Stage::Candidate, StageExpectation::Required);
        if let Some(candidate) = latest_candidate {
            candidate_stage.records = u32::try_from(candidates.len()).unwrap_or(u32::MAX);
            candidate_stage.retries = count_saturating_minus_one(candidates.len());
            candidate_stage.truncated = candidates_truncated;
            candidate_stage.record_id = Some(candidate.id.clone());
            candidate_stage.candidate_id = Some(candidate.id.clone());
            candidate_stage.attempt_id = Some(candidate.attempt_id.clone());
            candidate_stage.source_status = Some("RECORDED".into());
            candidate_stage.started_at = Some(candidate.created_at.clone());
            candidate_stage.finished_at = Some(candidate.created_at.clone());
        } else if latest_attempt.is_some_and(|attempt| {
            matches!(
                attempt.status.as_str(),
                "CANDIDATE_READY" | "COMPLETED" | "SUCCEEDED"
            )
        }) {
            candidate_stage.records = 1;
            candidate_stage.contradiction = true;
        }
        stages.push(candidate_stage);

        let mut verifier_stage = RawStage::new(Stage::Verifier, StageExpectation::Required);
        if latest_candidate.is_some() {
            verifier_stage.expected_records = Some(1);
            if verifier_receipts.is_empty() {
                verifier_stage.records = 1;
                verifier_stage.source_status = Some("MISSING".into());
                verifier_stage.candidate_id = latest_candidate.map(|row| row.id.clone());
            } else {
                verifier_stage.records = u32::try_from(verifier_receipts.len()).unwrap_or(u32::MAX);
                verifier_stage.record_id = verifier_receipts
                    .first()
                    .map(|receipt| receipt.receipt_id.clone());
                verifier_stage.candidate_id = latest_candidate.map(|row| row.id.clone());
                verifier_stage.source_status = Some(aggregate_receipt_result(&verifier_receipts));
                if receipts_truncated {
                    verifier_stage.started_at = None;
                    verifier_stage.finished_at = None;
                } else {
                    verifier_stage.started_at = verifier_receipts
                        .iter()
                        .map(|receipt| receipt.received_at.clone())
                        .min();
                    verifier_stage.finished_at = verifier_receipts
                        .iter()
                        .map(|receipt| receipt.received_at.clone())
                        .max();
                }
            }
        }
        verifier_stage.truncated = latest_candidate.is_some() && receipts_truncated;
        stages.push(verifier_stage);

        let mut reviewer_stage = RawStage::new(Stage::Reviewer, StageExpectation::Required);
        if latest_candidate.is_some() {
            reviewer_stage.expected_records = Some(required_reviewers);
            reviewer_stage.candidate_id = latest_candidate.map(|row| row.id.clone());
            if reviewer_receipts.is_empty() {
                reviewer_stage.records = 1;
                reviewer_stage.source_status = Some("MISSING".into());
            } else {
                reviewer_stage.records = u32::try_from(reviewer_receipts.len()).unwrap_or(u32::MAX);
                reviewer_stage.record_id = reviewer_receipts
                    .first()
                    .map(|receipt| receipt.receipt_id.clone());
                reviewer_stage.source_status = Some(aggregate_reviewer_result(
                    &reviewer_receipts,
                    required_reviewers,
                ));
                if receipts_truncated {
                    reviewer_stage.started_at = None;
                    reviewer_stage.finished_at = None;
                } else {
                    reviewer_stage.started_at = reviewer_receipts
                        .iter()
                        .map(|receipt| receipt.received_at.clone())
                        .min();
                    reviewer_stage.finished_at = reviewer_receipts
                        .iter()
                        .map(|receipt| receipt.received_at.clone())
                        .max();
                }
            }
            reviewer_stage.wait = if matches!(
                reviewer_stage.source_status.as_deref(),
                Some("MISSING" | "PARTIAL" | "MODEL_RUNNING")
            ) {
                WaitTarget::Model
            } else {
                WaitTarget::None
            };
            reviewer_stage.waiting_since = reviewer_stage.finished_at.clone();
            apply_model_state(
                &mut reviewer_stage,
                &reviewer_model_calls,
                &["MISSING", "PARTIAL"],
            );
            reviewer_stage.usage = if reviewer_model_calls.is_empty() {
                usage_from_receipts(&reviewer_receipts, !receipts_truncated)
            } else {
                usage_from_models(&reviewer_model_calls, !model_calls_truncated)
            };
            // Independent reviewers are required cardinality, not retries.
            reviewer_stage.retries = 0;
        }
        reviewer_stage.truncated =
            latest_candidate.is_some() && (receipts_truncated || model_calls_truncated);
        stages.push(reviewer_stage);

        let mut gate_stage = RawStage::new(Stage::Gate, StageExpectation::Required);
        if latest_candidate.is_some() {
            gate_stage.expected_records = Some(1);
            gate_stage.candidate_id = latest_candidate.map(|row| row.id.clone());
            if let Some(gate) = latest_gate {
                gate_stage.records = 1;
                gate_stage.record_id = Some(gate.candidate_id.clone());
                gate_stage.source_status = Some(gate.outcome.clone());
                gate_stage.finished_at = Some(gate.decided_at.clone());
                gate_stage.accepted = gate.outcome == "ACCEPTED";
            } else {
                gate_stage.records = 1;
                gate_stage.source_status = Some("MISSING".into());
            }
            gate_stage.retries = latest_gate_revisions.saturating_sub(1);
            gate_stage.truncated = candidates_truncated || gates_truncated;
        }
        stages.push(gate_stage);

        let mut delivery_stage = RawStage::new(Stage::Delivery, StageExpectation::Required);
        if let Some(delivery_row) = delivery_attempts.first() {
            delivery_stage.records = u32::try_from(delivery_attempts.len()).unwrap_or(u32::MAX);
            delivery_stage.truncated = delivery_truncated;
            delivery_stage.retries = count_saturating_minus_one(delivery_attempts.len());
            delivery_stage.record_id = Some(delivery_row.attempt_id.clone());
            delivery_stage.candidate_id = Some(delivery_row.candidate_id.clone());
            delivery_stage.source_status = Some(delivery_row.state.clone());
            delivery_stage.started_at = Some(delivery_row.created_at.clone());
            delivery_stage.finished_at = delivery_row.merged_at.clone().or_else(|| {
                terminal_delivery(&delivery_row.state).then(|| delivery_row.updated_at.clone())
            });
            delivery_stage.failure_detail = bounded_redacted(&delivery_row.blocker_detail);
            delivery_stage.wait = match delivery_row.state.as_str() {
                "PENDING" | "AUTHORIZED" => WaitTarget::Operator,
                _ => WaitTarget::None,
            };
            delivery_stage.waiting_since =
                (delivery_stage.wait != WaitTarget::None).then(|| delivery_row.updated_at.clone());
        }
        stages.push(delivery_stage);

        let truncated = stages.iter().any(|stage| stage.truncated);
        let mut view = stage_telemetry::project(
            campaign_id,
            action_id,
            project_id,
            request_id,
            campaign_status,
            stages,
            recovery,
        );
        view.truncated |= truncated;
        view.ledger_sequence = ledger_sequence.0;
        Ok(view)
    }
}

fn limit_i64(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}

fn count_saturating_minus_one(count: usize) -> u32 {
    u32::try_from(count.saturating_sub(1)).unwrap_or(u32::MAX)
}

fn bounded_redacted(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let redacted = crate::telemetry::redact(value);
    Some(redacted.chars().take(MAX_DETAIL_CHARS).collect())
}

fn extract_reason(detail: &str) -> Option<String> {
    let (_, reason) = detail.split_once("reason=")?;
    bounded_redacted(reason)
}

/// Legacy durable run-status detail is `status=<TOKEN> ...`. A JSON detail is
/// not a terminal transition for this projection.
fn run_event_status(detail: &str) -> Option<&str> {
    detail
        .trim()
        .strip_prefix("status=")?
        .split_whitespace()
        .next()
}

fn is_terminal_run_status(status: &str) -> bool {
    matches!(
        status,
        "SUCCEEDED"
            | "ACCEPTED"
            | "FAILED"
            | "CANCELLED"
            | "BLOCKED"
            | "REJECTED"
            | "REPAIR_REQUIRED"
    )
}

fn later_time(first: Option<&str>, second: Option<&str>) -> Option<String> {
    match (first, second) {
        (Some(first), Some(second)) => {
            match (
                chrono::DateTime::parse_from_rfc3339(first),
                chrono::DateTime::parse_from_rfc3339(second),
            ) {
                (Ok(first), Ok(second)) => {
                    Some(if first >= second { first } else { second }.to_rfc3339())
                }
                _ => Some(first.to_owned()),
            }
        }
        (Some(first), None) => Some(first.to_owned()),
        (None, Some(second)) => Some(second.to_owned()),
        (None, None) => None,
    }
}

fn run_wait(run: &RunRow, open_holds: u32, session: Option<&SessionRow>) -> WaitTarget {
    if open_holds > 0 && matches!(run.status.as_str(), "QUEUED" | "REPAIR_REQUIRED") {
        return WaitTarget::Recovery;
    }
    if session.is_some_and(external_session) {
        return WaitTarget::External;
    }
    match run.status.as_str() {
        "QUEUED" => WaitTarget::Worker,
        _ => WaitTarget::None,
    }
}

fn attempt_wait(
    attempt: &AttemptRow,
    open_holds: u32,
    session: Option<&SessionRow>,
    lease: Option<&(String, i64)>,
) -> WaitTarget {
    if open_holds > 0 && matches!(attempt.status.as_str(), "QUEUED" | "BLOCKED") {
        return WaitTarget::Recovery;
    }
    if session.is_some_and(external_session) {
        return WaitTarget::External;
    }
    match attempt.status.as_str() {
        "QUEUED" if lease.is_some() => WaitTarget::Lease,
        "QUEUED" => WaitTarget::Worker,
        _ => WaitTarget::None,
    }
}

fn external_session(session: &SessionRow) -> bool {
    matches!(session.state.as_str(), "CANCEL_REQUESTED" | "ORPHANED")
}

fn cleanup_state(session: Option<&SessionRow>) -> crate::stage_telemetry::CleanupState {
    use crate::stage_telemetry::CleanupState;
    let Some(session) = session else {
        return CleanupState::NotApplicable;
    };
    if !session.cleanup_receipt.trim().is_empty() {
        return CleanupState::Confirmed;
    }
    match session.state.as_str() {
        "CLEANED" | "CANCELLED" | "FAILED" | "ORPHANED" => CleanupState::Unconfirmed,
        "CANCEL_REQUESTED" => CleanupState::Pending,
        _ => CleanupState::NotApplicable,
    }
}

fn terminal_delivery(state: &str) -> bool {
    matches!(state, "MERGED" | "BLOCKED" | "NEEDS_ATTENTION" | "REVERTED")
}

fn apply_model_state(stage: &mut RawStage, calls: &[ModelCallRow], running_states: &[&str]) {
    if calls
        .iter()
        .any(|call| matches!(call.state.as_str(), "AMBIGUOUS" | "UNKNOWN"))
    {
        stage.source_status = Some("MODEL_UNKNOWN".into());
        stage.wait = WaitTarget::Operator;
        return;
    }
    if calls.iter().any(|call| call.state == "RESERVED")
        && stage
            .source_status
            .as_deref()
            .is_some_and(|status| running_states.contains(&status))
    {
        stage.source_status = Some("MODEL_RUNNING".into());
        stage.wait = WaitTarget::Model;
    }
}

fn aggregate_receipt_result(receipts: &[ReceiptRow]) -> String {
    if receipts.iter().any(|receipt| receipt.result == "FAIL") {
        return "FAIL".into();
    }
    if receipts
        .iter()
        .any(|receipt| receipt.result == "CHANGES_REQUESTED")
    {
        return "CHANGES_REQUESTED".into();
    }
    if receipts
        .iter()
        .any(|receipt| receipt.result == "NOT_TESTED")
    {
        return "NOT_TESTED".into();
    }
    if receipts.iter().all(|receipt| receipt.result == "PASS") {
        return "PASS".into();
    }
    "UNKNOWN".into()
}

fn aggregate_reviewer_result(receipts: &[ReceiptRow], required: u32) -> String {
    if receipts.iter().any(|receipt| receipt.result == "FAIL") {
        return "FAIL".into();
    }
    if receipts
        .iter()
        .any(|receipt| receipt.result == "CHANGES_REQUESTED")
    {
        return "CHANGES_REQUESTED".into();
    }
    if receipts
        .iter()
        .any(|receipt| receipt.result == "NOT_TESTED")
    {
        return "NOT_TESTED".into();
    }
    if u32::try_from(receipts.len()).unwrap_or(u32::MAX) < required {
        return "PARTIAL".into();
    }
    if receipts.iter().all(|receipt| receipt.result == "PASS") {
        return "PASS".into();
    }
    "UNKNOWN".into()
}

fn usage_from_models(calls: &[ModelCallRow], complete: bool) -> StageUsage {
    let mut usage = StageUsage::observed(complete);
    for call in calls {
        usage.calls = usage.calls.saturating_add(1);
        match call.state.as_str() {
            "SETTLED" if call.usage_known => {
                usage.measured_calls = usage.measured_calls.saturating_add(1);
                usage.input_tokens = usage.input_tokens.saturating_add(call.input_tokens);
                usage.output_tokens = usage.output_tokens.saturating_add(call.output_tokens);
                usage.cost_micros = usage.cost_micros.saturating_add(call.cost_micros);
            }
            "RESERVED" => usage.pending_calls = usage.pending_calls.saturating_add(1),
            "RELEASED" => usage.released_calls = usage.released_calls.saturating_add(1),
            _ => usage.unknown_calls = usage.unknown_calls.saturating_add(1),
        }
    }
    usage.recompute_coverage();
    usage
}

fn usage_from_turns(turns: &[TurnRow], complete: bool) -> StageUsage {
    let mut usage = StageUsage::observed(complete);
    for turn in turns {
        usage.calls = usage.calls.saturating_add(1);
        match turn.state.as_str() {
            "SETTLED" if turn.usage_known => {
                usage.measured_calls = usage.measured_calls.saturating_add(1);
                usage.input_tokens = usage.input_tokens.saturating_add(turn.input_tokens);
                usage.output_tokens = usage.output_tokens.saturating_add(turn.output_tokens);
                usage.cost_micros = usage.cost_micros.saturating_add(turn.cost_micros);
            }
            "RESERVED" => usage.pending_calls = usage.pending_calls.saturating_add(1),
            "RELEASED" => usage.released_calls = usage.released_calls.saturating_add(1),
            _ => usage.unknown_calls = usage.unknown_calls.saturating_add(1),
        }
    }
    usage.recompute_coverage();
    usage
}

fn usage_from_receipts(receipts: &[ReceiptRow], complete: bool) -> StageUsage {
    let has_attributed = receipts
        .iter()
        .any(|receipt| receipt.mechanism != "DETERMINISTIC");
    let mut usage = if has_attributed {
        StageUsage::observed(complete)
    } else {
        StageUsage::provider_free()
    };
    for receipt in receipts
        .iter()
        .filter(|receipt| receipt.mechanism != "DETERMINISTIC")
    {
        usage.calls = usage.calls.saturating_add(1);
        if receipt.usage_known {
            usage.measured_calls = usage.measured_calls.saturating_add(1);
            usage.input_tokens = usage.input_tokens.saturating_add(receipt.input_tokens);
            usage.output_tokens = usage.output_tokens.saturating_add(receipt.output_tokens);
            usage.cost_micros = usage.cost_micros.saturating_add(receipt.cost_micros);
        } else {
            usage.unknown_calls = usage.unknown_calls.saturating_add(1);
        }
    }
    usage.recompute_coverage();
    usage
}

async fn load_runs(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
    window: StageWindow,
) -> Result<Vec<RunRow>, Error> {
    let rows = sqlx::query::query(
        "SELECT id,status,created_at FROM runs WHERE campaign_id=?1
         ORDER BY created_at DESC,id DESC LIMIT ?2",
    )
    .bind(campaign_id)
    .bind(limit_i64(window.runs))
    .fetch_all(&mut **transaction)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(RunRow {
                id: row.try_get("id")?,
                status: row.try_get("status")?,
                created_at: row.try_get("created_at")?,
            })
        })
        .collect()
}

async fn load_attempts(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
    window: StageWindow,
) -> Result<Vec<AttemptRow>, Error> {
    let rows = sqlx::query::query(
        "SELECT a.id,a.run_id,a.status,a.created_at
         FROM attempts a JOIN runs r ON r.id=a.run_id
         WHERE r.campaign_id=?1 ORDER BY a.created_at DESC,a.id DESC LIMIT ?2",
    )
    .bind(campaign_id)
    .bind(limit_i64(window.attempts))
    .fetch_all(&mut **transaction)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(AttemptRow {
                id: row.try_get("id")?,
                run_id: row.try_get("run_id")?,
                status: row.try_get("status")?,
                created_at: row.try_get("created_at")?,
            })
        })
        .collect()
}

async fn load_candidates(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
    window: StageWindow,
) -> Result<Vec<CandidateRow>, Error> {
    let rows = sqlx::query::query(
        "SELECT cd.id,cd.attempt_id,cd.created_at
         FROM candidates cd JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         WHERE r.campaign_id=?1 ORDER BY cd.created_at DESC,cd.id DESC LIMIT ?2",
    )
    .bind(campaign_id)
    .bind(limit_i64(window.candidates))
    .fetch_all(&mut **transaction)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(CandidateRow {
                id: row.try_get("id")?,
                attempt_id: row.try_get("attempt_id")?,
                created_at: row.try_get("created_at")?,
            })
        })
        .collect()
}

async fn load_receipts(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
    window: StageWindow,
) -> Result<Vec<ReceiptRow>, Error> {
    let rows = sqlx::query::query(
        "SELECT q.receipt_id,q.candidate_id,q.role,q.result,q.mechanism,q.received_at,
                q.usage_known,q.input_tokens,q.output_tokens,q.cost_micros
         FROM quality_receipts q JOIN candidates cd ON cd.id=q.candidate_id
         JOIN attempts a ON a.id=cd.attempt_id JOIN runs r ON r.id=a.run_id
         WHERE r.campaign_id=?1 ORDER BY q.received_at DESC,q.receipt_id DESC LIMIT ?2",
    )
    .bind(campaign_id)
    .bind(limit_i64(window.receipts))
    .fetch_all(&mut **transaction)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(ReceiptRow {
                receipt_id: row.try_get("receipt_id")?,
                candidate_id: row.try_get("candidate_id")?,
                role: row.try_get("role")?,
                result: row.try_get("result")?,
                mechanism: row.try_get("mechanism")?,
                received_at: row.try_get("received_at")?,
                usage_known: row.try_get::<i64, _>("usage_known")? != 0,
                input_tokens: u64::try_from(row.try_get::<i64, _>("input_tokens")?)
                    .map_err(|_| Error::Validation("receipt input tokens".into()))?,
                output_tokens: u64::try_from(row.try_get::<i64, _>("output_tokens")?)
                    .map_err(|_| Error::Validation("receipt output tokens".into()))?,
                cost_micros: u64::try_from(row.try_get::<i64, _>("cost_micros")?)
                    .map_err(|_| Error::Validation("receipt cost".into()))?,
            })
        })
        .collect()
}

async fn load_gates(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
    window: StageWindow,
) -> Result<Vec<GateRow>, Error> {
    let rows = sqlx::query::query(
        "SELECT g.candidate_id,g.outcome,g.decided_at
         FROM gate_decisions_current g JOIN candidates cd ON cd.id=g.candidate_id
         JOIN attempts a ON a.id=cd.attempt_id JOIN runs r ON r.id=a.run_id
         WHERE r.campaign_id=?1 ORDER BY g.decided_at DESC,g.candidate_id DESC LIMIT ?2",
    )
    .bind(campaign_id)
    .bind(limit_i64(window.candidates))
    .fetch_all(&mut **transaction)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(GateRow {
                candidate_id: row.try_get("candidate_id")?,
                outcome: row.try_get("outcome")?,
                decided_at: row.try_get("decided_at")?,
            })
        })
        .collect()
}

async fn load_gate_revision_counts(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
) -> Result<BTreeMap<String, u32>, Error> {
    let rows = sqlx::query::query(
        "SELECT g.candidate_id,COUNT(*) AS revisions
         FROM gate_decision_revisions g JOIN candidates cd ON cd.id=g.candidate_id
         JOIN attempts a ON a.id=cd.attempt_id JOIN runs r ON r.id=a.run_id
         WHERE r.campaign_id=?1 GROUP BY g.candidate_id",
    )
    .bind(campaign_id)
    .fetch_all(&mut **transaction)
    .await?;
    let mut counts = BTreeMap::new();
    for row in rows {
        let candidate_id: String = row.try_get("candidate_id")?;
        let revisions: i64 = row.try_get("revisions")?;
        counts.insert(candidate_id, u32::try_from(revisions).unwrap_or(u32::MAX));
    }
    Ok(counts)
}

async fn load_model_calls(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
    window: StageWindow,
) -> Result<Vec<ModelCallRow>, Error> {
    let rows = sqlx::query::query(
        "SELECT m.purpose,m.state,m.usage_known,m.input_tokens,m.output_tokens,m.cost_micros
         FROM model_call_reservations m
         LEFT JOIN lead_requests lr ON lr.id=m.objective_id AND m.role='LEAD'
         LEFT JOIN runs agent_run ON agent_run.campaign_id=m.objective_id AND m.role='AGENT'
         WHERE (m.role='LEAD' AND lr.campaign_id=?1)
            OR (m.role='AGENT' AND m.purpose LIKE 'agent:reviewer:%'
                AND agent_run.campaign_id=?1)
         ORDER BY m.created_at DESC,m.reservation_id DESC LIMIT ?2",
    )
    .bind(campaign_id)
    .bind(limit_i64(window.model_calls))
    .fetch_all(&mut **transaction)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(ModelCallRow {
                purpose: row.try_get("purpose")?,
                state: row.try_get("state")?,
                usage_known: row.try_get::<i64, _>("usage_known")? != 0,
                input_tokens: u64::try_from(row.try_get::<i64, _>("input_tokens")?)
                    .map_err(|_| Error::Validation("model call input tokens".into()))?,
                output_tokens: u64::try_from(row.try_get::<i64, _>("output_tokens")?)
                    .map_err(|_| Error::Validation("model call output tokens".into()))?,
                cost_micros: u64::try_from(row.try_get::<i64, _>("cost_micros")?)
                    .map_err(|_| Error::Validation("model call cost".into()))?,
            })
        })
        .collect()
}

async fn load_provider_turns(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
    window: StageWindow,
) -> Result<Vec<TurnRow>, Error> {
    let rows = sqlx::query::query(
        "SELECT p.attempt_id,p.state,p.usage_known,p.input_tokens,p.output_tokens,p.cost_micros
         FROM provider_turn_reservations p JOIN attempts a ON a.id=p.attempt_id
         JOIN runs r ON r.id=a.run_id WHERE r.campaign_id=?1
         ORDER BY p.created_at DESC,p.reservation_id DESC LIMIT ?2",
    )
    .bind(campaign_id)
    .bind(limit_i64(window.provider_turns))
    .fetch_all(&mut **transaction)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(TurnRow {
                attempt_id: row.try_get("attempt_id")?,
                state: row.try_get("state")?,
                usage_known: row.try_get::<i64, _>("usage_known")? != 0,
                input_tokens: u64::try_from(row.try_get::<i64, _>("input_tokens")?)
                    .map_err(|_| Error::Validation("provider turn input tokens".into()))?,
                output_tokens: u64::try_from(row.try_get::<i64, _>("output_tokens")?)
                    .map_err(|_| Error::Validation("provider turn output tokens".into()))?,
                cost_micros: u64::try_from(row.try_get::<i64, _>("cost_micros")?)
                    .map_err(|_| Error::Validation("provider turn cost".into()))?,
            })
        })
        .collect()
}

async fn load_sessions(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
    window: StageWindow,
) -> Result<Vec<SessionRow>, Error> {
    let rows = sqlx::query::query(
        "SELECT s.attempt_id,s.state,COALESCE(s.error,'') AS error,
                COALESCE(s.cleanup_receipt,'') AS cleanup_receipt,s.updated_at
         FROM provider_sessions s JOIN attempts a ON a.id=s.attempt_id
         JOIN runs r ON r.id=a.run_id WHERE r.campaign_id=?1
         ORDER BY s.updated_at DESC,s.session_record_id DESC LIMIT ?2",
    )
    .bind(campaign_id)
    .bind(limit_i64(window.sessions))
    .fetch_all(&mut **transaction)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(SessionRow {
                attempt_id: row.try_get("attempt_id")?,
                state: row.try_get("state")?,
                error: row.try_get("error")?,
                cleanup_receipt: row.try_get("cleanup_receipt")?,
                updated_at: row.try_get("updated_at")?,
            })
        })
        .collect()
}

async fn load_worker_receipts(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
    window: StageWindow,
) -> Result<Vec<(String, String)>, Error> {
    let rows = sqlx::query::query(
        "SELECT w.attempt_id,w.recorded_at FROM worker_receipts w
         JOIN attempts a ON a.id=w.attempt_id JOIN runs r ON r.id=a.run_id
         WHERE r.campaign_id=?1 ORDER BY w.recorded_at DESC,w.receipt_id DESC LIMIT ?2",
    )
    .bind(campaign_id)
    .bind(limit_i64(window.receipts))
    .fetch_all(&mut **transaction)
    .await?;
    rows.iter()
        .map(|row| Ok((row.try_get("attempt_id")?, row.try_get("recorded_at")?)))
        .collect()
}

async fn load_leases(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
    _window: StageWindow,
) -> Result<Vec<(String, i64)>, Error> {
    let rows = sqlx::query::query(
        "SELECT l.attempt_id,l.expires_at_ms FROM worker_leases l
         JOIN attempts a ON a.id=l.attempt_id JOIN runs r ON r.id=a.run_id
         WHERE r.campaign_id=?1",
    )
    .bind(campaign_id)
    .fetch_all(&mut **transaction)
    .await?;
    rows.iter()
        .map(|row| Ok((row.try_get("attempt_id")?, row.try_get("expires_at_ms")?)))
        .collect()
}

async fn load_run_events(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
    window: StageWindow,
) -> Result<Vec<(String, String, String, String)>, Error> {
    let rows = sqlx::query::query(
        "SELECT subject_id,kind,detail,recorded_at FROM events
         WHERE kind='run.status_changed'
           AND subject_id IN (SELECT id FROM runs WHERE campaign_id=?1)
         ORDER BY sequence DESC LIMIT ?2",
    )
    .bind(campaign_id)
    .bind(limit_i64(window.run_events))
    .fetch_all(&mut **transaction)
    .await?;
    rows.iter()
        .map(|row| {
            Ok((
                row.try_get("subject_id")?,
                row.try_get("kind")?,
                row.try_get("detail")?,
                row.try_get("recorded_at")?,
            ))
        })
        .collect()
}

async fn load_delivery(
    transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
    campaign_id: &str,
    window: StageWindow,
) -> Result<Vec<DeliveryRow>, Error> {
    let rows = sqlx::query::query(
        "SELECT attempt_id,candidate_id,state,COALESCE(blocker_detail,'') AS blocker_detail,
                created_at,updated_at,merged_at
         FROM delivery_attempts WHERE campaign_id=?1
         ORDER BY created_at DESC,attempt_id DESC LIMIT ?2",
    )
    .bind(campaign_id)
    .bind(limit_i64(window.delivery_attempts))
    .fetch_all(&mut **transaction)
    .await?;
    rows.iter()
        .map(|row| {
            Ok(DeliveryRow {
                attempt_id: row.try_get("attempt_id")?,
                candidate_id: row.try_get("candidate_id")?,
                state: row.try_get("state")?,
                blocker_detail: row.try_get("blocker_detail")?,
                created_at: row.try_get("created_at")?,
                updated_at: row.try_get("updated_at")?,
                merged_at: row.try_get("merged_at")?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::path::PathBuf;

    use chrono::Utc;
    use uuid::Uuid;

    use crate::stage_telemetry::{StageCause, StageStatus, UsageCoverage};

    async fn temp_db(prefix: &str) -> (PathBuf, Database) {
        let path = std::env::temp_dir().join(format!(
            "factory-stage-telemetry-{prefix}-{}.sqlite",
            Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        (path, db)
    }

    async fn seed_project_action_campaign(db: &Database) {
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES ('project','/repo',?1,?2,'')",
        )
        .bind("a".repeat(40))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO actions
             (id,project_id,objective,provider,model,risk,status,objective_sha256,created_at)
             VALUES ('action','project','objective','opencode','model','R0','AUTHORIZED','hash',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO campaigns(id,action_id,status,created_at)
             VALUES ('campaign','action','AUTHORIZED',?1)",
        )
        .bind("2026-11-24T10:00:00Z")
        .execute(&db.pool)
        .await
        .unwrap();
    }

    async fn seed_authorization(db: &Database) {
        sqlx::query::query(
            "INSERT INTO campaign_authorizations
             (campaign_id,authorization_id,risk_class,execution_mode,actor,rationale,
              authorized_paths_json,max_attempts,created_at,max_sessions,max_turns,
              max_input_tokens,max_output_tokens,max_cost_micros,deadline_secs,schema_version)
             VALUES ('campaign','authorization','R0','FIXTURE','operator','test','[\"src\"]',1,
                     '2026-11-24T10:00:01Z',1,1,1000,1000,1000,0,1)",
        )
        .execute(&db.pool)
        .await
        .unwrap();
    }

    async fn seed_accepted_cycle(db: &Database) {
        seed_authorization(db).await;
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES ('run','campaign','ACCEPTED','2026-11-24T10:00:02Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at)
             VALUES ('attempt','run','CANDIDATE_READY','2026-11-24T10:00:03Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at)
             VALUES ('candidate','attempt','spec','candidate-commit','candidate-tree','worker',
                     '2026-11-24T10:00:04Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        for (receipt, role) in [
            ("receipt-verifier", "verifier"),
            ("receipt-reviewer", "reviewer"),
        ] {
            sqlx::query::query(
                "INSERT INTO quality_receipts
                 (receipt_id,candidate_id,role,principal_id,action_spec_sha256,commit_sha,tree_sha,
                  result,evidence,received_at,mechanism,usage_known)
                 VALUES (?1,'candidate',?2,?3,'spec','candidate-commit','candidate-tree',
                         'PASS','EXECUTED','2026-11-24T10:00:05Z','DETERMINISTIC',0)",
            )
            .bind(receipt)
            .bind(role)
            .bind(format!("{role}:1"))
            .execute(&db.pool)
            .await
            .unwrap();
        }
        sqlx::query::query(
            "INSERT INTO gate_decisions(candidate_id,outcome,reasons_json,decided_at)
             VALUES ('candidate','ACCEPTED','[]','2026-11-24T10:00:06Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
    }

    fn stage(
        view: &CampaignStageTelemetry,
        stage: Stage,
    ) -> &crate::stage_telemetry::StageTelemetry {
        view.stages.iter().find(|row| row.stage == stage).unwrap()
    }

    #[tokio::test]
    async fn accepted_cycle_projects_only_gate_acceptance() {
        let (path, db) = temp_db("accepted").await;
        seed_project_action_campaign(&db).await;
        seed_accepted_cycle(&db).await;

        let view = db.campaign_stage_telemetry("campaign").await.unwrap();
        assert!(view.accepted);
        assert_eq!(view.effective_status, "AUTHORIZED");
        assert_eq!(
            stage(&view, Stage::Authorization).status,
            StageStatus::Succeeded
        );
        assert_eq!(stage(&view, Stage::Run).status, StageStatus::Succeeded);
        assert_eq!(stage(&view, Stage::Attempt).status, StageStatus::Succeeded);
        assert_eq!(
            stage(&view, Stage::Candidate).status,
            StageStatus::Succeeded
        );
        assert_eq!(stage(&view, Stage::Verifier).status, StageStatus::Succeeded);
        assert_eq!(stage(&view, Stage::Reviewer).status, StageStatus::Succeeded);
        assert_eq!(stage(&view, Stage::Gate).status, StageStatus::Succeeded);
        assert_eq!(stage(&view, Stage::Gate).cause, StageCause::None);
        assert_eq!(
            stage(&view, Stage::Environment).status,
            StageStatus::Skipped
        );
        assert_eq!(stage(&view, Stage::Request).status, StageStatus::NoRun);
        assert!(!stage(&view, Stage::Delivery).accepted);

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn failed_run_uses_typed_recovery_cause_and_never_accepts() {
        let (path, db) = temp_db("failed").await;
        seed_project_action_campaign(&db).await;
        seed_authorization(&db).await;
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES ('run','campaign','FAILED','2026-11-24T10:00:02Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at)
             VALUES ('attempt','run','FAILED','2026-11-24T10:00:03Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO events(subject_id,kind,detail,recorded_at)
             VALUES ('run','run.status_changed',
                     'status=FAILED attempt=attempt reason=provider-task verify: tests failed',
                     '2026-11-24T10:00:04Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();

        let view = db.campaign_stage_telemetry("campaign").await.unwrap();
        assert!(!view.accepted);
        let run = stage(&view, Stage::Run);
        assert_eq!(run.status, StageStatus::Failed);
        assert_eq!(run.cause, StageCause::RecoverableImplementationFailure);
        assert_eq!(run.duration_ms, Some(2_000));
        assert_eq!(run.timing_basis, crate::stage_telemetry::TimingBasis::Mixed);
        let attempt = stage(&view, Stage::Attempt);
        assert_eq!(attempt.status, StageStatus::Failed);
        assert_eq!(attempt.cause, StageCause::RecoverableImplementationFailure);
        assert_eq!(stage(&view, Stage::Gate).status, StageStatus::NoRun);

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn candidate_ready_without_candidate_is_unknown_not_success() {
        let (path, db) = temp_db("incomplete").await;
        seed_project_action_campaign(&db).await;
        seed_authorization(&db).await;
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES ('run','campaign','RUNNING','2026-11-24T10:00:02Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at)
             VALUES ('attempt','run','CANDIDATE_READY','2026-11-24T10:00:03Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();

        let view = db.campaign_stage_telemetry("campaign").await.unwrap();
        assert!(!view.accepted);
        let candidate = stage(&view, Stage::Candidate);
        assert_eq!(candidate.status, StageStatus::Unknown);
        assert_eq!(candidate.cause, StageCause::InconsistentRecord);
        assert!(candidate.inconsistent);
        assert_eq!(stage(&view, Stage::Attempt).status, StageStatus::Succeeded);
        assert!(
            view.coverage_reasons
                .contains(&crate::stage_telemetry::CoverageReason::InconsistentRecord)
        );

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn ambiguous_model_call_blocks_lead_and_preserves_unknown_usage() {
        let (path, db) = temp_db("ambiguous").await;
        seed_project_action_campaign(&db).await;
        seed_authorization(&db).await;
        sqlx::query::query(
            "INSERT INTO standing_delegations
             (id,principal_id,audit_id,project_id,revision,content_hash,content_json,created_at)
             VALUES ('delegation','owner','audit','project',1,'hash','{}','2026-11-24T10:00:00Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO lead_requests
             (id,project_id,action_id,delegation_id,objective,request_hash,project_config_hash,
              state,created_at,updated_at,campaign_id)
             VALUES ('lead','project','action','delegation','objective','hash','hash','ASSESSING',
                     '2026-11-24T10:00:01Z','2026-11-24T10:00:02Z','campaign')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO model_call_reservations
             (reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,model,
              purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
              max_cost_micros,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
              response_text,state,error,expires_at_ms,created_at,updated_at)
             VALUES ('reservation','LEAD','lead:1','project','lead','delegation','opencode','model',
                     'lead_assessment',?1,1000,1000,2000,1000,0,0,0,0,0,NULL,'AMBIGUOUS',
                     'upstream outcome unknown',9999999999999,
                     '2026-11-24T10:00:01Z','2026-11-24T10:00:03Z')",
        )
        .bind("a".repeat(64))
        .execute(&db.pool)
        .await
        .unwrap();

        let view = db.campaign_stage_telemetry("campaign").await.unwrap();
        let lead = stage(&view, Stage::Lead);
        assert_eq!(lead.status, StageStatus::Blocked);
        assert_eq!(lead.cause, StageCause::ModelOutcomeUnknown);
        assert_eq!(lead.usage.coverage, UsageCoverage::Unknown);
        assert_eq!(lead.usage.calls, 1);
        assert_eq!(lead.usage.measured_calls, 0);
        assert_eq!(lead.usage.input_tokens, 0);
        assert!(!view.accepted);

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn open_progress_hold_is_a_wait_not_a_run() {
        let (path, db) = temp_db("hold").await;
        seed_project_action_campaign(&db).await;
        seed_authorization(&db).await;
        sqlx::query::query(
            "INSERT INTO progress_holds(hold_id,campaign_id,work_item_id,state,reason,created_at)
             VALUES ('hold','campaign','unit-1','DIAGNOSE','raw diagnostic text', '2026-11-24T10:00:05Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();

        let view = db.campaign_stage_telemetry("campaign").await.unwrap();
        assert_eq!(stage(&view, Stage::Run).status, StageStatus::Waiting);
        assert_eq!(
            stage(&view, Stage::Run).cause,
            StageCause::WaitingForRecovery
        );
        assert_eq!(stage(&view, Stage::Attempt).status, StageStatus::Waiting);
        assert_eq!(
            stage(&view, Stage::Attempt).cause,
            StageCause::WaitingForRecovery
        );
        assert_eq!(view.recovery.open_holds, 1);
        assert_eq!(view.recovery.holds.len(), 1);
        assert_eq!(view.recovery.holds[0].cause, StageCause::WaitingForRecovery);
        assert!(
            !serde_json::to_string(&view)
                .unwrap()
                .contains("raw diagnostic text")
        );
        assert!(!view.accepted);

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn external_session_is_unconfirmed_cleanup_and_unknown_usage() {
        let (path, db) = temp_db("external").await;
        seed_project_action_campaign(&db).await;
        seed_authorization(&db).await;
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES ('run','campaign','RUNNING','2026-11-24T10:00:02Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at)
             VALUES ('attempt','run','LEASED','2026-11-24T10:00:03Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO provider_sessions
             (session_record_id,attempt_id,worker_id,generation,provider,model,provider_mode,state,
              provider_session_id,provider_directory,turn_id,input_tokens,output_tokens,total_tokens,
              cost_micros,usage_known,cleanup_receipt,error,created_at,updated_at)
             VALUES ('session','attempt','worker',1,'opencode','model','full-access','ORPHANED',
                     'remote-session','/workspace','turn',0,0,0,0,0,NULL,
                     'provider process outcome unknown',
                     '2026-11-24T10:00:03Z','2026-11-24T10:00:05Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();

        let view = db.campaign_stage_telemetry("campaign").await.unwrap();
        let attempt = stage(&view, Stage::Attempt);
        assert_eq!(attempt.status, StageStatus::Running);
        assert_eq!(attempt.cause, StageCause::UnresolvedExternalRecovery);
        assert_eq!(attempt.wait, crate::stage_telemetry::WaitTarget::External);
        assert_eq!(
            attempt.cleanup,
            crate::stage_telemetry::CleanupState::Unconfirmed
        );
        assert_eq!(attempt.usage.coverage, UsageCoverage::Unknown);
        assert_eq!(attempt.usage.calls, 0);
        assert_eq!(attempt.usage.measured_calls, 0);
        assert!(!view.accepted);

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn running_run_event_does_not_set_a_finished_timestamp() {
        let (path, db) = temp_db("running").await;
        seed_project_action_campaign(&db).await;
        seed_authorization(&db).await;
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES ('run','campaign','RUNNING','2026-11-24T10:00:02Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO events(subject_id,kind,detail,recorded_at)
             VALUES ('run','run.status_changed','status=RUNNING attempt=attempt',
                     '2026-11-24T10:00:03Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();

        let view = db.campaign_stage_telemetry("campaign").await.unwrap();
        let run = stage(&view, Stage::Run);
        assert_eq!(run.status, StageStatus::Running);
        assert_eq!(run.started_at.as_deref(), Some("2026-11-24T10:00:02Z"));
        assert_eq!(run.finished_at, None);
        assert_eq!(run.duration_ms, None);
        assert_eq!(
            run.timing_basis,
            crate::stage_telemetry::TimingBasis::Record
        );
        assert!(!view.accepted);

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn truncated_run_and_attempt_windows_null_their_start_timestamps() {
        let (path, db) = temp_db("truncated-windows").await;
        seed_project_action_campaign(&db).await;
        seed_authorization(&db).await;
        let mut transaction = db.pool.begin().await.unwrap();
        for index in 0..=MAX_RUNS {
            let created_at = format!("2026-11-24T10:{:02}:{:02}Z", (index / 60) % 60, index % 60);
            sqlx::query::query(
                "INSERT INTO runs(id,campaign_id,status,created_at)
                 VALUES (?1,'campaign','QUEUED',?2)",
            )
            .bind(format!("run-{index:03}"))
            .bind(created_at)
            .execute(&mut *transaction)
            .await
            .unwrap();
        }
        for index in 0..=MAX_ATTEMPTS {
            let created_at = format!("2026-11-24T10:{:02}:{:02}Z", (index / 60) % 60, index % 60);
            sqlx::query::query(
                "INSERT INTO attempts(id,run_id,status,created_at)
                 VALUES (?1,'run-000','QUEUED',?2)",
            )
            .bind(format!("attempt-{index:03}"))
            .bind(created_at)
            .execute(&mut *transaction)
            .await
            .unwrap();
        }
        transaction.commit().await.unwrap();

        let view = db.campaign_stage_telemetry("campaign").await.unwrap();
        let run = stage(&view, Stage::Run);
        let attempt = stage(&view, Stage::Attempt);
        assert!(view.truncated);
        assert!(run.truncated);
        assert!(attempt.truncated);
        assert_eq!(run.records, u32::try_from(MAX_RUNS).unwrap());
        assert_eq!(attempt.records, u32::try_from(MAX_ATTEMPTS).unwrap());
        assert_eq!(run.started_at, None);
        assert_eq!(attempt.started_at, None);
        assert_eq!(run.duration_ms, None);
        assert_eq!(attempt.duration_ms, None);

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn truncated_receipt_window_nulls_verifier_and_reviewer_timing() {
        let (path, db) = temp_db("truncated-receipts").await;
        seed_project_action_campaign(&db).await;
        seed_authorization(&db).await;
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES ('run','campaign','RUNNING','2026-11-24T10:00:02Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at)
             VALUES ('attempt','run','CANDIDATE_READY','2026-11-24T10:00:03Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at)
             VALUES ('candidate','attempt','spec','candidate-commit','candidate-tree','worker',
                     '2026-11-24T10:00:04Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let mut transaction = db.pool.begin().await.unwrap();
        for index in 0..=MAX_RECEIPTS {
            let seconds = index.saturating_mul(2);
            let received_at = format!(
                "2026-11-24T10:{:02}:{:02}Z",
                (seconds / 60) % 60,
                seconds % 60
            );
            let reviewer_at = format!(
                "2026-11-24T10:{:02}:{:02}Z",
                ((seconds + 1) / 60) % 60,
                (seconds + 1) % 60
            );
            for (role, receipt, principal, at) in [
                ("verifier", "verifier", "verifier:1", received_at),
                ("reviewer", "reviewer", "reviewer:1", reviewer_at),
            ] {
                sqlx::query::query(
                    "INSERT INTO quality_receipts
                     (receipt_id,candidate_id,role,principal_id,action_spec_sha256,commit_sha,
                      tree_sha,result,evidence,received_at,mechanism,usage_known)
                     VALUES (?1,'candidate',?2,?3,'spec','candidate-commit','candidate-tree',
                             'PASS','EXECUTED',?4,'DETERMINISTIC',0)",
                )
                .bind(format!("{receipt}-{index:04}"))
                .bind(role)
                .bind(principal)
                .bind(at)
                .execute(&mut *transaction)
                .await
                .unwrap();
            }
        }
        transaction.commit().await.unwrap();

        let view = db.campaign_stage_telemetry("campaign").await.unwrap();
        let verifier = stage(&view, Stage::Verifier);
        let reviewer = stage(&view, Stage::Reviewer);
        assert!(view.truncated);
        assert!(verifier.truncated);
        assert!(reviewer.truncated);
        assert_eq!(verifier.started_at, None);
        assert_eq!(verifier.finished_at, None);
        assert_eq!(reviewer.started_at, None);
        assert_eq!(reviewer.finished_at, None);
        assert_eq!(verifier.duration_ms, None);
        assert_eq!(reviewer.duration_ms, None);

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn restart_replays_the_same_projection() {
        let (path, db) = temp_db("restart").await;
        seed_project_action_campaign(&db).await;
        seed_accepted_cycle(&db).await;
        let first = db.campaign_stage_telemetry("campaign").await.unwrap();
        let first_json = serde_json::to_string(&first).unwrap();
        db.close().await;

        let reopened = Database::open(&path).await.unwrap();
        let second = reopened.campaign_stage_telemetry("campaign").await.unwrap();
        assert_eq!(serde_json::to_string(&second).unwrap(), first_json);
        assert!(second.accepted);

        reopened.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn canonical_reviewer_agent_model_calls_feed_the_reviewer_stage_metrics() {
        let (path, db) = temp_db("canonical-reviewer-calls").await;
        seed_project_action_campaign(&db).await;
        seed_accepted_cycle(&db).await;
        sqlx::query::query(
            "INSERT INTO model_call_reservations
             (reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,model,
              purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
              max_cost_micros,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
              response_text,state,expires_at_ms,created_at,updated_at)
             VALUES ('reviewer-call','AGENT','reviewer:1','project','campaign','attempt',
                     'opencode','deepseek-v4.1-flash',
                     'agent:reviewer:factory.review_receipt.v1',?1,4000,2000,6000,1000,
                     100,20,120,7,1,'{}','SETTLED',0,
                     '2026-11-24T10:00:05Z','2026-11-24T10:00:05Z')",
        )
        .bind("d".repeat(64))
        .execute(&db.pool)
        .await
        .unwrap();

        let view = db.campaign_stage_telemetry("campaign").await.unwrap();
        let reviewer = stage(&view, Stage::Reviewer);
        assert_eq!(reviewer.usage.calls, 1);
        assert_eq!(reviewer.usage.measured_calls, 1);
        assert_eq!(reviewer.usage.input_tokens, 100);
        assert_eq!(reviewer.usage.output_tokens, 20);
        assert_eq!(reviewer.usage.cost_micros, 7);
        assert_eq!(reviewer.usage.coverage, UsageCoverage::Known);
        assert_eq!(reviewer.retries, 0);

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn unknown_campaign_is_not_found() {
        let (path, db) = temp_db("missing").await;
        assert!(matches!(
            db.campaign_stage_telemetry("missing").await,
            Err(Error::NotFound)
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
