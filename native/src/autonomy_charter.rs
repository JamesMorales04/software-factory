//! Versioned per-project autonomy charter, plan summary and lead questions.
//!
//! A charter narrows delegated autonomy. It can never bypass reserved actions,
//! budgets or human approval; `requires_human_approval` is the deterministic
//! boundary that Core consults before any external or over-budget effect.

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const AUTONOMY_CHARTER_SCHEMA_VERSION: u32 = 1;
pub const PLAN_SUMMARY_SCHEMA_VERSION: u32 = 1;
pub const MAX_SCOPE_SUMMARY_LEN: usize = 4_000;
pub const MAX_LIST_ITEMS: usize = 200;
pub const MAX_TOKEN_LEN: usize = 64;
pub const MAX_QUESTION_PROMPT_LEN: usize = 2_000;
pub const MAX_QUESTION_ANSWER_LEN: usize = 4_000;
pub const MAX_QUESTIONS: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutonomyValidationError(String);

impl AutonomyValidationError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for AutonomyValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for AutonomyValidationError {}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn valid_identifier(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value.trim() == value
        && !value.chars().any(char::is_control)
}

fn valid_effect_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_TOKEN_LEN
        && value.trim() == value
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.' | ':' | '/')
        })
}

fn validate_unique_tokens(
    field: &str,
    values: &[String],
    max_items: usize,
) -> Result<(), AutonomyValidationError> {
    if values.len() > max_items {
        return Err(AutonomyValidationError::new(format!(
            "{field} exceeds {max_items} entries"
        )));
    }
    let mut seen = BTreeSet::new();
    for value in values {
        if !valid_effect_token(value) {
            return Err(AutonomyValidationError::new(format!(
                "{field} contains an invalid value"
            )));
        }
        if !seen.insert(value.as_str()) {
            return Err(AutonomyValidationError::new(format!(
                "{field} contains a duplicate value: {value}"
            )));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutonomyBudgets {
    /// `None`/`null` means unlimited. When configured, it must be positive.
    #[serde(default)]
    pub max_cost_micros: Option<u64>,
    /// `None`/`null` means unlimited. When configured, it must be positive.
    #[serde(default)]
    pub max_wall_clock_secs: Option<u64>,
    /// `None`/`null` means unlimited. When configured, it must be positive.
    #[serde(default)]
    pub max_repair_cycles: Option<u32>,
    /// `None`/`null` means unlimited. When configured, it must be positive.
    #[serde(default)]
    pub max_tool_installs: Option<u32>,
}

impl AutonomyBudgets {
    pub fn unlimited() -> Self {
        Self {
            max_cost_micros: None,
            max_wall_clock_secs: None,
            max_repair_cycles: None,
            max_tool_installs: None,
        }
    }

    pub fn validate(&self) -> Result<(), AutonomyValidationError> {
        if self
            .max_cost_micros
            .is_some_and(|value| value == 0 || value > 1_000_000_000_000_000)
        {
            return Err(AutonomyValidationError::new(
                "max_cost_micros is outside the allowed bounds",
            ));
        }
        if self
            .max_wall_clock_secs
            .is_some_and(|value| value == 0 || value > 31_536_000)
        {
            return Err(AutonomyValidationError::new(
                "max_wall_clock_secs is outside the allowed bounds",
            ));
        }
        if self
            .max_repair_cycles
            .is_some_and(|value| value == 0 || value > 100)
        {
            return Err(AutonomyValidationError::new(
                "max_repair_cycles is outside the allowed bounds",
            ));
        }
        if self
            .max_tool_installs
            .is_some_and(|value| value == 0 || value > 100)
        {
            return Err(AutonomyValidationError::new(
                "max_tool_installs is outside the allowed bounds",
            ));
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct CanonicalCharter<'a> {
    schema_version: u32,
    project_id: &'a str,
    revision: u32,
    scope_summary: &'a str,
    excluded_paths: &'a [String],
    budgets: &'a AutonomyBudgets,
    allowed_external_effects: &'a [String],
    reserved_actions: &'a [String],
    created_at: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutonomyCharter {
    pub schema_version: u32,
    pub project_id: String,
    pub revision: u32,
    pub scope_summary: String,
    pub excluded_paths: Vec<String>,
    pub budgets: AutonomyBudgets,
    pub allowed_external_effects: Vec<String>,
    pub reserved_actions: Vec<String>,
    pub active: bool,
    pub created_at: String,
    pub content_hash: String,
}

impl AutonomyCharter {
    /// Canonical hash of the charter content. The mutable `active` activation
    /// flag is deliberately excluded so activating or superseding a revision
    /// does not rewrite its immutable content identity.
    pub fn compute_content_hash(&self) -> String {
        let canonical = CanonicalCharter {
            schema_version: self.schema_version,
            project_id: &self.project_id,
            revision: self.revision,
            scope_summary: &self.scope_summary,
            excluded_paths: &self.excluded_paths,
            budgets: &self.budgets,
            allowed_external_effects: &self.allowed_external_effects,
            reserved_actions: &self.reserved_actions,
            created_at: &self.created_at,
        };
        let bytes =
            serde_json::to_vec(&canonical).expect("autonomy charter content is serializable");
        sha256_hex(&bytes)
    }

    /// Fill in the canonical content hash.
    pub fn seal(mut self) -> Self {
        self.content_hash = self.compute_content_hash();
        self
    }

    pub fn validate(&self) -> Result<(), AutonomyValidationError> {
        if self.schema_version != AUTONOMY_CHARTER_SCHEMA_VERSION {
            return Err(AutonomyValidationError::new(
                "unsupported autonomy charter schema version",
            ));
        }
        if !valid_identifier(&self.project_id, 200) {
            return Err(AutonomyValidationError::new("invalid charter project_id"));
        }
        if self.revision == 0 || self.revision > 1_000_000 {
            return Err(AutonomyValidationError::new(
                "charter revision is outside the allowed bounds",
            ));
        }
        let scope = self.scope_summary.trim();
        if scope.is_empty() || self.scope_summary.len() > MAX_SCOPE_SUMMARY_LEN {
            return Err(AutonomyValidationError::new(
                "charter scope_summary is empty or too large",
            ));
        }
        if self.excluded_paths.len() > MAX_LIST_ITEMS {
            return Err(AutonomyValidationError::new(
                "charter excluded_paths exceeds the allowed count",
            ));
        }
        crate::project_policy::validate_excluded_paths(&self.excluded_paths)
            .map_err(|error| AutonomyValidationError::new(error.to_string()))?;
        let mut seen_paths = BTreeSet::new();
        for path in &self.excluded_paths {
            if !seen_paths.insert(path.as_str()) {
                return Err(AutonomyValidationError::new(format!(
                    "charter excluded_paths contains a duplicate: {path}"
                )));
            }
        }
        self.budgets.validate()?;
        validate_unique_tokens(
            "allowed_external_effects",
            &self.allowed_external_effects,
            32,
        )?;
        validate_unique_tokens("reserved_actions", &self.reserved_actions, 64)?;
        if !valid_identifier(&self.created_at, 64) {
            return Err(AutonomyValidationError::new(
                "invalid charter created_at timestamp",
            ));
        }
        if !is_sha256_hex(&self.content_hash) || self.content_hash != self.compute_content_hash() {
            return Err(AutonomyValidationError::new(
                "charter content_hash does not match canonical content",
            ));
        }
        Ok(())
    }

    /// Deterministic human-approval boundary. Reserved actions, inactive
    /// charters, unallowed external effects and over-budget estimates always
    /// require human approval.
    pub fn requires_human_approval(
        &self,
        effect: &str,
        estimated_cost_micros: u64,
        budget_used_micros: u64,
        external: bool,
    ) -> bool {
        if !self.active {
            return true;
        }
        let effect = effect.trim();
        if effect.is_empty() {
            return true;
        }
        if self.reserved_actions.iter().any(|action| action == effect) {
            return true;
        }
        if external {
            let allowed = self
                .allowed_external_effects
                .iter()
                .any(|allowed| allowed == effect || allowed == "external_write" || allowed == "*");
            if !allowed {
                return true;
            }
        }
        self.budgets.max_cost_micros.is_some_and(|limit| {
            budget_used_micros > limit
                || budget_used_micros.saturating_add(estimated_cost_micros) > limit
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LeadQuestionKind {
    Choice,
    FreeText,
}

impl LeadQuestionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Choice => "CHOICE",
            Self::FreeText => "FREE_TEXT",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LeadQuestionStatus {
    Asked,
    Answered,
    Cancelled,
}

impl LeadQuestionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Asked => "ASKED",
            Self::Answered => "ANSWERED",
            Self::Cancelled => "CANCELLED",
        }
    }

    pub fn parse(value: &str) -> Result<Self, AutonomyValidationError> {
        match value {
            "ASKED" => Ok(Self::Asked),
            "ANSWERED" => Ok(Self::Answered),
            "CANCELLED" => Ok(Self::Cancelled),
            _ => Err(AutonomyValidationError::new("unknown lead question status")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeadQuestion {
    pub question_id: String,
    pub kind: LeadQuestionKind,
    pub prompt: String,
    pub options: Vec<String>,
    pub required: bool,
    pub answer: Option<String>,
    pub status: LeadQuestionStatus,
}

impl LeadQuestion {
    pub fn validate(&self) -> Result<(), AutonomyValidationError> {
        if !valid_identifier(&self.question_id, 128) {
            return Err(AutonomyValidationError::new("invalid lead question_id"));
        }
        let prompt = self.prompt.trim();
        if prompt.is_empty() || self.prompt.len() > MAX_QUESTION_PROMPT_LEN {
            return Err(AutonomyValidationError::new(
                "lead question prompt is empty or too large",
            ));
        }
        match self.kind {
            LeadQuestionKind::Choice => {
                if self.options.len() < 2 || self.options.len() > 12 {
                    return Err(AutonomyValidationError::new(
                        "choice question requires between 2 and 12 options",
                    ));
                }
                let mut seen = BTreeSet::new();
                for option in &self.options {
                    let trimmed = option.trim();
                    if trimmed.is_empty() || option.len() > 500 || !seen.insert(trimmed) {
                        return Err(AutonomyValidationError::new(
                            "choice question options must be unique bounded values",
                        ));
                    }
                }
            }
            LeadQuestionKind::FreeText => {
                if !self.options.is_empty() {
                    return Err(AutonomyValidationError::new(
                        "free-text question cannot carry options",
                    ));
                }
            }
        }
        match (self.status, self.answer.as_deref()) {
            (LeadQuestionStatus::Answered, Some(answer)) => {
                let trimmed = answer.trim();
                if trimmed.is_empty() || answer.len() > MAX_QUESTION_ANSWER_LEN {
                    return Err(AutonomyValidationError::new(
                        "lead question answer is empty or too large",
                    ));
                }
                if self.kind == LeadQuestionKind::Choice
                    && !self.options.iter().any(|option| option == trimmed)
                {
                    return Err(AutonomyValidationError::new(
                        "choice question answer must match one of its options",
                    ));
                }
            }
            (LeadQuestionStatus::Answered, None) => {
                return Err(AutonomyValidationError::new(
                    "answered lead question requires an answer",
                ));
            }
            (_, Some(_)) => {
                return Err(AutonomyValidationError::new(
                    "unanswered lead question must not carry an answer",
                ));
            }
            (_, None) => {}
        }
        Ok(())
    }

    pub fn answer_with(&mut self, answer: &str) -> Result<(), AutonomyValidationError> {
        if self.status != LeadQuestionStatus::Asked {
            return Err(AutonomyValidationError::new(
                "lead question is not open for an answer",
            ));
        }
        self.answer = Some(answer.trim().to_owned());
        self.status = LeadQuestionStatus::Answered;
        if let Err(error) = self.validate() {
            self.status = LeadQuestionStatus::Asked;
            self.answer = None;
            return Err(error);
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct CanonicalPlanSummary<'a> {
    schema_version: u32,
    request_id: &'a Option<String>,
    what: &'a str,
    changes: &'a [String],
    tools_to_install: &'a [String],
    verification_summary: &'a str,
    risk_summary: &'a str,
    external_effects: &'a [String],
    budget_summary: &'a str,
    questions: &'a [LeadQuestion],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanSummary {
    pub schema_version: u32,
    #[serde(default)]
    pub request_id: Option<String>,
    pub what: String,
    pub changes: Vec<String>,
    pub tools_to_install: Vec<String>,
    pub verification_summary: String,
    pub risk_summary: String,
    pub external_effects: Vec<String>,
    pub budget_summary: String,
    pub questions: Vec<LeadQuestion>,
    pub digest: String,
}

impl PlanSummary {
    pub fn compute_digest(&self) -> String {
        let canonical = CanonicalPlanSummary {
            schema_version: self.schema_version,
            request_id: &self.request_id,
            what: &self.what,
            changes: &self.changes,
            tools_to_install: &self.tools_to_install,
            verification_summary: &self.verification_summary,
            risk_summary: &self.risk_summary,
            external_effects: &self.external_effects,
            budget_summary: &self.budget_summary,
            questions: &self.questions,
        };
        let bytes = serde_json::to_vec(&canonical).expect("plan summary is serializable");
        sha256_hex(&bytes)
    }

    /// Fill in the deterministic digest.
    pub fn seal(mut self) -> Self {
        self.digest = self.compute_digest();
        self
    }

    pub fn validate(&self) -> Result<(), AutonomyValidationError> {
        if self.schema_version != PLAN_SUMMARY_SCHEMA_VERSION {
            return Err(AutonomyValidationError::new(
                "unsupported plan summary schema version",
            ));
        }
        if let Some(request_id) = &self.request_id
            && !valid_identifier(request_id, 200)
        {
            return Err(AutonomyValidationError::new(
                "invalid plan summary request_id",
            ));
        }
        if self.what.trim().is_empty() || self.what.len() > MAX_SCOPE_SUMMARY_LEN {
            return Err(AutonomyValidationError::new(
                "plan summary what is empty or too large",
            ));
        }
        validate_bounded_lines("changes", &self.changes, MAX_LIST_ITEMS)?;
        validate_unique_tokens("tools_to_install", &self.tools_to_install, 100)?;
        validate_unique_tokens("external_effects", &self.external_effects, 32)?;
        for (name, value) in [
            ("verification_summary", self.verification_summary.as_str()),
            ("risk_summary", self.risk_summary.as_str()),
            ("budget_summary", self.budget_summary.as_str()),
        ] {
            if value.trim().is_empty() || value.len() > MAX_SCOPE_SUMMARY_LEN {
                return Err(AutonomyValidationError::new(format!(
                    "plan summary {name} is empty or too large"
                )));
            }
        }
        if self.questions.len() > MAX_QUESTIONS {
            return Err(AutonomyValidationError::new(
                "plan summary has too many lead questions",
            ));
        }
        let mut question_ids = BTreeSet::new();
        for question in &self.questions {
            question.validate()?;
            if !question_ids.insert(question.question_id.as_str()) {
                return Err(AutonomyValidationError::new(
                    "plan summary has duplicate question ids",
                ));
            }
        }
        if !is_sha256_hex(&self.digest) || self.digest != self.compute_digest() {
            return Err(AutonomyValidationError::new(
                "plan summary digest does not match canonical content",
            ));
        }
        Ok(())
    }
}

fn validate_bounded_lines(
    field: &str,
    values: &[String],
    max_items: usize,
) -> Result<(), AutonomyValidationError> {
    if values.len() > max_items {
        return Err(AutonomyValidationError::new(format!(
            "{field} exceeds {max_items} entries"
        )));
    }
    for value in values {
        if value.trim().is_empty() || value.len() > 1_000 {
            return Err(AutonomyValidationError::new(format!(
                "{field} contains an empty or oversized entry"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn charter() -> AutonomyCharter {
        AutonomyCharter {
            schema_version: 1,
            project_id: "project-1".into(),
            revision: 1,
            scope_summary: "Implement small verified changes".into(),
            excluded_paths: vec!["generated".into(), "*.snap".into()],
            budgets: AutonomyBudgets {
                max_cost_micros: Some(5_000_000),
                max_wall_clock_secs: Some(3_600),
                max_repair_cycles: Some(3),
                max_tool_installs: Some(5),
            },
            allowed_external_effects: vec!["open_pr".into()],
            reserved_actions: vec!["merge".into(), "deploy".into()],
            active: true,
            created_at: "2026-12-21T00:00:00Z".into(),
            content_hash: String::new(),
        }
        .seal()
    }

    #[test]
    fn charter_hash_is_deterministic_and_validation_is_strict() {
        let first = charter();
        let second = charter();
        assert_eq!(first.content_hash, second.content_hash);
        assert_eq!(first.content_hash.len(), 64);
        first.validate().unwrap();

        let mut changed = first.clone();
        changed.scope_summary = "Different scope".into();
        assert!(changed.validate().is_err());
        let changed = changed.seal();
        assert_ne!(changed.content_hash, first.content_hash);
        changed.validate().unwrap();
    }

    #[test]
    fn charter_rejects_duplicates_and_out_of_bounds_values() {
        let mut duplicate = charter();
        duplicate.excluded_paths.push("generated".into());
        assert!(duplicate.seal().validate().is_err());

        let mut duplicate_effect = charter();
        duplicate_effect
            .allowed_external_effects
            .push("open_pr".into());
        assert!(duplicate_effect.seal().validate().is_err());

        let mut zero_budget = charter();
        zero_budget.budgets.max_cost_micros = Some(0);
        assert!(zero_budget.seal().validate().is_err());

        let mut excessive_cycles = charter();
        excessive_cycles.budgets.max_repair_cycles = Some(101);
        assert!(excessive_cycles.seal().validate().is_err());

        let mut zero_cycles = charter();
        zero_cycles.budgets.max_repair_cycles = Some(0);
        assert!(zero_cycles.seal().validate().is_err());

        let mut bad_revision = charter();
        bad_revision.revision = 0;
        assert!(bad_revision.seal().validate().is_err());

        let mut bad_path = charter();
        bad_path.excluded_paths = vec!["../outside".into()];
        assert!(bad_path.seal().validate().is_err());
    }

    #[test]
    fn human_approval_boundary_covers_reserved_external_budget_and_inactive() {
        let policy = charter();
        assert!(!policy.requires_human_approval("local_edit", 100, 0, false));
        assert!(policy.requires_human_approval("merge", 0, 0, true));
        assert!(policy.requires_human_approval("deploy", 0, 0, true));
        assert!(!policy.requires_human_approval("open_pr", 0, 0, true));
        assert!(policy.requires_human_approval("push", 0, 0, true));
        assert!(policy.requires_human_approval("deploy", 0, 0, false));
        assert!(policy.requires_human_approval("external_write", 0, 0, true));
        assert!(policy.requires_human_approval("local_edit", 6, 4_999_995, false));
        assert!(!policy.requires_human_approval("local_edit", 5, 4_999_995, false));

        let mut inactive = charter();
        inactive.active = false;
        let inactive = inactive.seal();
        assert_eq!(inactive.content_hash, policy.content_hash);
        inactive.validate().unwrap();
        assert!(inactive.requires_human_approval("local_edit", 0, 0, false));

        let mut missing_effect = charter();
        missing_effect.allowed_external_effects.clear();
        let missing_effect = missing_effect.seal();
        assert!(missing_effect.requires_human_approval("open_pr", 0, 0, true));

        let mut unlimited = charter();
        unlimited.budgets = AutonomyBudgets::unlimited();
        let unlimited = unlimited.seal();
        unlimited.validate().unwrap();
        assert!(!unlimited.requires_human_approval("local_edit", u64::MAX, u64::MAX, false));
        let null_budgets: AutonomyBudgets = serde_json::from_value(serde_json::json!({
            "max_cost_micros": null,
            "max_wall_clock_secs": null,
            "max_repair_cycles": null,
            "max_tool_installs": null
        }))
        .unwrap();
        assert_eq!(null_budgets, AutonomyBudgets::unlimited());
    }

    #[test]
    fn plan_summary_digest_and_question_validation() {
        let question = LeadQuestion {
            question_id: "q-1".into(),
            kind: LeadQuestionKind::Choice,
            prompt: "Which migration strategy?".into(),
            options: vec!["expand-contract".into(), "big-bang".into()],
            required: true,
            answer: None,
            status: LeadQuestionStatus::Asked,
        };
        question.validate().unwrap();
        let summary = PlanSummary {
            schema_version: 1,
            request_id: Some("request-1".into()),
            what: "Add project policy".into(),
            changes: vec!["native/src/project_policy.rs".into()],
            tools_to_install: vec!["cargo-nextest".into()],
            verification_summary: "test, functional, negative".into(),
            risk_summary: "low risk, no external effects".into(),
            external_effects: vec!["open_pr".into()],
            budget_summary: "within 5 USD".into(),
            questions: vec![question],
            digest: String::new(),
        }
        .seal();
        summary.validate().unwrap();
        assert_eq!(summary.digest, summary.clone().seal().digest);
        let json = serde_json::to_string(&summary).unwrap();
        let decoded: PlanSummary = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, summary);

        let mut tampered = summary.clone();
        tampered.what = "Tampered".into();
        assert!(tampered.validate().is_err());

        let mut bad_question = summary.clone();
        bad_question.questions[0].status = LeadQuestionStatus::Answered;
        bad_question.questions[0].answer = Some("not-an-option".into());
        assert!(bad_question.seal().validate().is_err());
    }

    #[test]
    fn lead_question_answer_transitions_and_serde_shape() {
        let mut question = LeadQuestion {
            question_id: "q-2".into(),
            kind: LeadQuestionKind::FreeText,
            prompt: "Describe constraints".into(),
            options: Vec::new(),
            required: false,
            answer: None,
            status: LeadQuestionStatus::Asked,
        };
        question.answer_with("No external writes").unwrap();
        assert_eq!(question.status, LeadQuestionStatus::Answered);
        assert!(question.answer_with("again").is_err());
        let json = serde_json::to_string(&question).unwrap();
        assert!(json.contains("FREE_TEXT"));
        assert!(json.contains("ANSWERED"));

        let mut invalid = question.clone();
        invalid.kind = LeadQuestionKind::Choice;
        invalid.options = vec!["a".into()];
        invalid.answer = None;
        invalid.status = LeadQuestionStatus::Asked;
        assert!(invalid.validate().is_err());

        let mut invalid_choice_answer = LeadQuestion {
            question_id: "q-3".into(),
            kind: LeadQuestionKind::Choice,
            prompt: "Pick".into(),
            options: vec!["a".into(), "b".into()],
            required: true,
            answer: Some("c".into()),
            status: LeadQuestionStatus::Answered,
        };
        assert!(invalid_choice_answer.validate().is_err());
        invalid_choice_answer.options.swap(0, 1);
        assert!(invalid_choice_answer.validate().is_err());

        let huge = "x".repeat(MAX_QUESTION_PROMPT_LEN + 1);
        let oversized = LeadQuestion {
            question_id: "q-4".into(),
            kind: LeadQuestionKind::FreeText,
            prompt: huge,
            options: Vec::new(),
            required: true,
            answer: None,
            status: LeadQuestionStatus::Asked,
        };
        assert!(oversized.validate().is_err());
    }
}
