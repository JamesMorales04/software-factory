//! Deterministic, read-only per-stage telemetry projection.
//!
//! The projection consumes existing durable Core rows (intake, Lead, plan,
//! environment, authorization, Runs, Attempts, candidates, quality receipts,
//! Gate decisions, provider turns, progress holds and delivery attempts). It
//! never writes, never calls a model and never treats a missing record as
//! success. A stage is `SUCCEEDED` only when the durable row for that exact
//! stage proves its own contract completed; campaign acceptance is derived
//! exclusively from an `ACCEPTED` Gate decision.
//!
//! Decision mechanism: `DETERMINISTIC`. All classifications are mechanical.
//! Failure causes reuse [`crate::recovery::classify`], which is also
//! deterministic. The projection deliberately exposes no prompt, source body,
//! provider payload, model output or raw error text: only bounded enum codes
//! and source timestamps/identifiers.
//!
//! This module is persistence-agnostic. [`crate::db::Database::campaign_stage_telemetry`]
//! loads a bounded consistent snapshot and builds [`RawStage`] values; this
//! module maps them. Re-running the projection over the same durable rows
//! produces the same result, including after a Core restart.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::recovery::{FailureClass, RecoveryInput};

/// Version of the serialized stage-telemetry projection. A breaking shape
/// change increments it and updates all in-repo consumers atomically.
pub const SCHEMA_VERSION: u32 = 1;

/// Maximum number of open progress holds exposed individually. The total count
/// is always reported separately.
pub const MAX_EXPOSED_HOLDS: usize = 16;

/// Ordered stages of the governed Campaign pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[derive(TS)]
pub enum Stage {
    Request,
    Lead,
    Plan,
    Environment,
    Authorization,
    Run,
    Attempt,
    Candidate,
    Verifier,
    Reviewer,
    Gate,
    Delivery,
}

impl Stage {
    pub const ORDER: [Self; 12] = [
        Self::Request,
        Self::Lead,
        Self::Plan,
        Self::Environment,
        Self::Authorization,
        Self::Run,
        Self::Attempt,
        Self::Candidate,
        Self::Verifier,
        Self::Reviewer,
        Self::Gate,
        Self::Delivery,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Request => "REQUEST",
            Self::Lead => "LEAD",
            Self::Plan => "PLAN",
            Self::Environment => "ENVIRONMENT",
            Self::Authorization => "AUTHORIZATION",
            Self::Run => "RUN",
            Self::Attempt => "ATTEMPT",
            Self::Candidate => "CANDIDATE",
            Self::Verifier => "VERIFIER",
            Self::Reviewer => "REVIEWER",
            Self::Gate => "GATE",
            Self::Delivery => "DELIVERY",
        }
    }
}

/// Outcome of one stage. `SUCCEEDED` means the stage's own contract completed;
/// only the Gate stage can make the Campaign accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[derive(TS)]
pub enum StageStatus {
    NoRun,
    Skipped,
    Waiting,
    Running,
    Succeeded,
    Failed,
    Blocked,
    NotTested,
    Unknown,
}

/// Bounded typed cause. No free-form error text is serialized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[derive(TS)]
pub enum StageCause {
    None,
    NotReached,
    NotRequired,
    WaitingForOperator,
    WaitingForWorker,
    WaitingForLease,
    WaitingForModel,
    WaitingForRecovery,
    WaitingForExternal,
    VerifierPending,
    ReviewerPending,
    GatePending,
    AuthorizationRequired,
    PolicyOrSecurityBlocked,
    InfrastructureBlocked,
    RecoverableImplementationFailure,
    RecoverableExecutionFailure,
    EnvironmentPlanRequired,
    EnvironmentPlanInvalid,
    EnvironmentBuildFailed,
    QualityRepairRequired,
    OracleDefectSuspected,
    UnresolvedExternalRecovery,
    ModelOutcomeUnknown,
    GateRejected,
    GateNotTested,
    OperatorDecisionRequired,
    Cancelled,
    Reverted,
    UnspecifiedFailure,
    InconsistentRecord,
    TruncatedRecords,
}

/// What a waiting stage is waiting on. `NONE` also covers an actively running
/// stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[derive(TS)]
pub enum WaitTarget {
    #[default]
    None,
    Operator,
    Worker,
    Lease,
    Model,
    Recovery,
    External,
}

/// Completeness of observed model/provider usage for one stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[derive(TS)]
pub enum UsageCoverage {
    /// The stage does not call a provider by design.
    #[default]
    NotApplicable,
    /// Every observed call reported measured usage.
    Known,
    /// Some observed calls reported usage and some did not.
    Partial,
    /// Calls exist but none reported measured usage.
    Unknown,
}

/// Basis used to derive a stage start/finish pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[derive(TS)]
pub enum TimingBasis {
    /// Both timestamps come from durable row record/update fields.
    Record,
    /// At least one timestamp comes from a durable event transition.
    EventTransition,
    /// The pair mixes a row timestamp and an event timestamp.
    Mixed,
    /// No durable timestamp proves the stage timing.
    #[default]
    Unknown,
}

/// Coverage of the telemetry read itself, not of Campaign acceptance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[derive(TS)]
pub enum TelemetryCoverage {
    Complete,
    Partial,
    #[default]
    Unknown,
}

/// Stable reason a telemetry read is not complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[derive(TS)]
pub enum CoverageReason {
    UsageUnmeasured,
    TruncatedRecords,
    MissingTiming,
    NoDurableRun,
    InconsistentRecord,
}

/// Whether the stage's provider-call source was actually attributed and read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[derive(TS)]
pub enum UsageAttribution {
    /// The stage is deterministic and has no provider calls by design.
    #[default]
    ProviderFree,
    /// The durable source for this stage was read within its bound.
    Complete,
    /// The source was truncated or the stage can call a provider but has no
    /// per-call attribution. Zero calls in this state are unknown, not zero.
    Incomplete,
}

