//! Bounded signal projection for Factory stage telemetry.
//!
//! This module maps the frozen `CampaignStageTelemetry` read model into
//! metric samples and span facts. It is deliberately transport-independent so
//! the SDK meter/tracer adapter can consume it without changing the DTO or
//! reintroducing high-cardinality labels. No model, authority or acceptance is
//! derived here.

use opentelemetry::KeyValue;

use crate::stage_telemetry::{
    CampaignStageTelemetry, CleanupState, Stage, StageCause, StageStatus, StageTelemetry,
    TimingBasis, UsageAttribution, UsageCoverage, WaitTarget,
};

pub const SPAN_PARENT: &str = "factory.campaign.stage_telemetry";
pub const SPAN_STAGE: &str = "factory.stage";
pub const METRIC_OUTCOMES: &str = "factory.stage.outcomes";
pub const METRIC_DURATION: &str = "factory.stage.duration";
pub const METRIC_WAIT: &str = "factory.stage.wait_state";
pub const METRIC_RETRIES: &str = "factory.stage.retries";
pub const METRIC_USAGE: &str = "factory.stage.usage";
pub const METRIC_INPUT_TOKENS: &str = "factory.stage.input_tokens";
pub const METRIC_OUTPUT_TOKENS: &str = "factory.stage.output_tokens";
pub const METRIC_COST_MICROS: &str = "factory.stage.cost_micros";
pub const METRIC_READS: &str = "factory.campaign.stage_telemetry.reads";
pub const METRIC_OBSERVED_CAMPAIGNS: &str = "factory.campaign.observed_campaigns";
pub const METRIC_EVICTED_CAMPAIGNS: &str = "factory.campaign.evicted_campaigns";

/// Deterministic fixture evaluation signals. Labels are bounded stack/arm
/// codes only; run/fixture identity is carried on spans and durable events,
/// never as high-cardinality metric labels.
pub const SPAN_EVAL_MATRIX: &str = "factory.eval.fixture_matrix";
pub const SPAN_EVAL_FIXTURE_ARM: &str = "factory.eval.fixture_arm";
pub const METRIC_EVAL_ACCEPTED: &str = "factory.eval.accepted_delivery";
pub const METRIC_EVAL_REPAIR_CYCLES: &str = "factory.eval.repair_cycles";
pub const METRIC_EVAL_INTERVENTIONS: &str = "factory.eval.interventions";
pub const METRIC_EVAL_WALL_TIME_MS: &str = "factory.eval.wall_time_ms";
pub const METRIC_EVAL_INPUT_TOKENS: &str = "factory.eval.input_tokens";
pub const METRIC_EVAL_OUTPUT_TOKENS: &str = "factory.eval.output_tokens";
pub const METRIC_EVAL_COST_MICROS: &str = "factory.eval.cost_micros";

/// One bounded metric sample. Labels are static enum codes, never IDs or text.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricSample {
    pub name: &'static str,
    pub value: f64,
    pub labels: Vec<(&'static str, &'static str)>,
}

impl MetricSample {
    pub fn attributes(&self) -> Vec<KeyValue> {
        self.labels
            .iter()
            .map(|(key, value)| KeyValue::new(*key, *value))
            .collect()
    }
}

