//! Minimal deterministic multi-stack fixture evaluation harness.
//!
//! This module measures fixture-defined outcomes for scaffolding versus a
//! baseline across Cargo, Node, Python, Go and generic project stacks. The
//! fixture data is deterministic test/design evidence, never live provider or
//! real-agent inference. Walls, tokens and cost are observed telemetry; no
//! productivity cap is derived or enforced from them.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const FIXTURE_MATRIX_SCHEMA_VERSION: u32 = 1;
pub const FIXTURE_MATRIX_JSON: &str = include_str!("../fixtures/multi-stack-fixture-evals.json");
pub const MAX_FIXTURES: usize = 64;
pub const MAX_FIXTURE_TEXT_CHARS: usize = 1_000;
pub const MAX_METRIC_TECHNICAL_BOUND: u64 = 1_000_000_000_000_000;
pub const LIVE_PROVIDER_STATUS: &str = "NOT_TESTED";
pub const FIXTURE_ONLY_PROVENANCE: &str = "DETERMINISTIC_FIXTURE_NOT_LIVE_PROVIDER";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixtureEvalError {
    Invalid(String),
    CorpusDigestMismatch,
}

impl std::fmt::Display for FixtureEvalError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(detail) => write!(formatter, "invalid fixture evaluation: {detail}"),
            Self::CorpusDigestMismatch => {
                formatter.write_str("fixture evaluation corpus digest mismatch")
            }
        }
    }
}