/// Cleanup evidence for an external provider session. A terminal token count or
/// a cancellation request never proves that the external process or container
/// stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[derive(TS)]
pub enum CleanupState {
    #[default]
    NotApplicable,
    Confirmed,
    Pending,
    Unconfirmed,
}

/// Observed usage only. Token and cost values are never a productivity cap and
/// unknown usage is never converted to zero.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(TS)]
pub struct StageUsage {
    pub attribution: UsageAttribution,
    pub coverage: UsageCoverage,
    pub calls: u32,
    pub measured_calls: u32,
    pub unknown_calls: u32,
    pub pending_calls: u32,
    pub released_calls: u32,
    #[ts(type = "number")]
    pub input_tokens: u64,
    #[ts(type = "number")]
    pub output_tokens: u64,
    #[ts(type = "number")]
    pub cost_micros: u64,
    /// True when a bounded query stopped before all calls for the stage were
    /// read. Counters and tokens are then lower bounds, not totals.
    pub truncated: bool,
}

impl StageUsage {
    /// Recompute coverage from the recorded counters. `truncated` downgrades a
    /// `KNOWN` projection to `PARTIAL` because unread calls may be unmeasured.
    pub fn recompute_coverage(&mut self) {
        self.coverage = match self.attribution {
            UsageAttribution::ProviderFree => UsageCoverage::NotApplicable,
            UsageAttribution::Incomplete => {
                if self.measured_calls > 0 {
                    UsageCoverage::Partial
                } else {
                    UsageCoverage::Unknown
                }
            }
            UsageAttribution::Complete => {
                if self.calls == 0 {
                    // A complete source observed zero calls. This is an
                    // observed zero, not an unattributed stage.
                    UsageCoverage::Known
                } else if self.unknown_calls == 0
                    && self.pending_calls == 0
                    && self.measured_calls == self.calls
                {
                    UsageCoverage::Known
                } else if self.measured_calls == 0 {
                    UsageCoverage::Unknown
                } else {
                    UsageCoverage::Partial
                }
            }
        };
    }

    fn mark_truncated(&mut self) {
        self.truncated = true;
        if self.attribution != UsageAttribution::ProviderFree {
            self.attribution = UsageAttribution::Incomplete;
        }
        self.recompute_coverage();
    }

    pub fn provider_free() -> Self {
        Self::default()
    }

    pub fn observed(complete: bool) -> Self {
        Self {
            attribution: if complete {
                UsageAttribution::Complete
            } else {
                UsageAttribution::Incomplete
            },
            ..Self::default()
        }
    }
}

/// One ordered stage row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(TS)]
pub struct StageTelemetry {
    pub stage: Stage,
    pub status: StageStatus,
    pub cause: StageCause,
    /// Exact durable record that supplied the classification (request, Lead,
    /// plan, spec, authorization, Run, Attempt, candidate, receipt, Gate or
    /// delivery-attempt identity). Never a prompt or payload.
    pub record_id: Option<String>,
    /// Raw source status code when one exists. Bounded uppercase code only.
    pub source_status: Option<String>,
    pub run_id: Option<String>,
    pub attempt_id: Option<String>,
    pub candidate_id: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    /// Computed only when both timestamps are present and parse in order.
    #[ts(type = "number | null")]
    pub duration_ms: Option<u64>,
    pub timing_basis: TimingBasis,
    pub wait: WaitTarget,
    pub waiting_since: Option<String>,
    pub cleanup: CleanupState,
    pub records: u32,
    /// Additional cycles observed for this stage (repair Runs, repeated
    /// Attempts or Lead calls). Not a productivity cap.
    pub retries: u32,
    /// Explicit required cardinality when the stage has one (currently the
    /// reviewer count). `None` means not applicable.
    pub expected_records: Option<u32>,
    pub usage: StageUsage,
    /// The projection found contradictory durable rows. A would-be success is
    /// downgraded to `UNKNOWN`; nothing is repaired or invented.
    pub inconsistent: bool,
    pub truncated: bool,
    /// True only for an `ACCEPTED` Gate at this exact candidate.
    pub accepted: bool,
}

/// One open deterministic progress hold, exposed without its free-form reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(TS)]
pub struct RecoveryHoldTelemetry {
    pub work_item_id: String,
    pub state: String,
    pub cause: StageCause,
    pub started_at: String,
}

/// Bounded recovery/wait summary derived from durable progress rows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(TS)]
pub struct RecoveryTelemetry {
    pub open_holds: u32,
    pub holds: Vec<RecoveryHoldTelemetry>,
    #[ts(type = "number")]
    pub stagnant_checkpoints: u64,
    #[ts(type = "number")]
    pub diagnose_decisions: u64,
    #[ts(type = "number")]
    pub replan_decisions: u64,
    #[ts(type = "number")]
    pub escalate_decisions: u64,
    #[ts(type = "number")]
    pub awaiting_authorization: u64,
    #[ts(type = "number")]
    pub awaiting_reconciliation: u64,
    pub latest_checkpoint_at: Option<String>,
    pub truncated: bool,
}

/// Complete bounded projection returned for one Campaign.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(TS)]
pub struct CampaignStageTelemetry {
    #[ts(type = "1")]
    pub schema_version: u32,
    pub campaign_id: String,
    pub action_id: String,
    pub project_id: Option<String>,
    pub request_id: Option<String>,
    pub effective_status: String,
    /// True only when the effective Gate for the latest candidate is
    /// `ACCEPTED`. Every other stage success is not campaign acceptance.
    pub accepted: bool,
    pub stages: Vec<StageTelemetry>,
    pub recovery: RecoveryTelemetry,
    pub coverage: TelemetryCoverage,
    pub coverage_reasons: Vec<CoverageReason>,
    /// Committed global event-ledger head observed in the same read
    /// transaction. A monotonic stale signal without a wall-clock timestamp.
    #[ts(type = "number")]
    pub ledger_sequence: i64,
    /// Any bounded query reached its limit. All counters/tokens marked
    /// truncated are lower bounds.
    pub truncated: bool,
}

