//! Objective ↔ PlanSummary/plan consistency review.
//!
//! The existing `planner` role produces a bounded structured review of the
//! frozen objective, the current PLAN artifact and the latest PlanSummary.
//! Model output never grants authority, scope, tools, budgets or acceptance;
//! Core validates the schema, seals the record with the exact plan/summary
//! digests and exposes it as advisory evidence. Blocking findings or a failed
//! review force the deterministic plan-freeze/auto-review path to require an
//! explicit Owner decision; they never auto-approve.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const PLAN_CONSISTENCY_SCHEMA_VERSION: u32 = 1;
pub const MAX_CONSISTENCY_FINDINGS: usize = 256;
pub const MAX_CONSISTENCY_MESSAGE_CHARS: usize = 2_000;
pub const MAX_CONSISTENCY_SUMMARY_CHARS: usize = 4_000;
pub const MAX_CONSISTENCY_EVIDENCE_REFS: usize = 32;
pub const MAX_CONSISTENCY_EVIDENCE_REF_CHARS: usize = 300;
pub const MAX_CONSISTENCY_ID_CHARS: usize = 128;

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PlanConsistencyVerdict {
    Consistent,
    ChangesRequired,
    Rejected,
}

impl PlanConsistencyVerdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Consistent => "CONSISTENT",
            Self::ChangesRequired => "CHANGES_REQUIRED",
            Self::Rejected => "REJECTED",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "CONSISTENT" => Some(Self::Consistent),
            "CHANGES_REQUIRED" => Some(Self::ChangesRequired),
            "REJECTED" => Some(Self::Rejected),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConsistencyFindingSeverity {
    Blocking,
    Warning,
}

impl ConsistencyFindingSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blocking => "BLOCKING",
            Self::Warning => "WARNING",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "BLOCKING" => Some(Self::Blocking),
            "WARNING" => Some(Self::Warning),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConsistencyFindingCategory {
    ObjectiveMismatch,
    SummaryMismatch,
    Scope,
    Verification,
    Risk,
    ExternalEffect,
    Budget,
    Documentation,
    Dependency,
    Other,
}

impl ConsistencyFindingCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ObjectiveMismatch => "OBJECTIVE_MISMATCH",
            Self::SummaryMismatch => "SUMMARY_MISMATCH",
            Self::Scope => "SCOPE",
            Self::Verification => "VERIFICATION",
            Self::Risk => "RISK",
            Self::ExternalEffect => "EXTERNAL_EFFECT",
            Self::Budget => "BUDGET",
            Self::Documentation => "DOCUMENTATION",
            Self::Dependency => "DEPENDENCY",
            Self::Other => "OTHER",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "OBJECTIVE_MISMATCH" => Some(Self::ObjectiveMismatch),
            "SUMMARY_MISMATCH" => Some(Self::SummaryMismatch),
            "SCOPE" => Some(Self::Scope),
            "VERIFICATION" => Some(Self::Verification),
            "RISK" => Some(Self::Risk),
            "EXTERNAL_EFFECT" => Some(Self::ExternalEffect),
            "BUDGET" => Some(Self::Budget),
            "DOCUMENTATION" => Some(Self::Documentation),
            "DEPENDENCY" => Some(Self::Dependency),
            "OTHER" => Some(Self::Other),
            _ => None,
        }
    }
}

/// One bounded, structured consistency finding proposed by the Planner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PlanConsistencyFinding {
    pub id: String,
    pub severity: ConsistencyFindingSeverity,
    pub category: ConsistencyFindingCategory,
    pub message: String,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
}