/// One span fact. IDs are trace/log correlation only; no source or prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageSpanSignal {
    pub name: &'static str,
    pub campaign_id: String,
    pub request_id: Option<String>,
    pub stage: &'static str,
    pub status: &'static str,
    pub cause: &'static str,
    pub timing_basis: &'static str,
    pub wait: &'static str,
    pub cleanup: &'static str,
    pub retries: u32,
    pub elapsed_ms: Option<u64>,
    pub attribution: &'static str,
    pub usage_coverage: &'static str,
    pub usage_calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
    pub run_id: Option<String>,
    pub attempt_id: Option<String>,
    pub candidate_id: Option<String>,
    pub ledger_sequence: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignSpanSignal {
    pub name: &'static str,
    pub campaign_id: String,
    pub request_id: Option<String>,
    pub accepted: bool,
    pub coverage: &'static str,
    pub truncated: bool,
    pub ledger_sequence: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CampaignSignals {
    pub campaign: CampaignSpanSignal,
    pub stages: Vec<StageSpanSignal>,
    pub metrics: Vec<MetricSample>,
}

/// Build bounded signal facts from the frozen stage projection.
pub fn project(view: &CampaignStageTelemetry) -> CampaignSignals {
    let campaign = CampaignSpanSignal {
        name: SPAN_PARENT,
        campaign_id: view.campaign_id.clone(),
        request_id: view.request_id.clone(),
        accepted: view.accepted,
        coverage: coverage_code(view.coverage),
        truncated: view.truncated,
        ledger_sequence: view.ledger_sequence,
    };
    let mut stages = Vec::with_capacity(view.stages.len());
    let mut metrics = Vec::with_capacity(view.stages.len() * 5 + 1);
    metrics.push(MetricSample {
        name: METRIC_READS,
        value: 1.0,
        labels: vec![
            ("coverage", coverage_code(view.coverage)),
            ("truncated", if view.truncated { "TRUE" } else { "FALSE" }),
        ],
    });
    for stage in &view.stages {
        stages.push(stage_span(view, stage));
        metrics.push(MetricSample {
            name: METRIC_OUTCOMES,
            value: 1.0,
            labels: vec![
                ("stage", stage_code(stage.stage)),
                ("status", status_code(stage.status)),
                ("cause", cause_code(stage.cause)),
            ],
        });
        if let Some(duration) = stage.duration_ms {
            metrics.push(MetricSample {
                name: METRIC_DURATION,
                value: duration as f64,
                labels: vec![
                    ("stage", stage_code(stage.stage)),
                    ("timing_basis", timing_code(stage.timing_basis)),
                ],
            });
        }
        if stage.wait != crate::stage_telemetry::WaitTarget::None {
            metrics.push(MetricSample {
                name: METRIC_WAIT,
                value: 1.0,
                labels: vec![
                    ("stage", stage_code(stage.stage)),
                    ("wait", wait_code(stage.wait)),
                ],
            });
        }
        metrics.push(MetricSample {
            name: METRIC_RETRIES,
            value: f64::from(stage.retries),
            labels: vec![("stage", stage_code(stage.stage))],
        });
        metrics.push(MetricSample {
            name: METRIC_USAGE,
            value: f64::from(stage.usage.calls),
            labels: vec![
                ("stage", stage_code(stage.stage)),
                ("attribution", attribution_code(stage.usage.attribution)),
                ("coverage", usage_coverage_code(stage.usage.coverage)),
            ],
        });
        for (name, value) in [
            (METRIC_INPUT_TOKENS, stage.usage.input_tokens),
            (METRIC_OUTPUT_TOKENS, stage.usage.output_tokens),
            (METRIC_COST_MICROS, stage.usage.cost_micros),
        ] {
            metrics.push(MetricSample {
                name,
                value: value as f64,
                labels: vec![
                    ("stage", stage_code(stage.stage)),
                    ("coverage", usage_coverage_code(stage.usage.coverage)),
                ],
            });
        }
    }
    CampaignSignals {
        campaign,
        stages,
        metrics,
    }
}

fn stage_span(view: &CampaignStageTelemetry, stage: &StageTelemetry) -> StageSpanSignal {
    StageSpanSignal {
        name: SPAN_STAGE,
        campaign_id: view.campaign_id.clone(),
        request_id: view.request_id.clone(),
        stage: stage_code(stage.stage),
        status: status_code(stage.status),
        cause: cause_code(stage.cause),
        timing_basis: timing_code(stage.timing_basis),
        wait: wait_code(stage.wait),
        cleanup: cleanup_code(stage.cleanup),
        retries: stage.retries,
        elapsed_ms: stage.duration_ms,
        attribution: attribution_code(stage.usage.attribution),
        usage_coverage: usage_coverage_code(stage.usage.coverage),
        usage_calls: u64::from(stage.usage.calls),
        input_tokens: stage.usage.input_tokens,
        output_tokens: stage.usage.output_tokens,
        cost_micros: stage.usage.cost_micros,
        run_id: stage.run_id.clone(),
        attempt_id: stage.attempt_id.clone(),
        candidate_id: stage.candidate_id.clone(),
        ledger_sequence: view.ledger_sequence,
    }
}

pub fn stage_code(stage: Stage) -> &'static str {
    match stage {
        Stage::Request => "REQUEST",
        Stage::Lead => "LEAD",
        Stage::Plan => "PLAN",
        Stage::Environment => "ENVIRONMENT",
        Stage::Authorization => "AUTHORIZATION",
        Stage::Run => "RUN",
        Stage::Attempt => "ATTEMPT",
        Stage::Candidate => "CANDIDATE",
        Stage::Verifier => "VERIFIER",
        Stage::Reviewer => "REVIEWER",
        Stage::Gate => "GATE",
        Stage::Delivery => "DELIVERY",
    }
}