/// Stage expectation supplied by the durable lifecycle context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageExpectation {
    /// A missing record means the stage was not reached.
    Required,
    /// The stage is not part of this lifecycle by explicit policy (for example
    /// an Action whose frozen spec does not require an environment).
    NotRequired,
}

/// Raw stage facts loaded from durable rows. `failure_detail` is used only to
/// derive a typed cause and is never serialized.
#[derive(Debug, Clone)]
pub struct RawStage {
    pub stage: Stage,
    pub expectation: StageExpectation,
    pub record_id: Option<String>,
    pub source_status: Option<String>,
    pub run_id: Option<String>,
    pub attempt_id: Option<String>,
    pub candidate_id: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub timing_basis: TimingBasis,
    pub wait: WaitTarget,
    pub waiting_since: Option<String>,
    pub cleanup: CleanupState,
    pub records: u32,
    pub retries: u32,
    pub expected_records: Option<u32>,
    pub usage: StageUsage,
    pub failure_detail: Option<String>,
    pub inconsistent: bool,
    pub contradiction: bool,
    pub truncated: bool,
    pub accepted: bool,
}

impl RawStage {
    pub fn new(stage: Stage, expectation: StageExpectation) -> Self {
        Self {
            stage,
            expectation,
            record_id: None,
            source_status: None,
            run_id: None,
            attempt_id: None,
            candidate_id: None,
            started_at: None,
            finished_at: None,
            timing_basis: TimingBasis::Record,
            wait: WaitTarget::None,
            waiting_since: None,
            cleanup: CleanupState::NotApplicable,
            records: 0,
            retries: 0,
            expected_records: None,
            usage: StageUsage::default(),
            failure_detail: None,
            inconsistent: false,
            contradiction: false,
            truncated: false,
            accepted: false,
        }
    }
}

/// Project raw durable facts into the bounded read model. The caller supplies
/// stages in [`Stage::ORDER`]; missing stages are reported as `NO_RUN` rather
/// than silently omitted.
pub fn project(
    campaign_id: impl Into<String>,
    action_id: impl Into<String>,
    project_id: Option<String>,
    request_id: Option<String>,
    effective_status: impl Into<String>,
    mut raws: Vec<RawStage>,
    recovery: RecoveryTelemetry,
) -> CampaignStageTelemetry {
    raws.sort_by_key(|raw| raw.stage);
    let mut stages = Vec::with_capacity(Stage::ORDER.len());
    for stage in Stage::ORDER {
        let raw = raws
            .iter()
            .find(|raw| raw.stage == stage)
            .cloned()
            .unwrap_or_else(|| RawStage::new(stage, StageExpectation::Required));
        stages.push(project_stage(&raw));
    }
    let accepted = stages
        .iter()
        .find(|stage| stage.stage == Stage::Gate)
        .is_some_and(|gate| gate.accepted && gate.status == StageStatus::Succeeded);
    let truncated = stages.iter().any(|stage| stage.truncated) || recovery.truncated;
    let mut coverage_reasons = Vec::new();
    if truncated {
        coverage_reasons.push(CoverageReason::TruncatedRecords);
    }
    if stages
        .iter()
        .any(|stage| stage.usage.calls > 0 && stage.usage.coverage == UsageCoverage::Unknown)
    {
        coverage_reasons.push(CoverageReason::UsageUnmeasured);
    }
    if stages.iter().any(|stage| {
        matches!(
            stage.status,
            StageStatus::Succeeded
                | StageStatus::Failed
                | StageStatus::Blocked
                | StageStatus::NotTested
        ) && stage.finished_at.is_none()
    }) {
        coverage_reasons.push(CoverageReason::MissingTiming);
    }
    if stages
        .iter()
        .find(|stage| stage.stage == Stage::Run)
        .is_some_and(|stage| stage.records == 0)
    {
        coverage_reasons.push(CoverageReason::NoDurableRun);
    }
    if stages.iter().any(|stage| stage.inconsistent) {
        coverage_reasons.push(CoverageReason::InconsistentRecord);
    }
    let coverage = if coverage_reasons.is_empty() {
        TelemetryCoverage::Complete
    } else if stages
        .iter()
        .all(|stage| matches!(stage.status, StageStatus::NoRun | StageStatus::Skipped))
    {
        TelemetryCoverage::Unknown
    } else {
        TelemetryCoverage::Partial
    };
    CampaignStageTelemetry {
        schema_version: SCHEMA_VERSION,
        campaign_id: campaign_id.into(),
        action_id: action_id.into(),
        project_id,
        request_id,
        effective_status: bounded_status(&effective_status.into()).unwrap_or_default(),
        accepted,
        stages,
        recovery,
        coverage,
        coverage_reasons,
        ledger_sequence: 0,
        truncated,
    }
}

fn project_stage(raw: &RawStage) -> StageTelemetry {
    let source_status = raw.source_status.as_deref().and_then(bounded_status);
    let (mut status, mut cause) = classify(raw, source_status.as_deref());
    if raw.contradiction && status == StageStatus::Succeeded {
        status = StageStatus::Unknown;
        cause = StageCause::InconsistentRecord;
    }
    if status == StageStatus::Waiting && cause == StageCause::None {
        cause = wait_cause(raw.wait);
    }
    let duration_ms = duration_ms(raw.started_at.as_deref(), raw.finished_at.as_deref());
    let mut usage = raw.usage.clone();
    if raw.truncated {
        usage.mark_truncated();
    }
    StageTelemetry {
        stage: raw.stage,
        status,
        cause,
        record_id: bounded_identifier(raw.record_id.as_deref()),
        source_status,
        run_id: bounded_identifier(raw.run_id.as_deref()),
        attempt_id: bounded_identifier(raw.attempt_id.as_deref()),
        candidate_id: bounded_identifier(raw.candidate_id.as_deref()),
        started_at: raw.started_at.clone(),
        finished_at: raw.finished_at.clone(),
        duration_ms,
        timing_basis: if raw.started_at.is_none() && raw.finished_at.is_none() {
            TimingBasis::Unknown
        } else {
            raw.timing_basis
        },
        wait: raw.wait,
        waiting_since: raw.waiting_since.clone(),
        cleanup: raw.cleanup,
        records: raw.records,
        retries: raw.retries,
        expected_records: raw.expected_records,
        usage,
        inconsistent: raw.inconsistent || raw.contradiction,
        truncated: raw.truncated,
        accepted: raw.stage == Stage::Gate && raw.accepted && status == StageStatus::Succeeded,
    }
}