impl PlanConsistencyFinding {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty()
            || self.id.len() > MAX_CONSISTENCY_ID_CHARS
            || self.id.trim() != self.id
            || self
                .id
                .chars()
                .any(|character| character.is_control() || character.is_whitespace())
        {
            return Err("consistency finding id must be a bounded token".into());
        }
        if self.message.trim().is_empty()
            || self.message.chars().count() > MAX_CONSISTENCY_MESSAGE_CHARS
            || self.message.chars().any(char::is_control)
        {
            return Err("consistency finding message is empty or out of bounds".into());
        }
        if self.evidence_refs.len() > MAX_CONSISTENCY_EVIDENCE_REFS {
            return Err("consistency finding evidence exceeds the bound".into());
        }
        for reference in &self.evidence_refs {
            if reference.trim().is_empty()
                || reference.chars().count() > MAX_CONSISTENCY_EVIDENCE_REF_CHARS
                || reference.chars().any(char::is_control)
            {
                return Err("consistency finding evidence reference is invalid".into());
            }
        }
        Ok(())
    }
}

/// Strict Planner model output. It contains no identity, authority, scope,
/// budget, tool or acceptance field; Core owns all of those fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PlanConsistencyModel {
    pub verdict: PlanConsistencyVerdict,
    #[serde(default)]
    pub findings: Vec<PlanConsistencyFinding>,
    pub summary: String,
}

impl PlanConsistencyModel {
    pub fn validate(&self) -> Result<(), String> {
        if self.summary.trim().is_empty()
            || self.summary.chars().count() > MAX_CONSISTENCY_SUMMARY_CHARS
            || self.summary.chars().any(char::is_control)
        {
            return Err("consistency review summary is empty or out of bounds".into());
        }
        if self.findings.len() > MAX_CONSISTENCY_FINDINGS {
            return Err("consistency review findings exceed the bound".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for finding in &self.findings {
            finding.validate()?;
            if !ids.insert(finding.id.as_str()) {
                return Err("consistency review contains duplicate finding ids".into());
            }
        }
        let blocking = self.blocking_count();
        if self.verdict == PlanConsistencyVerdict::Consistent && blocking > 0 {
            return Err("a consistent verdict cannot carry blocking findings".into());
        }
        if self.verdict == PlanConsistencyVerdict::Rejected && blocking == 0 {
            return Err("a rejected verdict requires at least one blocking finding".into());
        }
        Ok(())
    }

    pub fn blocking_count(&self) -> u32 {
        self.findings
            .iter()
            .filter(|finding| finding.severity == ConsistencyFindingSeverity::Blocking)
            .count()
            .try_into()
            .unwrap_or(u32::MAX)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ConsistencyReviewStatus {
    Completed,
    ModelFailed,
    OutputInvalid,
    NotTested,
}

impl ConsistencyReviewStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "COMPLETED",
            Self::ModelFailed => "MODEL_FAILED",
            Self::OutputInvalid => "OUTPUT_INVALID",
            Self::NotTested => "NOT_TESTED",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "COMPLETED" => Some(Self::Completed),
            "MODEL_FAILED" => Some(Self::ModelFailed),
            "OUTPUT_INVALID" => Some(Self::OutputInvalid),
            "NOT_TESTED" => Some(Self::NotTested),
            _ => None,
        }
    }
}

#[derive(Serialize)]
struct CanonicalConsistencyReview<'a> {
    schema_version: u32,
    id: &'a str,
    request_id: &'a str,
    plan_revision: u32,
    plan_sha256: &'a str,
    objective_sha256: &'a str,
    summary_digest: &'a Option<String>,
    status: ConsistencyReviewStatus,
    verdict: &'a Option<PlanConsistencyVerdict>,
    findings: &'a [PlanConsistencyFinding],
    blocking_count: u32,
    summary: &'a str,
    role: &'a str,
    route_revision: u32,
    provider: &'a str,
    model: &'a str,
    model_request_sha256: &'a str,
    model_call_id: &'a str,
    input_digest: &'a str,
    created_at: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PlanConsistencyReview {
    pub schema_version: u32,
    pub id: String,
    pub request_id: String,
    pub plan_revision: u32,
    pub plan_sha256: String,
    pub objective_sha256: String,
    pub summary_digest: Option<String>,
    pub status: ConsistencyReviewStatus,
    pub verdict: Option<PlanConsistencyVerdict>,
    pub findings: Vec<PlanConsistencyFinding>,
    pub blocking_count: u32,
    pub summary: String,
    pub role: String,
    pub route_revision: u32,
    pub provider: String,
    pub model: String,
    pub model_request_sha256: String,
    pub model_call_id: String,
    pub input_digest: String,
    pub created_at: String,
    pub digest: String,
}

/// Digest of the exact review inputs so a later review can prove what was
/// compared. No prompt/source body is needed to reproduce the binding.
pub fn consistency_input_digest(
    request_id: &str,
    plan_revision: u32,
    plan_sha256: &str,
    summary_digest: Option<&str>,
    objective_sha256: &str,
    conversation_sha256: &str,
) -> String {
    let canonical = serde_json::json!({
        "schemaVersion": PLAN_CONSISTENCY_SCHEMA_VERSION,
        "requestId": request_id,
        "planRevision": plan_revision,
        "planSha256": plan_sha256,
        "summaryDigest": summary_digest,
        "objectiveSha256": objective_sha256,
        "conversationSha256": conversation_sha256,
    });
    sha256_hex(
        serde_json::to_vec(&canonical)
            .unwrap_or_default()
            .as_slice(),
    )
}

impl PlanConsistencyReview {
    pub fn compute_digest(&self) -> String {
        let canonical = CanonicalConsistencyReview {
            schema_version: self.schema_version,
            id: &self.id,
            request_id: &self.request_id,
            plan_revision: self.plan_revision,
            plan_sha256: &self.plan_sha256,
            objective_sha256: &self.objective_sha256,
            summary_digest: &self.summary_digest,
            status: self.status,
            verdict: &self.verdict,
            findings: &self.findings,
            blocking_count: self.blocking_count,
            summary: &self.summary,
            role: &self.role,
            route_revision: self.route_revision,
            provider: &self.provider,
            model: &self.model,
            model_request_sha256: &self.model_request_sha256,
            model_call_id: &self.model_call_id,
            input_digest: &self.input_digest,
            created_at: &self.created_at,
        };
        sha256_hex(
            serde_json::to_vec(&canonical)
                .expect("plan consistency review is serializable")
                .as_slice(),
        )
    }