pub fn status_code(status: StageStatus) -> &'static str {
    match status {
        StageStatus::NoRun => "NO_RUN",
        StageStatus::Skipped => "SKIPPED",
        StageStatus::Waiting => "WAITING",
        StageStatus::Running => "RUNNING",
        StageStatus::Succeeded => "SUCCEEDED",
        StageStatus::Failed => "FAILED",
        StageStatus::Blocked => "BLOCKED",
        StageStatus::NotTested => "NOT_TESTED",
        StageStatus::Unknown => "UNKNOWN",
    }
}

pub fn cause_code(cause: StageCause) -> &'static str {
    match cause {
        StageCause::None => "NONE",
        StageCause::NotReached => "NOT_REACHED",
        StageCause::NotRequired => "NOT_REQUIRED",
        StageCause::WaitingForOperator => "WAITING_FOR_OPERATOR",
        StageCause::WaitingForWorker => "WAITING_FOR_WORKER",
        StageCause::WaitingForLease => "WAITING_FOR_LEASE",
        StageCause::WaitingForModel => "WAITING_FOR_MODEL",
        StageCause::WaitingForRecovery => "WAITING_FOR_RECOVERY",
        StageCause::WaitingForExternal => "WAITING_FOR_EXTERNAL",
        StageCause::VerifierPending => "VERIFIER_PENDING",
        StageCause::ReviewerPending => "REVIEWER_PENDING",
        StageCause::GatePending => "GATE_PENDING",
        StageCause::AuthorizationRequired => "AUTHORIZATION_REQUIRED",
        StageCause::PolicyOrSecurityBlocked => "POLICY_OR_SECURITY_BLOCKED",
        StageCause::InfrastructureBlocked => "INFRASTRUCTURE_BLOCKED",
        StageCause::RecoverableImplementationFailure => "RECOVERABLE_IMPLEMENTATION_FAILURE",
        StageCause::RecoverableExecutionFailure => "RECOVERABLE_EXECUTION_FAILURE",
        StageCause::EnvironmentPlanRequired => "ENVIRONMENT_PLAN_REQUIRED",
        StageCause::EnvironmentPlanInvalid => "ENVIRONMENT_PLAN_INVALID",
        StageCause::EnvironmentBuildFailed => "ENVIRONMENT_BUILD_FAILED",
        StageCause::QualityRepairRequired => "QUALITY_REPAIR_REQUIRED",
        StageCause::OracleDefectSuspected => "ORACLE_DEFECT_SUSPECTED",
        StageCause::UnresolvedExternalRecovery => "UNRESOLVED_EXTERNAL_RECOVERY",
        StageCause::ModelOutcomeUnknown => "MODEL_OUTCOME_UNKNOWN",
        StageCause::GateRejected => "GATE_REJECTED",
        StageCause::GateNotTested => "GATE_NOT_TESTED",
        StageCause::OperatorDecisionRequired => "OPERATOR_DECISION_REQUIRED",
        StageCause::Cancelled => "CANCELLED",
        StageCause::Reverted => "REVERTED",
        StageCause::UnspecifiedFailure => "UNSPECIFIED_FAILURE",
        StageCause::InconsistentRecord => "INCONSISTENT_RECORD",
        StageCause::TruncatedRecords => "TRUNCATED_RECORDS",
    }
}

pub fn wait_code(wait: WaitTarget) -> &'static str {
    match wait {
        WaitTarget::None => "NONE",
        WaitTarget::Operator => "OPERATOR",
        WaitTarget::Worker => "WORKER",
        WaitTarget::Lease => "LEASE",
        WaitTarget::Model => "MODEL",
        WaitTarget::Recovery => "RECOVERY",
        WaitTarget::External => "EXTERNAL",
    }
}

pub fn cleanup_code(cleanup: CleanupState) -> &'static str {
    match cleanup {
        CleanupState::NotApplicable => "NOT_APPLICABLE",
        CleanupState::Confirmed => "CONFIRMED",
        CleanupState::Pending => "PENDING",
        CleanupState::Unconfirmed => "UNCONFIRMED",
    }
}