fn classify(raw: &RawStage, source: Option<&str>) -> (StageStatus, StageCause) {
    if raw.records == 0 {
        if raw.expectation == StageExpectation::NotRequired {
            return (StageStatus::Skipped, StageCause::NotRequired);
        }
        if raw.wait != WaitTarget::None {
            return (StageStatus::Waiting, wait_cause(raw.wait));
        }
        if raw.contradiction {
            return (StageStatus::Unknown, StageCause::InconsistentRecord);
        }
        if raw.truncated {
            return (StageStatus::Unknown, StageCause::TruncatedRecords);
        }
        return (StageStatus::NoRun, StageCause::NotReached);
    }
    let Some(source) = source else {
        return (StageStatus::Unknown, StageCause::InconsistentRecord);
    };
    match raw.stage {
        Stage::Request => (StageStatus::Succeeded, StageCause::None),
        Stage::Lead => match source {
            "SUBMITTED" => (StageStatus::Waiting, StageCause::WaitingForOperator),
            "ASSESSING" => (StageStatus::Running, StageCause::None),
            "PLANNED" => (StageStatus::Waiting, StageCause::WaitingForOperator),
            "FROZEN" | "READY" | "RUNNING" => (StageStatus::Succeeded, StageCause::None),
            "BLOCKED" => (
                StageStatus::Blocked,
                failure_cause(
                    raw.failure_detail.as_deref(),
                    StageCause::PolicyOrSecurityBlocked,
                ),
            ),
            "FAILED" => (
                StageStatus::Failed,
                failure_cause(
                    raw.failure_detail.as_deref(),
                    StageCause::UnspecifiedFailure,
                ),
            ),
            "MODEL_RUNNING" => (StageStatus::Running, StageCause::None),
            "MODEL_UNKNOWN" => (StageStatus::Blocked, StageCause::ModelOutcomeUnknown),
            _ => (StageStatus::Unknown, StageCause::InconsistentRecord),
        },
        Stage::Plan => match source {
            "FROZEN" => (StageStatus::Succeeded, StageCause::None),
            "PROPOSED" => (StageStatus::Waiting, StageCause::WaitingForOperator),
            "MISSING" => (StageStatus::NoRun, StageCause::NotReached),
            _ => (StageStatus::Unknown, StageCause::InconsistentRecord),
        },
        Stage::Environment => match source {
            "NOT_REQUIRED" => (StageStatus::Skipped, StageCause::NotRequired),
            "MISSING" | "MISSING_SPEC" => {
                (StageStatus::Blocked, StageCause::EnvironmentPlanRequired)
            }
            "DRAFT" | "CORE_VALIDATED" | "LEAD_APPROVED" => {
                (StageStatus::Waiting, StageCause::WaitingForOperator)
            }
            "BUILDING" | "MODEL_RUNNING" => (StageStatus::Running, StageCause::None),
            "BOUND" | "FROZEN" | "READY" | "SUCCEEDED" => {
                (StageStatus::Succeeded, StageCause::None)
            }
            "REJECTED" | "INVALID" => (StageStatus::Failed, StageCause::EnvironmentPlanInvalid),
            "BLOCKED" => (StageStatus::Blocked, StageCause::EnvironmentPlanInvalid),
            "BUILD_FAILED" | "FAILED" => (StageStatus::Failed, StageCause::EnvironmentBuildFailed),
            "MODEL_UNKNOWN" => (StageStatus::Blocked, StageCause::ModelOutcomeUnknown),
            _ => (StageStatus::Unknown, StageCause::InconsistentRecord),
        },
        Stage::Authorization => match source {
            "AUTHORIZED" => (StageStatus::Succeeded, StageCause::None),
            "MISSING" => (StageStatus::Blocked, StageCause::AuthorizationRequired),
            _ => (StageStatus::Unknown, StageCause::InconsistentRecord),
        },
        Stage::Run => match source {
            "QUEUED" => (StageStatus::Waiting, StageCause::None),
            "QUEUED_EXTERNAL" => (StageStatus::Waiting, StageCause::WaitingForExternal),
            "LEASED" | "RUNNING" => (StageStatus::Running, StageCause::None),
            "LEASED_EXTERNAL" | "RUNNING_EXTERNAL" => {
                (StageStatus::Running, StageCause::UnresolvedExternalRecovery)
            }
            "SUCCEEDED" | "ACCEPTED" => (StageStatus::Succeeded, StageCause::None),
            "REPAIR_REQUIRED" => (StageStatus::Failed, StageCause::QualityRepairRequired),
            "REJECTED" => (StageStatus::Failed, StageCause::GateRejected),
            "FAILED" => (
                StageStatus::Failed,
                failure_cause(
                    raw.failure_detail.as_deref(),
                    StageCause::UnspecifiedFailure,
                ),
            ),
            "BLOCKED" => (
                StageStatus::Blocked,
                failure_cause(
                    raw.failure_detail.as_deref(),
                    StageCause::UnspecifiedFailure,
                ),
            ),
            "CANCELLED" => (StageStatus::Failed, StageCause::Cancelled),
            _ => (StageStatus::Unknown, StageCause::InconsistentRecord),
        },
        Stage::Attempt => match source {
            "QUEUED" => (StageStatus::Waiting, StageCause::None),
            "QUEUED_EXTERNAL" => (StageStatus::Waiting, StageCause::WaitingForExternal),
            "LEASED" | "RUNNING" => (StageStatus::Running, StageCause::None),
            "LEASED_EXTERNAL" | "RUNNING_EXTERNAL" => {
                (StageStatus::Running, StageCause::UnresolvedExternalRecovery)
            }
            "CANDIDATE_READY" | "COMPLETED" | "SUCCEEDED" => {
                (StageStatus::Succeeded, StageCause::None)
            }
            "FAILED" => (
                StageStatus::Failed,
                failure_cause(
                    raw.failure_detail.as_deref(),
                    StageCause::UnspecifiedFailure,
                ),
            ),
            "BLOCKED" => (
                StageStatus::Blocked,
                failure_cause(
                    raw.failure_detail.as_deref(),
                    StageCause::UnspecifiedFailure,
                ),
            ),
            "CANCELLED" => (StageStatus::Failed, StageCause::Cancelled),
            _ => (StageStatus::Unknown, StageCause::InconsistentRecord),
        },
        Stage::Candidate => match source {
            "RECORDED" => (StageStatus::Succeeded, StageCause::None),
            "MISSING" => (StageStatus::NoRun, StageCause::NotReached),
            _ => (StageStatus::Unknown, StageCause::InconsistentRecord),
        },
        Stage::Verifier => match source {
            "PASS" => (StageStatus::Succeeded, StageCause::None),
            "FAIL" | "CHANGES_REQUESTED" => (StageStatus::Failed, StageCause::UnspecifiedFailure),
            "NOT_TESTED" => (StageStatus::NotTested, StageCause::GateNotTested),
            "MISSING" | "PARTIAL" => (StageStatus::Waiting, StageCause::VerifierPending),
            _ => (StageStatus::Unknown, StageCause::InconsistentRecord),
        },
        Stage::Reviewer => match source {
            "PASS" => (StageStatus::Succeeded, StageCause::None),
            "FAIL" | "CHANGES_REQUESTED" => (StageStatus::Failed, StageCause::UnspecifiedFailure),
            "NOT_TESTED" => (StageStatus::NotTested, StageCause::GateNotTested),
            "MISSING" | "PARTIAL" | "MODEL_RUNNING" => {
                (StageStatus::Waiting, StageCause::ReviewerPending)
            }
            "MODEL_UNKNOWN" => (StageStatus::Blocked, StageCause::ModelOutcomeUnknown),
            _ => (StageStatus::Unknown, StageCause::InconsistentRecord),
        },
        Stage::Gate => match source {
            "ACCEPTED" => (StageStatus::Succeeded, StageCause::None),
            "REPAIR_REQUIRED" => (StageStatus::Failed, StageCause::QualityRepairRequired),
            "BLOCKED" => (StageStatus::Blocked, StageCause::GateRejected),
            "HUMAN_REQUIRED" => (StageStatus::Blocked, StageCause::OperatorDecisionRequired),
            "NOT_TESTED" => (StageStatus::NotTested, StageCause::GateNotTested),
            "MISSING" => (StageStatus::Waiting, StageCause::GatePending),
            _ => (StageStatus::Unknown, StageCause::InconsistentRecord),
        },
        Stage::Delivery => match source {
            "PENDING" | "AUTHORIZED" => (StageStatus::Waiting, StageCause::None),
            "MERGING" => (StageStatus::Running, StageCause::None),
            "MERGED" => (StageStatus::Succeeded, StageCause::None),
            "BLOCKED" | "NEEDS_ATTENTION" => (StageStatus::Blocked, StageCause::UnspecifiedFailure),
            "REVERTED" => (StageStatus::Failed, StageCause::Reverted),
            "MISSING" => (StageStatus::NoRun, StageCause::NotReached),
            _ => (StageStatus::Unknown, StageCause::InconsistentRecord),
        },
    }
}