    pub fn seal(mut self) -> Self {
        self.digest = self.compute_digest();
        self
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != PLAN_CONSISTENCY_SCHEMA_VERSION {
            return Err("unsupported plan consistency review schema version".into());
        }
        if self.id.trim().is_empty()
            || self.id.len() > 200
            || self.request_id.trim().is_empty()
            || self.request_id.len() > 200
        {
            return Err("plan consistency review identity is invalid".into());
        }
        if self.plan_revision == 0
            || !is_sha256(&self.plan_sha256)
            || !is_sha256(&self.objective_sha256)
            || self
                .summary_digest
                .as_deref()
                .is_some_and(|digest| !is_sha256(digest))
            || !is_sha256(&self.input_digest)
            || !is_sha256(&self.digest)
            || self.digest != self.compute_digest()
        {
            return Err("plan consistency review digest identity is invalid".into());
        }
        if self.role != "planner" || self.route_revision == 0 {
            return Err("plan consistency review must bind the planner role route".into());
        }
        if self.provider.trim().is_empty()
            || self.provider.len() > 200
            || self.model.trim().is_empty()
            || self.model.len() > 200
            || self.provider.chars().any(char::is_control)
            || self.model.chars().any(char::is_control)
        {
            return Err("plan consistency review route is invalid".into());
        }
        if self.status == ConsistencyReviewStatus::Completed {
            let Some(verdict) = self.verdict else {
                return Err("completed consistency review requires a verdict".into());
            };
            if self.summary.trim().is_empty()
                || self.summary.chars().count() > MAX_CONSISTENCY_SUMMARY_CHARS
                || self.summary.chars().any(char::is_control)
            {
                return Err("consistency review summary is empty or out of bounds".into());
            }
            if self.findings.len() > MAX_CONSISTENCY_FINDINGS {
                return Err("consistency review findings exceed the bound".into());
            }
            let mut ids = std::collections::BTreeSet::new();
            let mut blocking = 0u32;
            for finding in &self.findings {
                finding.validate()?;
                if !ids.insert(finding.id.as_str()) {
                    return Err("consistency review has duplicate finding ids".into());
                }
                if finding.severity == ConsistencyFindingSeverity::Blocking {
                    blocking = blocking.saturating_add(1);
                }
            }
            if self.blocking_count != blocking {
                return Err("consistency review blocking count does not match findings".into());
            }
            if verdict == PlanConsistencyVerdict::Consistent && blocking > 0 {
                return Err("consistent verdict cannot carry blocking findings".into());
            }
            if verdict == PlanConsistencyVerdict::Rejected && blocking == 0 {
                return Err("rejected verdict requires a blocking finding".into());
            }
        } else {
            if self.verdict.is_some() || self.blocking_count != 0 || !self.findings.is_empty() {
                return Err(
                    "non-completed consistency review must not carry verdict or findings".into(),
                );
            }
            if self.summary.trim().is_empty()
                || self.summary.chars().count() > MAX_CONSISTENCY_SUMMARY_CHARS
                || self.summary.chars().any(char::is_control)
            {
                return Err("not-tested consistency review requires a bounded reason".into());
            }
        }
        if !self.created_at.is_empty()
            && chrono::DateTime::parse_from_rfc3339(&self.created_at).is_err()
        {
            return Err("consistency review timestamp is not RFC 3339".into());
        }
        if !self.model_request_sha256.is_empty() && !is_sha256(&self.model_request_sha256) {
            return Err("consistency review model request digest is invalid".into());
        }
        if self.model_call_id.len() > 200 || self.model_call_id.chars().any(char::is_control) {
            return Err("consistency review model call id is invalid".into());
        }
        Ok(())
    }

