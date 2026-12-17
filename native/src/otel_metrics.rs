//! Bounded aggregate cache for observed stage metrics.
//!
//! One entry represents the latest observed snapshot for one Campaign. Repeating
//! the same ledger sequence is a no-op; a newer ledger sequence replaces the old
//! contribution. Eviction and restart lower coverage instead of inventing a
//! Factory-wide total. The DB/event ledger remains authoritative.

use std::collections::{BTreeMap, VecDeque};

use crate::{
    otel_signals::{self, StageSpanSignal},
    stage_telemetry::{CampaignStageTelemetry, TelemetryCoverage},
};

pub const MAX_CAMPAIGNS: usize = 4_096;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct OutcomeKey {
    pub stage: &'static str,
    pub status: &'static str,
    pub cause: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct WaitKey {
    pub stage: &'static str,
    pub wait: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UsageKey {
    pub stage: &'static str,
    pub attribution: &'static str,
    pub coverage: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TimingKey {
    pub stage: &'static str,
    pub timing: &'static str,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageAggregate {
    pub calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
    pub unknown_calls: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimingAggregate {
    pub observations: u64,
    pub duration_ms_sum: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AggregateSnapshot {
    pub observed_campaigns: usize,
    pub evicted_campaigns: u64,
    pub scope_coverage: TelemetryCoverage,
    pub population_coverage: TelemetryCoverage,
    pub outcomes: BTreeMap<OutcomeKey, u64>,
    pub waits: BTreeMap<WaitKey, u64>,
    pub retries: BTreeMap<&'static str, u64>,
    pub usage: BTreeMap<UsageKey, UsageAggregate>,
    pub timing: BTreeMap<TimingKey, TimingAggregate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CampaignEntry {
    ledger_sequence: i64,
    coverage: TelemetryCoverage,
    stages: Vec<StageSpanSignal>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObservedMetrics {
    entries: BTreeMap<String, CampaignEntry>,
    order: VecDeque<String>,
    evicted: u64,
}

impl ObservedMetrics {
    /// Insert or replace one Campaign's latest observed snapshot. Equal or
    /// older ledger sequences are no-ops so a repeated GET cannot amplify.
    pub fn upsert(&mut self, view: &CampaignStageTelemetry) -> bool {
        let existing = self.entries.get(&view.campaign_id);
        if existing.is_some_and(|entry| entry.ledger_sequence >= view.ledger_sequence) {
            return false;
        }
        let signals = otel_signals::project(view);
        let entry = CampaignEntry {
            ledger_sequence: view.ledger_sequence,
            coverage: view.coverage,
            stages: signals.stages,
        };
        if self
            .entries
            .insert(view.campaign_id.clone(), entry)
            .is_none()
        {
            self.order.push_back(view.campaign_id.clone());
        }
        while self.order.len() > MAX_CAMPAIGNS {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
                self.evicted = self.evicted.saturating_add(1);
            }
        }
        true
    }

    pub fn snapshot(&self) -> AggregateSnapshot {
        let mut outcomes = BTreeMap::new();
        let mut waits = BTreeMap::new();
        let mut retries = BTreeMap::new();
        let mut usage: BTreeMap<UsageKey, UsageAggregate> = BTreeMap::new();
        let mut timing: BTreeMap<TimingKey, TimingAggregate> = BTreeMap::new();
        for entry in self.entries.values() {
            for stage in &entry.stages {
                *outcomes
                    .entry(OutcomeKey {
                        stage: stage.stage,
                        status: stage.status,
                        cause: stage.cause,
                    })
                    .or_insert(0) += 1;
                if stage.wait != "NONE" {
                    *waits
                        .entry(WaitKey {
                            stage: stage.stage,
                            wait: stage.wait,
                        })
                        .or_insert(0) += 1;
                }
                *retries.entry(stage.stage).or_insert(0) += u64::from(stage.retries);
                let aggregate = usage
                    .entry(UsageKey {
                        stage: stage.stage,
                        attribution: stage.attribution,
                        coverage: stage.usage_coverage,
                    })
                    .or_default();
                aggregate.calls = aggregate.calls.saturating_add(stage.usage_calls);
                aggregate.input_tokens = aggregate.input_tokens.saturating_add(stage.input_tokens);
                aggregate.output_tokens =
                    aggregate.output_tokens.saturating_add(stage.output_tokens);
                aggregate.cost_micros = aggregate.cost_micros.saturating_add(stage.cost_micros);
                if stage.usage_coverage == "UNKNOWN" {
                    aggregate.unknown_calls =
                        aggregate.unknown_calls.saturating_add(stage.usage_calls);
                }
                if let Some(duration) = stage.elapsed_ms {
                    let aggregate = timing
                        .entry(TimingKey {
                            stage: stage.stage,
                            timing: stage.timing_basis,
                        })
                        .or_default();
                    aggregate.observations = aggregate.observations.saturating_add(1);
                    aggregate.duration_ms_sum = aggregate.duration_ms_sum.saturating_add(duration);
                }
            }
        }
        let scope_coverage = self.coverage();
        let population_coverage = if self.evicted > 0 {
            TelemetryCoverage::Partial
        } else {
            TelemetryCoverage::Unknown
        };
        AggregateSnapshot {
            observed_campaigns: self.entries.len(),
            evicted_campaigns: self.evicted,
            scope_coverage,
            population_coverage,
            outcomes,
            waits,
            retries,
            usage,
            timing,
        }
    }

    fn coverage(&self) -> TelemetryCoverage {
        if self.entries.is_empty() {
            return TelemetryCoverage::Unknown;
        }
        if self.evicted > 0
            || self
                .entries
                .values()
                .any(|entry| entry.coverage != TelemetryCoverage::Complete)
        {
            TelemetryCoverage::Partial
        } else {
            TelemetryCoverage::Complete
        }
    }

    pub fn observed_campaigns(&self) -> usize {
        self.entries.len()
    }
}

/// Convert the aggregate cache into bounded gauge samples. `reads` is emitted
/// separately by the sink for each genuine read.
pub fn samples(snapshot: &AggregateSnapshot) -> Vec<crate::otel_signals::MetricSample> {
    use crate::otel_signals::{
        METRIC_COST_MICROS, METRIC_DURATION, METRIC_EVICTED_CAMPAIGNS, METRIC_INPUT_TOKENS,
        METRIC_OBSERVED_CAMPAIGNS, METRIC_OUTCOMES, METRIC_OUTPUT_TOKENS, METRIC_RETRIES,
        METRIC_USAGE, METRIC_WAIT, MetricSample,
    };
    let mut samples = Vec::new();
    samples.push(MetricSample {
        name: METRIC_OBSERVED_CAMPAIGNS,
        value: snapshot.observed_campaigns as f64,
        labels: vec![
            ("scope_coverage", coverage_code(snapshot.scope_coverage)),
            (
                "population_coverage",
                coverage_code(snapshot.population_coverage),
            ),
        ],
    });
    samples.push(MetricSample {
        name: METRIC_EVICTED_CAMPAIGNS,
        value: snapshot.evicted_campaigns as f64,
        labels: vec![
            ("scope_coverage", coverage_code(snapshot.scope_coverage)),
            (
                "population_coverage",
                coverage_code(snapshot.population_coverage),
            ),
        ],
    });
    for (key, value) in &snapshot.outcomes {
        samples.push(MetricSample {
            name: METRIC_OUTCOMES,
            value: *value as f64,
            labels: vec![
                ("stage", key.stage),
                ("status", key.status),
                ("cause", key.cause),
            ],
        });
    }
    for (key, value) in &snapshot.waits {
        samples.push(MetricSample {
            name: METRIC_WAIT,
            value: *value as f64,
            labels: vec![("stage", key.stage), ("wait", key.wait)],
        });
    }
    for (stage, value) in &snapshot.retries {
        samples.push(MetricSample {
            name: METRIC_RETRIES,
            value: *value as f64,
            labels: vec![("stage", stage)],
        });
    }
    for (key, value) in &snapshot.timing {
        if value.observations > 0 {
            samples.push(MetricSample {
                name: METRIC_DURATION,
                value: value.duration_ms_sum as f64 / value.observations as f64,
                labels: vec![("stage", key.stage), ("timing_basis", key.timing)],
            });
        }
    }
    for (key, value) in &snapshot.usage {
        samples.push(MetricSample {
            name: METRIC_USAGE,
            value: value.calls as f64,
            labels: vec![
                ("stage", key.stage),
                ("attribution", key.attribution),
                ("coverage", key.coverage),
            ],
        });
        for (name, amount) in [
            (METRIC_INPUT_TOKENS, value.input_tokens),
            (METRIC_OUTPUT_TOKENS, value.output_tokens),
            (METRIC_COST_MICROS, value.cost_micros),
        ] {
            samples.push(MetricSample {
                name,
                value: amount as f64,
                labels: vec![("stage", key.stage), ("coverage", key.coverage)],
            });
        }
    }
    samples
}

fn coverage_code(coverage: TelemetryCoverage) -> &'static str {
    match coverage {
        TelemetryCoverage::Complete => "COMPLETE",
        TelemetryCoverage::Partial => "PARTIAL",
        TelemetryCoverage::Unknown => "UNKNOWN",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage_telemetry::{
        RawStage, RecoveryTelemetry, Stage, StageExpectation, StageUsage, project as project_stage,
    };

    pub(crate) fn view(campaign: &str, ledger: i64, gate_status: &str) -> CampaignStageTelemetry {
        let mut gate = RawStage::new(Stage::Gate, StageExpectation::Required);
        gate.records = 1;
        gate.source_status = Some(gate_status.into());
        gate.accepted = gate_status == "ACCEPTED";
        gate.finished_at = Some("2026-11-24T10:00:06Z".into());
        let mut view = project_stage(
            campaign,
            "action",
            None,
            None,
            "AUTHORIZED",
            vec![gate],
            RecoveryTelemetry::default(),
        );
        view.ledger_sequence = ledger;
        view
    }

    #[test]
    fn two_campaigns_aggregate_without_id_labels() {
        let mut metrics = ObservedMetrics::default();
        assert!(metrics.upsert(&view("campaign-a", 10, "ACCEPTED")));
        assert!(metrics.upsert(&view("campaign-b", 10, "ACCEPTED")));
        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.observed_campaigns, 2);
        let key = OutcomeKey {
            stage: "GATE",
            status: "SUCCEEDED",
            cause: "NONE",
        };
        assert_eq!(snapshot.outcomes.get(&key), Some(&2));
        assert!(!format!("{snapshot:?}").contains("campaign-a"));
    }

    #[test]
    fn newer_ledger_replaces_old_status_and_repeat_is_noop() {
        let mut metrics = ObservedMetrics::default();
        assert!(metrics.upsert(&view("campaign", 10, "REPAIR_REQUIRED")));
        assert!(metrics.upsert(&view("campaign", 11, "ACCEPTED")));
        assert!(!metrics.upsert(&view("campaign", 11, "ACCEPTED")));
        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.observed_campaigns, 1);
        assert!(!snapshot.outcomes.contains_key(&OutcomeKey {
            stage: "GATE",
            status: "FAILED",
            cause: "QUALITY_REPAIR_REQUIRED",
        }));
        assert_eq!(
            snapshot.outcomes.get(&OutcomeKey {
                stage: "GATE",
                status: "SUCCEEDED",
                cause: "NONE",
            }),
            Some(&1)
        );
    }

    #[test]
    fn unknown_usage_is_not_a_known_zero_subtotal() {
        let mut lead = RawStage::new(Stage::Lead, StageExpectation::Required);
        lead.records = 1;
        lead.source_status = Some("ASSESSING".into());
        lead.usage = StageUsage::observed(false);
        let mut view = project_stage(
            "campaign",
            "action",
            None,
            None,
            "ASSESSING",
            vec![lead],
            RecoveryTelemetry::default(),
        );
        view.ledger_sequence = 1;
        let mut metrics = ObservedMetrics::default();
        metrics.upsert(&view);
        let snapshot = metrics.snapshot();
        let usage = snapshot
            .usage
            .iter()
            .find(|(key, _)| key.stage == "LEAD")
            .map(|(_, value)| value)
            .expect("lead usage");
        assert_eq!(usage.calls, 0);
        assert_eq!(usage.input_tokens, 0);
        assert_eq!(usage.unknown_calls, 0);
        assert_eq!(snapshot.scope_coverage, TelemetryCoverage::Partial);
        assert_eq!(snapshot.population_coverage, TelemetryCoverage::Unknown);
    }

    #[test]
    fn restart_and_truncation_report_partial_unknown_without_fake_total() {
        let mut metrics = ObservedMetrics::default();
        assert_eq!(
            metrics.snapshot().scope_coverage,
            TelemetryCoverage::Unknown
        );
        let mut first = view("campaign-a", 1, "ACCEPTED");
        first.coverage = TelemetryCoverage::Complete;
        assert!(metrics.upsert(&first));
        assert_eq!(
            metrics.snapshot().scope_coverage,
            TelemetryCoverage::Complete
        );
        first.coverage = TelemetryCoverage::Partial;
        first.ledger_sequence = 2;
        assert!(metrics.upsert(&first));
        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.scope_coverage, TelemetryCoverage::Partial);
        assert_eq!(snapshot.observed_campaigns, 1);
        assert_eq!(snapshot.evicted_campaigns, 0);
    }

    #[test]
    fn eviction_lowers_coverage_instead_of_inventing_a_total() {
        let mut metrics = ObservedMetrics::default();
        for index in 0..=MAX_CAMPAIGNS {
            assert!(metrics.upsert(&view(&format!("campaign-{index}"), 1, "ACCEPTED")));
        }
        let snapshot = metrics.snapshot();
        assert_eq!(snapshot.observed_campaigns, MAX_CAMPAIGNS);
        assert_eq!(snapshot.evicted_campaigns, 1);
        assert_eq!(snapshot.scope_coverage, TelemetryCoverage::Partial);
        assert_eq!(snapshot.population_coverage, TelemetryCoverage::Partial);
    }
}