fn wait_cause(wait: WaitTarget) -> StageCause {
    match wait {
        WaitTarget::None => StageCause::None,
        WaitTarget::Operator => StageCause::WaitingForOperator,
        WaitTarget::Worker => StageCause::WaitingForWorker,
        WaitTarget::Lease => StageCause::WaitingForLease,
        WaitTarget::Model => StageCause::WaitingForModel,
        WaitTarget::Recovery => StageCause::WaitingForRecovery,
        WaitTarget::External => StageCause::WaitingForExternal,
    }
}

fn failure_cause(detail: Option<&str>, fallback: StageCause) -> StageCause {
    let Some(detail) = detail.map(str::trim).filter(|detail| !detail.is_empty()) else {
        return fallback;
    };
    let classification = crate::recovery::classify(&RecoveryInput {
        run_error: detail,
        stage_detail: None,
        unresolved_recovery: false,
        unresolved_reason: "",
        cleanup_unconfirmed: false,
    });
    match classification.class {
        FailureClass::RecoverableImplementationFailure => {
            StageCause::RecoverableImplementationFailure
        }
        FailureClass::RecoverableExecutionFailure => StageCause::RecoverableExecutionFailure,
        FailureClass::QualityRepairRequired => StageCause::QualityRepairRequired,
        FailureClass::OracleDefectSuspected => StageCause::OracleDefectSuspected,
        FailureClass::PolicyOrSecurityBlocked => StageCause::PolicyOrSecurityBlocked,
        FailureClass::UnresolvedExternalRecovery => StageCause::UnresolvedExternalRecovery,
        FailureClass::InfrastructureBlocked => StageCause::InfrastructureBlocked,
    }
}

fn bounded_status(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
    {
        return None;
    }
    Some(value.to_owned())
}