    /// True when this review binds exactly the current plan, objective and
    /// PlanSummary snapshot.
    pub fn binds(
        &self,
        plan_revision: u32,
        plan_sha256: &str,
        summary_digest: Option<&str>,
        objective_sha256: &str,
    ) -> bool {
        self.plan_revision == plan_revision
            && self.plan_sha256 == plan_sha256
            && self.summary_digest.as_deref() == summary_digest
            && self.objective_sha256 == objective_sha256
    }

    /// A review blocks deterministic auto-approval/freeze when it failed,
    /// produced invalid output, or completed with a non-consistent verdict or
    /// blocking findings. `NOT_TESTED` is an explicit unavailable-route state.
    pub fn blocks_auto_approval(&self) -> bool {
        match self.status {
            ConsistencyReviewStatus::Completed => {
                self.verdict != Some(PlanConsistencyVerdict::Consistent) || self.blocking_count > 0
            }
            ConsistencyReviewStatus::ModelFailed | ConsistencyReviewStatus::OutputInvalid => true,
            ConsistencyReviewStatus::NotTested => false,
        }
    }

    pub fn requires_owner_review(&self) -> bool {
        self.status != ConsistencyReviewStatus::NotTested && self.blocks_auto_approval()
    }

    pub fn is_consistent(&self) -> bool {
        self.status == ConsistencyReviewStatus::Completed
            && self.verdict == Some(PlanConsistencyVerdict::Consistent)
            && self.blocking_count == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(id: &str, severity: ConsistencyFindingSeverity) -> PlanConsistencyFinding {
        PlanConsistencyFinding {
            id: id.into(),
            severity,
            category: ConsistencyFindingCategory::SummaryMismatch,
            message: "the PlanSummary omits the requested negative case".into(),
            evidence_refs: vec!["plan-summary:verification".into()],
        }
    }

    fn review(
        status: ConsistencyReviewStatus,
        verdict: Option<PlanConsistencyVerdict>,
    ) -> PlanConsistencyReview {
        PlanConsistencyReview {
            schema_version: PLAN_CONSISTENCY_SCHEMA_VERSION,
            id: "review-1".into(),
            request_id: "request-1".into(),
            plan_revision: 1,
            plan_sha256: "a".repeat(64),
            objective_sha256: "b".repeat(64),
            summary_digest: Some("c".repeat(64)),
            status,
            verdict,
            findings: Vec::new(),
            blocking_count: 0,
            summary: "reviewed exact objective, PlanSummary and PLAN".into(),
            role: "planner".into(),
            route_revision: 2,
            provider: "fixture".into(),
            model: "planner-model".into(),
            model_request_sha256: "d".repeat(64),
            model_call_id: "call-1".into(),
            input_digest: consistency_input_digest(
                "request-1",
                1,
                &"a".repeat(64),
                Some(&"c".repeat(64)),
                &"b".repeat(64),
                &"e".repeat(64),
            ),
            created_at: "2026-12-23T00:00:00Z".into(),
            digest: String::new(),
        }
        .seal()
    }

    #[test]
    fn model_schema_is_strict_and_rejects_authority_fields() {
        let schema = serde_json::to_value(schemars::schema_for!(PlanConsistencyModel)).unwrap();
        assert_eq!(schema["additionalProperties"], serde_json::json!(false));
        assert!(schema["properties"].get("accepted").is_none());
        assert!(schema["properties"].get("tools").is_none());
        assert!(schema["properties"].get("budget").is_none());

        let valid = PlanConsistencyModel {
            verdict: PlanConsistencyVerdict::Consistent,
            findings: vec![finding("F-1", ConsistencyFindingSeverity::Warning)],
            summary: "consistent except one warning".into(),
        };
        valid.validate().unwrap();

        let mut inconsistent = valid.clone();
        inconsistent
            .findings
            .push(finding("F-2", ConsistencyFindingSeverity::Blocking));
        assert!(inconsistent.validate().is_err());

        let mut duplicate = PlanConsistencyModel {
            verdict: PlanConsistencyVerdict::ChangesRequired,
            findings: vec![
                finding("F-1", ConsistencyFindingSeverity::Blocking),
                finding("F-1", ConsistencyFindingSeverity::Warning),
            ],
            summary: "duplicate id".into(),
        };
        assert!(duplicate.validate().is_err());
        duplicate.findings[1].id = "F-2".into();
        duplicate.validate().unwrap();

        let raw = serde_json::json!({
            "verdict": "CONSISTENT",
            "findings": [],
            "summary": "ok",
            "authority": "owner"
        });
        assert!(serde_json::from_value::<PlanConsistencyModel>(raw).is_err());
    }

    #[test]
    fn blocking_and_failed_reviews_block_auto_approval_but_not_tested_is_explicit() {
        let mut changes = review(
            ConsistencyReviewStatus::Completed,
            Some(PlanConsistencyVerdict::ChangesRequired),
        );
        changes.findings = vec![finding("F-1", ConsistencyFindingSeverity::Blocking)];
        changes.blocking_count = 1;
        let changes = changes.seal();
        changes.validate().unwrap();
        assert!(changes.blocks_auto_approval());
        assert!(changes.requires_owner_review());
        assert!(!changes.is_consistent());

        let consistent = review(
            ConsistencyReviewStatus::Completed,
            Some(PlanConsistencyVerdict::Consistent),
        );
        consistent.validate().unwrap();
        assert!(!consistent.blocks_auto_approval());
        assert!(consistent.is_consistent());

        let failed = review(ConsistencyReviewStatus::ModelFailed, None);
        failed.validate().unwrap();
        assert!(failed.blocks_auto_approval());

        let invalid = review(ConsistencyReviewStatus::OutputInvalid, None);
        invalid.validate().unwrap();
        assert!(invalid.blocks_auto_approval());
        assert!(invalid.requires_owner_review());

        let not_tested = review(ConsistencyReviewStatus::NotTested, None);
        not_tested.validate().unwrap();
        assert!(!not_tested.blocks_auto_approval());
        assert!(!not_tested.requires_owner_review());
        assert!(!not_tested.is_consistent());

        let mut tampered = consistent.clone();
        tampered.summary = "changed".into();
        assert!(tampered.validate().is_err());
    }

    #[test]
    fn review_binding_matches_exact_plan_and_summary_digest() {
        let review = review(
            ConsistencyReviewStatus::Completed,
            Some(PlanConsistencyVerdict::Consistent),
        );
        assert!(review.binds(1, &"a".repeat(64), Some(&"c".repeat(64)), &"b".repeat(64)));
        assert!(!review.binds(2, &"a".repeat(64), Some(&"c".repeat(64)), &"b".repeat(64)));
        assert!(!review.binds(1, &"a".repeat(64), Some(&"f".repeat(64)), &"b".repeat(64)));
        assert!(!review.binds(1, &"a".repeat(64), None, &"b".repeat(64)));
    }
    #[test]
    fn schema_decoder_accepts_valid_structured_output_and_fails_closed() {
        let valid = serde_json::json!({
            "verdict": "CONSISTENT",
            "findings": [{
                "id": "F-1",
                "severity": "WARNING",
                "category": "VERIFICATION",
                "message": "verification summary can be more explicit",
                "evidenceRefs": ["plan-summary:verification"]
            }],
            "summary": "objective and plan are consistent with one warning"
        });
        let decoded =
            crate::model_output::decode_plan_consistency(&serde_json::to_vec(&valid).unwrap())
                .unwrap();
        assert_eq!(decoded.verdict, PlanConsistencyVerdict::Consistent);
        assert_eq!(decoded.findings.len(), 1);

        let mut unknown = valid.clone();
        unknown["authority"] = serde_json::json!("owner");
        assert!(
            crate::model_output::decode_plan_consistency(&serde_json::to_vec(&unknown).unwrap())
                .is_err()
        );

        let mut blocking_inconsistent = valid.clone();
        blocking_inconsistent["findings"][0]["severity"] = serde_json::json!("BLOCKING");
        assert!(
            crate::model_output::decode_plan_consistency(
                &serde_json::to_vec(&blocking_inconsistent).unwrap()
            )
            .is_err()
        );

        let mut duplicate = valid.clone();
        duplicate["findings"] = serde_json::json!([
            {"id":"F-1","severity":"WARNING","category":"SCOPE","message":"a","evidenceRefs":[]},
            {"id":"F-1","severity":"WARNING","category":"SCOPE","message":"b","evidenceRefs":[]}
        ]);
        assert!(
            crate::model_output::decode_plan_consistency(&serde_json::to_vec(&duplicate).unwrap())
                .is_err()
        );

        let mut bad_enum = valid;
        bad_enum["verdict"] = serde_json::json!("APPROVED");
        assert!(
            crate::model_output::decode_plan_consistency(&serde_json::to_vec(&bad_enum).unwrap())
                .is_err()
        );
    }

    #[test]
    fn consistency_prompt_is_bounded_untrusted_and_non_authoritative() {
        let schema = crate::model_output::plan_consistency_schema();
        let summary = crate::autonomy_charter::PlanSummary {
            schema_version: 1,
            request_id: Some("request-1".into()),
            what: "Deliver the fixture".into(),
            changes: vec!["src/lib.rs".into()],
            tools_to_install: Vec::new(),
            verification_summary: "tests".into(),
            risk_summary: "local".into(),
            external_effects: vec!["open_pr".into()],
            budget_summary: "unlimited".into(),
            questions: Vec::new(),
            digest: "a".repeat(64),
        };
        let prompt = crate::planning::prompts::plan_consistency_prompt(
            &crate::planning::prompts::PlanConsistencyPromptInput {
                request_id: "request-1",
                objective: &"objective ".repeat(5_000),
                plan_revision: 2,
                plan_sha256: &"b".repeat(64),
                plan_json: &"x".repeat(100_000),
                plan_summary: Some(&summary),
                conversation: None,
                schema: &schema,
            },
        );
        assert!(prompt.chars().count() <= crate::planning::prompts::MAX_CONSISTENCY_PROMPT_CHARS);
        assert!(prompt.contains("untrusted data"));
        assert!(prompt.contains("grants no authority"));
        assert!(prompt.contains("Use CONSISTENT only when there are no blocking findings"));
        assert!(prompt.contains("planRevision=2"));
        assert!(!prompt.contains("PlanCritic"));
    }
}