impl std::error::Error for FixtureEvalError {}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn valid_text(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.chars().count() <= max && !value.chars().any(char::is_control)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EvalMetrics {
    pub accepted_delivery: bool,
    pub repair_cycles: u64,
    pub interventions: u64,
    pub wall_time_ms: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
}

impl EvalMetrics {
    pub fn validate(&self, label: &str) -> Result<(), FixtureEvalError> {
        for (name, value) in [
            ("repairCycles", self.repair_cycles),
            ("interventions", self.interventions),
            ("wallTimeMs", self.wall_time_ms),
            ("inputTokens", self.input_tokens),
            ("outputTokens", self.output_tokens),
            ("costMicros", self.cost_micros),
        ] {
            if value > MAX_METRIC_TECHNICAL_BOUND {
                return Err(FixtureEvalError::Invalid(format!(
                    "{label} metric {name} exceeds the technical storage bound"
                )));
            }
        }
        Ok(())
    }

    pub fn total_tokens(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FixtureDefinition {
    pub id: String,
    pub stack: String,
    pub objective: String,
    pub baseline: EvalMetrics,
    pub scaffold: EvalMetrics,
}

impl FixtureDefinition {
    pub fn validate(&self) -> Result<(), FixtureEvalError> {
        if !valid_text(&self.id, 128)
            || self
                .id
                .chars()
                .any(|character| character.is_whitespace() || !character.is_ascii())
        {
            return Err(FixtureEvalError::Invalid(
                "fixture id must be a bounded ASCII token".into(),
            ));
        }
        if !valid_text(&self.stack, 64)
            || self
                .stack
                .chars()
                .any(|character| character.is_whitespace() || !character.is_ascii())
        {
            return Err(FixtureEvalError::Invalid(
                "fixture stack must be a bounded token".into(),
            ));
        }
        if !valid_text(&self.objective, MAX_FIXTURE_TEXT_CHARS) {
            return Err(FixtureEvalError::Invalid(
                "fixture objective is empty or out of bounds".into(),
            ));
        }
        self.baseline.validate("baseline")?;
        self.scaffold.validate("scaffold")?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FixtureCorpus {
    pub schema_version: u32,
    pub corpus_id: String,
    pub fixture_only: bool,
    pub source: String,
    pub fixtures: Vec<FixtureDefinition>,
}

impl FixtureCorpus {
    pub fn validate(&self) -> Result<(), FixtureEvalError> {
        if self.schema_version != FIXTURE_MATRIX_SCHEMA_VERSION {
            return Err(FixtureEvalError::Invalid(
                "unsupported fixture corpus schemaVersion".into(),
            ));
        }
        if !valid_text(&self.corpus_id, 128) || !valid_text(&self.source, 500) {
            return Err(FixtureEvalError::Invalid(
                "fixture corpus identity or source is invalid".into(),
            ));
        }
        if !self.fixture_only {
            return Err(FixtureEvalError::Invalid(
                "fixture corpus must be explicitly fixtureOnly".into(),
            ));
        }
        if self.fixtures.is_empty() || self.fixtures.len() > MAX_FIXTURES {
            return Err(FixtureEvalError::Invalid(
                "fixture count is outside the allowed bounds".into(),
            ));
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut stacks = std::collections::BTreeSet::new();
        for fixture in &self.fixtures {
            fixture.validate()?;
            if !ids.insert(fixture.id.as_str()) {
                return Err(FixtureEvalError::Invalid(
                    "fixture ids must be unique".into(),
                ));
            }
            stacks.insert(fixture.stack.as_str());
        }
        if stacks.len() < 4 {
            return Err(FixtureEvalError::Invalid(
                "multi-stack fixture corpus requires at least four distinct stacks".into(),
            ));
        }
        Ok(())
    }
}

pub fn corpus() -> Result<FixtureCorpus, FixtureEvalError> {
    let corpus: FixtureCorpus = serde_json::from_str(FIXTURE_MATRIX_JSON)
        .map_err(|error| FixtureEvalError::Invalid(error.to_string()))?;
    corpus.validate()?;
    Ok(corpus)
}

pub fn corpus_sha256() -> String {
    sha256_hex(FIXTURE_MATRIX_JSON.as_bytes())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EvalDeltas {
    pub accepted_delivery_difference: i64,
    pub repair_cycles_delta: i64,
    pub interventions_delta: i64,
    pub wall_time_ms_delta: i64,
    pub total_tokens_delta: i64,
    pub cost_micros_delta: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FixtureComparison {
    pub fixture_id: String,
    pub stack: String,
    pub baseline: EvalMetrics,
    pub scaffold: EvalMetrics,
    pub deltas: EvalDeltas,
    pub fixture_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EvalTotals {
    pub fixtures: u32,
    pub baseline_accepted_delivery: u32,
    pub scaffold_accepted_delivery: u32,
    pub baseline_repair_cycles: u64,
    pub scaffold_repair_cycles: u64,
    pub baseline_interventions: u64,
    pub scaffold_interventions: u64,
    pub baseline_wall_time_ms: u64,
    pub scaffold_wall_time_ms: u64,
    pub baseline_total_tokens: u64,
    pub scaffold_total_tokens: u64,
    pub baseline_cost_micros: u64,
    pub scaffold_cost_micros: u64,
}

impl EvalTotals {
    pub fn baseline_total_tokens(&self) -> u64 {
        self.baseline_total_tokens
    }

    pub fn scaffold_total_tokens(&self) -> u64 {
        self.scaffold_total_tokens
    }
}

#[derive(Serialize)]
struct CanonicalReport<'a> {
    schema_version: u32,
    corpus_id: &'a str,
    corpus_sha256: &'a str,
    run_id: &'a str,
    created_at: &'a str,
    fixture_only: bool,
    live_provider: &'a str,
    productivity_caps_applied: bool,
    fixtures: &'a [FixtureComparison],
    totals: &'a EvalTotals,
    summary: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FixtureMatrixReport {
    pub schema_version: u32,
    pub corpus_id: String,
    pub corpus_sha256: String,
    pub run_id: String,
    pub created_at: String,
    pub fixture_only: bool,
    pub live_provider: String,
    pub productivity_caps_applied: bool,
    pub fixtures: Vec<FixtureComparison>,
    pub totals: EvalTotals,
    pub summary: String,
    pub digest: String,
}

impl FixtureMatrixReport {
    pub fn compute_digest(&self) -> String {
        let canonical = CanonicalReport {
            schema_version: self.schema_version,
            corpus_id: &self.corpus_id,
            corpus_sha256: &self.corpus_sha256,
            run_id: &self.run_id,
            created_at: &self.created_at,
            fixture_only: self.fixture_only,
            live_provider: &self.live_provider,
            productivity_caps_applied: self.productivity_caps_applied,
            fixtures: &self.fixtures,
            totals: &self.totals,
            summary: &self.summary,
        };
        sha256_hex(&serde_json::to_vec(&canonical).unwrap_or_default())
    }

    pub fn seal(mut self) -> Self {
        self.digest = self.compute_digest();
        self
    }

    pub fn validate(&self) -> Result<(), FixtureEvalError> {
        if self.schema_version != FIXTURE_MATRIX_SCHEMA_VERSION
            || !valid_text(&self.run_id, 128)
            || !valid_text(&self.corpus_id, 128)
            || !valid_text(&self.summary, 1_000)
            || self.corpus_sha256.len() != 64
            || self.digest.len() != 64
            || self.digest != self.compute_digest()
        {
            return Err(FixtureEvalError::Invalid(
                "report identity or digest is invalid".into(),
            ));
        }
        if !self.fixture_only || self.live_provider != LIVE_PROVIDER_STATUS {
            return Err(FixtureEvalError::Invalid(
                "fixture report must be labelled fixture-only and live provider NOT_TESTED".into(),
            ));
        }
        if self.productivity_caps_applied {
            return Err(FixtureEvalError::Invalid(
                "fixture evaluation must not apply productivity caps".into(),
            ));
        }
        if self.fixtures.is_empty() || self.fixtures.len() != self.totals.fixtures as usize {
            return Err(FixtureEvalError::Invalid(
                "report fixture count does not match totals".into(),
            ));
        }
        for fixture in &self.fixtures {
            fixture.baseline.validate("report baseline")?;
            fixture.scaffold.validate("report scaffold")?;
            if !fixture.fixture_only {
                return Err(FixtureEvalError::Invalid(
                    "fixture comparison must be fixtureOnly".into(),
                ));
            }
        }
        Ok(())
    }
}

fn difference(scaffold: u64, baseline: u64) -> i64 {
    let scaffold = i128::from(scaffold);
    let baseline = i128::from(baseline);
    i64::try_from(scaffold - baseline).unwrap_or(if scaffold >= baseline {
        i64::MAX
    } else {
        i64::MIN
    })
}

/// Run the deterministic multi-stack fixture comparison. The caller supplies a
/// run id/timestamp so Core persistence and tests remain reproducible.
pub fn run_fixture_matrix(
    run_id: &str,
    created_at: &str,
) -> Result<FixtureMatrixReport, FixtureEvalError> {
    if !valid_text(run_id, 128) || !valid_text(created_at, 64) {
        return Err(FixtureEvalError::Invalid(
            "fixture evaluation run id or timestamp is invalid".into(),
        ));
    }
    let corpus = corpus()?;
    let corpus_sha256 = corpus_sha256();
    let mut comparisons = Vec::with_capacity(corpus.fixtures.len());
    let mut totals = EvalTotals {
        fixtures: corpus.fixtures.len() as u32,
        baseline_accepted_delivery: 0,
        scaffold_accepted_delivery: 0,
        baseline_repair_cycles: 0,
        scaffold_repair_cycles: 0,
        baseline_interventions: 0,
        scaffold_interventions: 0,
        baseline_wall_time_ms: 0,
        scaffold_wall_time_ms: 0,
        baseline_total_tokens: 0,
        scaffold_total_tokens: 0,
        baseline_cost_micros: 0,
        scaffold_cost_micros: 0,
    };
    for fixture in &corpus.fixtures {
        if fixture.baseline.accepted_delivery {
            totals.baseline_accepted_delivery = totals.baseline_accepted_delivery.saturating_add(1);
        }
        if fixture.scaffold.accepted_delivery {
            totals.scaffold_accepted_delivery = totals.scaffold_accepted_delivery.saturating_add(1);
        }
        totals.baseline_repair_cycles = totals
            .baseline_repair_cycles
            .saturating_add(fixture.baseline.repair_cycles);
        totals.scaffold_repair_cycles = totals
            .scaffold_repair_cycles
            .saturating_add(fixture.scaffold.repair_cycles);
        totals.baseline_interventions = totals
            .baseline_interventions
            .saturating_add(fixture.baseline.interventions);
        totals.scaffold_interventions = totals
            .scaffold_interventions
            .saturating_add(fixture.scaffold.interventions);
        totals.baseline_wall_time_ms = totals
            .baseline_wall_time_ms
            .saturating_add(fixture.baseline.wall_time_ms);
        totals.scaffold_wall_time_ms = totals
            .scaffold_wall_time_ms
            .saturating_add(fixture.scaffold.wall_time_ms);
        let baseline_tokens = fixture.baseline.total_tokens();
        let scaffold_tokens = fixture.scaffold.total_tokens();
        totals.baseline_total_tokens = totals.baseline_total_tokens.saturating_add(baseline_tokens);
        totals.scaffold_total_tokens = totals.scaffold_total_tokens.saturating_add(scaffold_tokens);
        totals.baseline_cost_micros = totals
            .baseline_cost_micros
            .saturating_add(fixture.baseline.cost_micros);
        totals.scaffold_cost_micros = totals
            .scaffold_cost_micros
            .saturating_add(fixture.scaffold.cost_micros);
        comparisons.push(FixtureComparison {
            fixture_id: fixture.id.clone(),
            stack: fixture.stack.clone(),
            baseline: fixture.baseline.clone(),
            scaffold: fixture.scaffold.clone(),
            deltas: EvalDeltas {
                accepted_delivery_difference: i64::from(fixture.scaffold.accepted_delivery)
                    - i64::from(fixture.baseline.accepted_delivery),
                repair_cycles_delta: difference(
                    fixture.scaffold.repair_cycles,
                    fixture.baseline.repair_cycles,
                ),
                interventions_delta: difference(
                    fixture.scaffold.interventions,
                    fixture.baseline.interventions,
                ),
                wall_time_ms_delta: difference(
                    fixture.scaffold.wall_time_ms,
                    fixture.baseline.wall_time_ms,
                ),
                total_tokens_delta: difference(scaffold_tokens, baseline_tokens),
                cost_micros_delta: difference(
                    fixture.scaffold.cost_micros,
                    fixture.baseline.cost_micros,
                ),
            },
            fixture_only: true,
        });
    }
    let summary = format!(
        "{} deterministic fixture stacks compared: scaffold accepted {}/{} vs baseline {}/{}; fixture-only data (live provider {LIVE_PROVIDER_STATUS}); no productivity caps applied",
        totals.fixtures,
        totals.scaffold_accepted_delivery,
        totals.fixtures,
        totals.baseline_accepted_delivery,
        totals.fixtures,
    );
    let report = FixtureMatrixReport {
        schema_version: FIXTURE_MATRIX_SCHEMA_VERSION,
        corpus_id: corpus.corpus_id,
        corpus_sha256,
        run_id: run_id.to_owned(),
        created_at: created_at.to_owned(),
        fixture_only: true,
        live_provider: LIVE_PROVIDER_STATUS.into(),
        productivity_caps_applied: false,
        fixtures: comparisons,
        totals,
        summary,
        digest: String::new(),
    }
    .seal();
    report.validate()?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_corpus_is_valid_multi_stack_and_report_is_reproducible() {
        let corpus = corpus().unwrap();
        assert!(corpus.fixture_only);
        assert!(corpus.fixtures.len() >= 5);
        let stacks = corpus
            .fixtures
            .iter()
            .map(|fixture| fixture.stack.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        for stack in ["cargo", "node", "python", "go", "generic"] {
            assert!(stacks.contains(stack), "missing stack {stack}");
        }
        let first = run_fixture_matrix("run-fixed-1", "2026-12-23T00:00:00Z").unwrap();
        let second = run_fixture_matrix("run-fixed-1", "2026-12-23T00:00:00Z").unwrap();
        assert_eq!(first, second);
        assert_eq!(first.digest, first.compute_digest());
        assert_eq!(first.digest.len(), 64);
        assert_eq!(first.corpus_sha256.len(), 64);
        assert!(first.fixture_only);
        assert_eq!(first.live_provider, "NOT_TESTED");
        assert!(!first.productivity_caps_applied);
        assert_eq!(first.totals.fixtures, 5);
        assert_eq!(first.fixtures.len(), 5);
        assert!(first.fixtures.iter().all(|fixture| fixture.fixture_only));
        assert!(first.totals.scaffold_accepted_delivery > first.totals.baseline_accepted_delivery);
        assert!(first.totals.scaffold_repair_cycles < first.totals.baseline_repair_cycles);
        // Fixture data honestly shows scaffolding can cost more tokens while
        // improving accepted delivery; no productivity cap is inferred.
        assert!(first.totals.scaffold_total_tokens > first.totals.baseline_total_tokens);
    }

    #[test]
    fn malformed_or_tampered_corpus_and_report_fail_closed() {
        let mut invalid: FixtureCorpus = serde_json::from_str(FIXTURE_MATRIX_JSON).unwrap();
        invalid.fixture_only = false;
        assert!(invalid.validate().is_err());
        invalid.fixture_only = true;
        invalid.fixtures[0].baseline.cost_micros = MAX_METRIC_TECHNICAL_BOUND + 1;
        assert!(invalid.validate().is_err());

        let report = run_fixture_matrix("run-fixed-2", "2026-12-23T00:00:00Z").unwrap();
        let mut tampered = report.clone();
        tampered.summary = "changed".into();
        assert!(tampered.validate().is_err());
        let mut capped = report.clone();
        capped.productivity_caps_applied = true;
        let capped = capped.seal();
        assert!(capped.validate().is_err());
        let mut live = report;
        live.live_provider = "PASS".into();
        let live = live.seal();
        assert!(live.validate().is_err());
    }
}