fn bounded_identifier(value: Option<&str>) -> Option<String> {
    let value = value?.trim();
    if value.is_empty()
        || value.len() > 256
        || value.chars().any(|character| character.is_control())
    {
        return None;
    }
    Some(value.to_owned())
}

fn duration_ms(started_at: Option<&str>, finished_at: Option<&str>) -> Option<u64> {
    let started = chrono::DateTime::parse_from_rfc3339(started_at?).ok()?;
    let finished = chrono::DateTime::parse_from_rfc3339(finished_at?).ok()?;
    let duration = finished.signed_duration_since(started);
    u64::try_from(duration.num_milliseconds()).ok()
}

/// Group a Lead-role model call purpose into the stage it serves. The
/// purposes are Core-controlled constants, not model output.
pub fn lead_purpose_stage(purpose: &str) -> Stage {
    if purpose.contains("environment") || purpose.contains("license") || purpose.contains("stack") {
        Stage::Environment
    } else {
        Stage::Lead
    }
}

/// Build a bounded open-hold projection. The caller passes at most
/// `MAX_EXPOSED_HOLDS + 1` rows; the extra row only proves truncation.
pub fn recovery_telemetry(
    open_hold_count: u32,
    holds: &[(String, String, String)],
    decisions: &BTreeMap<String, u64>,
    stagnant_checkpoints: u64,
    latest_checkpoint_at: Option<String>,
) -> RecoveryTelemetry {
    let mut truncated = holds.len() > MAX_EXPOSED_HOLDS;
    let mut exposed = Vec::new();
    for (work_item_id, state, started_at) in holds.iter().take(MAX_EXPOSED_HOLDS) {
        let (state, cause) = match state.as_str() {
            "DIAGNOSE" => ("DIAGNOSE".to_owned(), StageCause::WaitingForRecovery),
            "ESCALATE" => ("ESCALATE".to_owned(), StageCause::WaitingForRecovery),
            "BLOCKED" => ("BLOCKED".to_owned(), StageCause::PolicyOrSecurityBlocked),
            _ => {
                truncated = true;
                ("UNKNOWN".to_owned(), StageCause::InconsistentRecord)
            }
        };
        exposed.push(RecoveryHoldTelemetry {
            work_item_id: work_item_id.clone(),
            state,
            cause,
            started_at: started_at.clone(),
        });
    }
    RecoveryTelemetry {
        open_holds: open_hold_count,
        holds: exposed,
        stagnant_checkpoints,
        diagnose_decisions: *decisions.get("DIAGNOSE").unwrap_or(&0),
        replan_decisions: *decisions.get("REPLAN").unwrap_or(&0),
        escalate_decisions: *decisions.get("ESCALATE").unwrap_or(&0),
        awaiting_authorization: *decisions.get("AWAIT_AUTHORIZATION").unwrap_or(&0),
        awaiting_reconciliation: *decisions.get("AWAIT_RECONCILIATION").unwrap_or(&0),
        latest_checkpoint_at,
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(stage: Stage, status: &str) -> RawStage {
        let mut raw = RawStage::new(stage, StageExpectation::Required);
        raw.records = 1;
        raw.source_status = Some(status.into());
        raw.record_id = Some(format!("{}-1", stage.as_str().to_lowercase()));
        raw
    }

    fn stage(view: &CampaignStageTelemetry, stage: Stage) -> &StageTelemetry {
        view.stages
            .iter()
            .find(|row| row.stage == stage)
            .expect("stage present")
    }

    #[test]
    fn only_an_accepted_gate_marks_the_campaign_accepted() {
        let mut gate = raw(Stage::Gate, "REPAIR_REQUIRED");
        gate.accepted = false;
        let view = project(
            "campaign",
            "action",
            None,
            None,
            "AUTHORIZED",
            vec![gate],
            RecoveryTelemetry::default(),
        );
        assert!(!view.accepted);
        assert_eq!(stage(&view, Stage::Gate).status, StageStatus::Failed);
        assert_eq!(
            stage(&view, Stage::Gate).cause,
            StageCause::QualityRepairRequired
        );

        let mut gate = raw(Stage::Gate, "ACCEPTED");
        gate.accepted = true;
        let view = project(
            "campaign",
            "action",
            None,
            None,
            "AUTHORIZED",
            vec![gate],
            RecoveryTelemetry::default(),
        );
        assert!(view.accepted);
        assert_eq!(stage(&view, Stage::Gate).status, StageStatus::Succeeded);
    }

    #[test]
    fn missing_stages_are_no_run_not_success() {
        let view = project(
            "campaign",
            "action",
            None,
            None,
            "AUTHORIZED",
            Vec::new(),
            RecoveryTelemetry::default(),
        );
        assert_eq!(view.stages.len(), Stage::ORDER.len());
        for row in &view.stages {
            assert_eq!(row.status, StageStatus::NoRun, "{row:?}");
            assert_eq!(row.cause, StageCause::NotReached, "{row:?}");
        }
        assert!(!view.accepted);
    }

    #[test]
    fn not_required_environment_is_skipped() {
        let mut environment = RawStage::new(Stage::Environment, StageExpectation::NotRequired);
        environment.source_status = Some("NOT_REQUIRED".into());
        let view = project(
            "campaign",
            "action",
            None,
            None,
            "AUTHORIZED",
            vec![environment],
            RecoveryTelemetry::default(),
        );
        let row = stage(&view, Stage::Environment);
        assert_eq!(row.status, StageStatus::Skipped);
        assert_eq!(row.cause, StageCause::NotRequired);
    }

    #[test]
    fn ambiguous_model_outcome_blocks_and_never_succeeds() {
        let mut lead = raw(Stage::Lead, "MODEL_UNKNOWN");
        lead.inconsistent = true;
        let view = project(
            "campaign",
            "action",
            None,
            None,
            "ASSESSING",
            vec![lead],
            RecoveryTelemetry::default(),
        );
        let row = stage(&view, Stage::Lead);
        assert_eq!(row.status, StageStatus::Blocked);
        assert_eq!(row.cause, StageCause::ModelOutcomeUnknown);
        assert!(row.inconsistent);
    }

    #[test]
    fn contradictory_success_is_downgraded_to_unknown() {
        let mut candidate = raw(Stage::Candidate, "RECORDED");
        candidate.contradiction = true;
        let view = project(
            "campaign",
            "action",
            None,
            None,
            "RUNNING",
            vec![candidate],
            RecoveryTelemetry::default(),
        );
        let row = stage(&view, Stage::Candidate);
        assert_eq!(row.status, StageStatus::Unknown);
        assert_eq!(row.cause, StageCause::InconsistentRecord);
    }

    #[test]
    fn waiting_stage_exposes_its_wait_target_as_cause() {
        let mut attempt = RawStage::new(Stage::Attempt, StageExpectation::Required);
        attempt.records = 0;
        attempt.wait = WaitTarget::Recovery;
        attempt.waiting_since = Some("2026-11-24T10:00:00Z".into());
        let view = project(
            "campaign",
            "action",
            None,
            None,
            "AUTHORIZED",
            vec![attempt],
            RecoveryTelemetry::default(),
        );
        let row = stage(&view, Stage::Attempt);
        assert_eq!(row.status, StageStatus::Waiting);
        assert_eq!(row.cause, StageCause::WaitingForRecovery);
        assert_eq!(row.wait, WaitTarget::Recovery);
    }

    #[test]
    fn durations_are_unknown_without_two_valid_timestamps() {
        let mut run = raw(Stage::Run, "FAILED");
        run.started_at = Some("2026-11-24T10:00:00Z".into());
        run.finished_at = Some("2026-11-24T10:00:00.250Z".into());
        run.failure_detail = Some("provider-task verify: tests failed".into());
        let view = project(
            "campaign",
            "action",
            None,
            None,
            "RUNNING",
            vec![run],
            RecoveryTelemetry::default(),
        );
        let row = stage(&view, Stage::Run);
        assert_eq!(row.duration_ms, Some(250));
        assert_eq!(row.cause, StageCause::RecoverableImplementationFailure);

        let mut missing = raw(Stage::Gate, "MISSING");
        missing.started_at = Some("2026-11-24T10:00:00Z".into());
        let view = project(
            "campaign",
            "action",
            None,
            None,
            "AUTHORIZED",
            vec![missing],
            RecoveryTelemetry::default(),
        );
        assert_eq!(stage(&view, Stage::Gate).duration_ms, None);
    }

    #[test]
    fn usage_never_fabricates_known_coverage_or_zero_tokens() {
        let mut unknown = StageUsage {
            attribution: UsageAttribution::Complete,
            calls: 2,
            measured_calls: 0,
            unknown_calls: 1,
            pending_calls: 1,
            ..StageUsage::default()
        };
        unknown.recompute_coverage();
        assert_eq!(unknown.coverage, UsageCoverage::Unknown);
        assert_eq!(unknown.input_tokens, 0);
        assert_eq!(unknown.output_tokens, 0);

        let mut partial = StageUsage {
            attribution: UsageAttribution::Complete,
            calls: 3,
            measured_calls: 2,
            unknown_calls: 1,
            input_tokens: 10,
            output_tokens: 5,
            ..StageUsage::default()
        };
        partial.recompute_coverage();
        assert_eq!(partial.coverage, UsageCoverage::Partial);

        partial.truncated = true;
        partial.recompute_coverage();
        assert_eq!(partial.coverage, UsageCoverage::Partial);
    }

    #[test]
    fn zero_calls_are_known_only_with_complete_attribution() {
        let mut provider_free = StageUsage::provider_free();
        provider_free.recompute_coverage();
        assert_eq!(provider_free.coverage, UsageCoverage::NotApplicable);

        let mut observed_zero = StageUsage::observed(true);
        observed_zero.recompute_coverage();
        assert_eq!(observed_zero.coverage, UsageCoverage::Known);

        let mut unattributed = StageUsage::observed(false);
        unattributed.recompute_coverage();
        assert_eq!(unattributed.coverage, UsageCoverage::Unknown);
        assert_eq!(unattributed.calls, 0);
        assert_eq!(unattributed.input_tokens, 0);

        let mut truncated_free = StageUsage::provider_free();
        truncated_free.mark_truncated();
        assert_eq!(truncated_free.coverage, UsageCoverage::NotApplicable);
        assert!(truncated_free.truncated);
    }

    #[test]
    fn cleanup_is_explicit_and_never_inferred_from_tokens() {
        let mut attempt = RawStage::new(Stage::Attempt, StageExpectation::Required);
        attempt.records = 1;
        attempt.source_status = Some("COMPLETED".into());
        attempt.cleanup = CleanupState::Unconfirmed;
        let view = project(
            "campaign",
            "action",
            None,
            None,
            "AUTHORIZED",
            vec![attempt],
            RecoveryTelemetry::default(),
        );
        assert_eq!(
            stage(&view, Stage::Attempt).cleanup,
            CleanupState::Unconfirmed
        );
    }

    #[test]
    fn lead_purposes_are_mapped_deterministically_to_stages() {
        assert_eq!(lead_purpose_stage("lead_assessment"), Stage::Lead);
        assert_eq!(
            lead_purpose_stage("lead_environment_review"),
            Stage::Environment
        );
        assert_eq!(
            lead_purpose_stage("license_evidence_review"),
            Stage::Environment
        );
        assert_eq!(
            lead_purpose_stage("lead_stack_selection"),
            Stage::Environment
        );
    }

    #[test]
    fn recovery_holds_are_bounded_and_reasons_are_not_exposed() {
        let holds = (0..=MAX_EXPOSED_HOLDS)
            .map(|index| {
                (
                    format!("unit-{index}"),
                    "DIAGNOSE".to_owned(),
                    format!("2026-11-24T10:00:{index:02}Z"),
                )
            })
            .collect::<Vec<_>>();
        let recovery = recovery_telemetry(99, &holds, &BTreeMap::new(), 4, None);
        assert!(recovery.truncated);
        assert_eq!(recovery.holds.len(), MAX_EXPOSED_HOLDS);
        assert_eq!(recovery.open_holds, 99);
        assert_eq!(recovery.holds[0].cause, StageCause::WaitingForRecovery);
    }

    #[test]
    fn serialization_uses_bounded_codes_and_no_failure_detail() {
        let mut run = raw(Stage::Run, "FAILED");
        run.failure_detail = Some("raw prompt body and token=secret".into());
        let view = project(
            "campaign",
            "action",
            None,
            None,
            "RUNNING",
            vec![run],
            RecoveryTelemetry::default(),
        );
        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains("raw prompt"));
        assert!(!json.contains("secret"));
        assert!(json.contains("\"stage\":\"RUN\""));
        assert!(json.contains("\"status\":\"FAILED\""));
    }
}