pub fn timing_code(timing: TimingBasis) -> &'static str {
    match timing {
        TimingBasis::Record => "RECORD",
        TimingBasis::EventTransition => "EVENT_TRANSITION",
        TimingBasis::Mixed => "MIXED",
        TimingBasis::Unknown => "UNKNOWN",
    }
}

pub fn attribution_code(attribution: UsageAttribution) -> &'static str {
    match attribution {
        UsageAttribution::ProviderFree => "PROVIDER_FREE",
        UsageAttribution::Complete => "COMPLETE",
        UsageAttribution::Incomplete => "INCOMPLETE",
    }
}

pub fn usage_coverage_code(coverage: UsageCoverage) -> &'static str {
    match coverage {
        UsageCoverage::NotApplicable => "NOT_APPLICABLE",
        UsageCoverage::Known => "KNOWN",
        UsageCoverage::Partial => "PARTIAL",
        UsageCoverage::Unknown => "UNKNOWN",
    }
}

pub fn coverage_code(coverage: crate::stage_telemetry::TelemetryCoverage) -> &'static str {
    match coverage {
        crate::stage_telemetry::TelemetryCoverage::Complete => "COMPLETE",
        crate::stage_telemetry::TelemetryCoverage::Partial => "PARTIAL",
        crate::stage_telemetry::TelemetryCoverage::Unknown => "UNKNOWN",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage_telemetry::{
        RawStage, RecoveryTelemetry, StageExpectation, StageUsage, project as project_stage,
    };

    fn accepted_view() -> CampaignStageTelemetry {
        let mut gate = RawStage::new(Stage::Gate, StageExpectation::Required);
        gate.records = 1;
        gate.source_status = Some("ACCEPTED".into());
        gate.accepted = true;
        gate.finished_at = Some("2026-11-24T10:00:06Z".into());
        project_stage(
            "campaign",
            "action",
            None,
            Some("request".into()),
            "AUTHORIZED",
            vec![gate],
            RecoveryTelemetry::default(),
        )
    }

    #[test]
    fn signals_are_bounded_and_preserve_acceptance() {
        let signals = project(&accepted_view());
        assert!(signals.campaign.accepted);
        assert_eq!(signals.campaign.ledger_sequence, 0);
        assert_eq!(signals.stages.len(), 12);
        assert!(
            signals
                .metrics
                .iter()
                .all(|sample| sample.labels.iter().all(|(key, value)| {
                    !matches!(
                        *key,
                        "campaign_id" | "run_id" | "attempt_id" | "candidate_id"
                    ) && !value.contains('/')
                }))
        );
        assert!(
            signals
                .metrics
                .iter()
                .any(|sample| sample.name == METRIC_OUTCOMES
                    && sample.labels.contains(&("stage", "GATE"))
                    && sample.labels.contains(&("status", "SUCCEEDED")))
        );
    }

    #[test]
    fn metric_attributes_are_static_keys_and_codes() {
        let sample = MetricSample {
            name: METRIC_OUTCOMES,
            value: 1.0,
            labels: vec![("stage", "RUN"), ("status", "FAILED")],
        };
        let attributes = sample.attributes();
        assert_eq!(attributes.len(), 2);
        assert_eq!(attributes[0].key, opentelemetry::Key::new("stage"));
    }

    #[test]
    fn unknown_usage_is_not_a_zero_total_claim() {
        let mut stage = RawStage::new(Stage::Lead, StageExpectation::Required);
        stage.records = 1;
        stage.source_status = Some("ASSESSING".into());
        stage.usage = {
            let mut usage = StageUsage::observed(false);
            usage.recompute_coverage();
            usage
        };
        let view = project_stage(
            "campaign",
            "action",
            None,
            None,
            "ASSESSING",
            vec![stage],
            RecoveryTelemetry::default(),
        );
        let signals = project(&view);
        let lead_usage = signals
            .metrics
            .iter()
            .find(|sample| {
                sample.name == METRIC_USAGE && sample.labels.contains(&("stage", "LEAD"))
            })
            .expect("lead usage metric");
        assert!(lead_usage.labels.contains(&("coverage", "UNKNOWN")));
        assert!(lead_usage.labels.contains(&("attribution", "INCOMPLETE")));
    }
}