#[cfg(test)]
mod stage_telemetry_bindings {
    use super::*;
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    use ts_rs::{Config, TS};

    /// Regenerate the single TypeScript surface from the actual Rust DTO.
    /// `scripts/ci/check-stage-telemetry-generated.sh` sets the output path and
    /// fails on drift. Without it, write to an ephemeral directory so a plain
    /// `cargo test --lib` never dirties the checkout. This is a codegen test,
    /// not product acceptance.
    #[test]
    fn export_stage_telemetry_bindings() {
        let export = ExportDirectory::from_environment();
        write_stage_telemetry_bindings(&export.path);
    }

    /// The fallback must stay outside the checkout. Cargo runs this test with
    /// the package root as its working directory, so the historical relative
    /// default silently created `native/office/src/generated/stageTelemetry.ts`.
    #[test]
    fn export_stage_telemetry_bindings_default_path_is_outside_the_repository() {
        let export = resolve_export_directory(None);
        let path = absolute(&export.path);
        let repository = repository_root();
        let native_office = repository.join("native").join("office");
        assert!(
            !path.starts_with(&repository),
            "default bindings directory {} must not be inside {}",
            path.display(),
            repository.display(),
        );
        assert!(
            !path.starts_with(&native_office),
            "default bindings directory {} must not be under native/office",
            path.display(),
        );
    }

    /// A plain `cargo test --lib` must never recreate the accidentally
    /// committed `native/office` tree.
    #[test]
    fn export_stage_telemetry_bindings_does_not_create_native_office() {
        let native_office = repository_root().join("native").join("office");
        let existed_before = native_office.exists();
        let export = resolve_export_directory(None);
        write_stage_telemetry_bindings(&export.path);
        let created = !existed_before && native_office.exists();
        drop(export);
        if !existed_before {
            let _ = std::fs::remove_dir_all(&native_office);
        }
        assert!(
            !created,
            "default export created {}",
            native_office.display(),
        );
        assert!(
            !native_office.exists(),
            "test cleanup left {} behind",
            native_office.display(),
        );
    }

    /// Directory that owns generated bindings and removes it when temporary.
    struct ExportDirectory {
        path: PathBuf,
        temporary: bool,
    }

    impl ExportDirectory {
        fn from_environment() -> Self {
            resolve_export_directory(std::env::var_os("TS_RS_EXPORT_DIR"))
        }
    }

    /// Resolve the codegen target from an explicit configuration value.
    /// `None` uses an ephemeral directory; the canonical drift gate passes
    /// `TS_RS_EXPORT_DIR` so its checked-in output is regenerated in place.
    fn resolve_export_directory(configured: Option<OsString>) -> ExportDirectory {
        match configured {
            Some(dir) => ExportDirectory {
                path: PathBuf::from(dir),
                temporary: false,
            },
            None => ExportDirectory {
                path: std::env::temp_dir().join(format!(
                    "factory-stage-telemetry-{}-{}",
                    std::process::id(),
                    uuid::Uuid::new_v4()
                )),
                temporary: true,
            },
        }
    }

    impl Drop for ExportDirectory {
        fn drop(&mut self) {
            if self.temporary {
                let _ = std::fs::remove_dir_all(&self.path);
            }
        }
    }

    fn repository_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("factory-native is a crate inside the repository")
            .to_path_buf()
    }

    /// Interpret a relative default the way Cargo does: relative to the
    /// package root, which is the test process working directory.
    fn absolute(path: &Path) -> PathBuf {
        std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
    }

    fn write_stage_telemetry_bindings(dir: &Path) {
        let path = dir.join("stageTelemetry.ts");
        let cfg = Config::default();
        let mut output = String::from(
            "// @generated by the repository ts-rs codegen test from\n// native/src/stage_telemetry.rs. Do not edit.\n// Regenerate with scripts/ci/check-stage-telemetry-generated.sh.\n\n",
        );
        for declaration in [
            Stage::decl(&cfg),
            StageStatus::decl(&cfg),
            StageCause::decl(&cfg),
            WaitTarget::decl(&cfg),
            UsageCoverage::decl(&cfg),
            TimingBasis::decl(&cfg),
            TelemetryCoverage::decl(&cfg),
            CoverageReason::decl(&cfg),
            UsageAttribution::decl(&cfg),
            CleanupState::decl(&cfg),
            StageUsage::decl(&cfg),
            StageTelemetry::decl(&cfg),
            RecoveryHoldTelemetry::decl(&cfg),
            RecoveryTelemetry::decl(&cfg),
            CampaignStageTelemetry::decl(&cfg),
        ] {
            output.push_str("export ");
            output.push_str(&declaration);
            output.push_str("\n\n");
        }
        let body = output
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n");
        let normalized = format!("{}\n", body.trim_end());
        std::fs::create_dir_all(dir).expect("create bindings directory");
        std::fs::write(path, normalized).expect("write stage telemetry bindings");
    }
}
