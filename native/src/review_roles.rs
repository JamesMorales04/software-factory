//! Reviewer specialization identity and evidence validation helpers.
//!
//! There is one canonical read-only `reviewer` role. Specializations are
//! skills, not separate roles or processes; each independent review still gets
//! a distinct Core session, principal and receipt.

use serde::{Deserialize, Serialize};

use crate::planning::{FindingStatus, ReviewerPlan, ReviewerRole};

/// A concrete reviewer-to-identity assignment compiled by Core from trusted
/// deployment configuration. It carries no prompt and no authority.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReviewerIdentityAssignment {
    pub role: ReviewerRole,
    pub principal_id: String,
    pub provider: String,
    pub model: String,
}

pub fn reviewer_role_evidence_valid(status: FindingStatus, result: &str, evidence: &str) -> bool {
    matches!(result, "PASS" | "CHANGES_REQUESTED" | "NOT_TESTED")
        && matches!(evidence, "EXECUTED" | "MOCKED" | "UNKNOWN")
        && !(result == "PASS" && status == FindingStatus::Open)
}

/// Validate one finding against the canonical review contract.
pub fn validate_review_finding(finding: &crate::review::ReviewFinding) -> Result<(), String> {
    let text_ok = |value: &str, max: usize| {
        !value.trim().is_empty()
            && value.chars().count() <= max
            && !value.chars().any(|character| {
                character.is_control()
                    && character != '\n'
                    && character != '\t'
                    && character != '\r'
            })
    };
    if !text_ok(&finding.id, 64)
        || !text_ok(&finding.message, 2_000)
        || !text_ok(&finding.rationale, 2_000)
    {
        return Err("review finding identity, message and rationale are invalid".into());
    }
    if finding.points != finding.severity.canonical_points() {
        return Err("finding points do not match the canonical severity weight".into());
    }
    if finding.evidence_refs.is_empty() || finding.evidence_refs.len() > 16 {
        return Err("finding must cite 1..=16 evidence references".into());
    }
    let mut refs = std::collections::BTreeSet::new();
    for reference in &finding.evidence_refs {
        if !text_ok(reference, 512) || !refs.insert(reference.as_str()) {
            return Err("finding evidence reference is invalid or duplicated".into());
        }
    }
    Ok(())
}

/// Validate a bounded finding list with unique ids.
pub fn validate_findings(findings: &[crate::review::ReviewFinding]) -> Result<(), String> {
    if findings.len() > 20 {
        return Err("too many review findings".into());
    }
    let mut ids = std::collections::BTreeSet::new();
    for finding in findings {
        validate_review_finding(finding)?;
        if !ids.insert(finding.id.as_str()) {
            return Err("duplicate review finding id".into());
        }
    }
    Ok(())
}

/// Validate reviewer independence from authenticated identity, not from
/// provider/model choice.
///
/// The required specialization set comes from the frozen [`ReviewerPlan`].
/// Every required role needs exactly one assignment, every assignment needs a
/// unique non-empty principal, and no reviewer may share a principal with the
/// implementer, the verifier or another reviewer. Provider and model may be
/// identical across assignments.
pub fn validate_reviewer_independence(
    plan: &ReviewerPlan,
    assignments: &[ReviewerIdentityAssignment],
    implementer_principal: &str,
    verifier_principal: &str,
) -> Result<(), String> {
    plan.validate()?;
    let required = plan.required_count();
    if assignments.len() < required {
        return Err(format!(
            "reviewer independence requires {required} independent reviewer identities"
        ));
    }
    if implementer_principal.trim().is_empty() || verifier_principal.trim().is_empty() {
        return Err("implementer and verifier principals are required".into());
    }
    let mut principals = std::collections::BTreeSet::new();
    let mut roles = std::collections::BTreeSet::new();
    for assignment in assignments {
        if assignment.principal_id.trim().is_empty() {
            return Err("every reviewer assignment requires a non-empty principal".into());
        }
        if !plan.required.contains(&assignment.role) {
            return Err(format!(
                "reviewer specialization {:?} is not required by the frozen plan",
                assignment.role
            ));
        }
        if !roles.insert(assignment.role) {
            return Err(format!(
                "reviewer specialization {:?} has more than one assignment",
                assignment.role
            ));
        }
        if !principals.insert(assignment.principal_id.as_str()) {
            return Err("reviewer principals must be independent and unique".into());
        }
        if assignment.principal_id == implementer_principal {
            return Err("the implementer cannot be assigned a reviewer specialization".into());
        }
        if assignment.principal_id == verifier_principal {
            return Err("the verifier cannot be assigned a reviewer specialization".into());
        }
    }
    for role in &plan.required {
        if !roles.contains(role) {
            return Err(format!(
                "required reviewer specialization {role:?} has no assignment"
            ));
        }
    }
    Ok(())
}

/// Non-blocking observation: whether the assignments happen to use more than
/// one provider/model pair. It never affects plan or Gate acceptance.
pub fn model_diversity_observation(assignments: &[ReviewerIdentityAssignment]) -> bool {
    assignments
        .iter()
        .map(|assignment| (assignment.provider.as_str(), assignment.model.as_str()))
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        > 1
}

/// Compile one identity assignment per required specialization from a trusted
/// specialization-to-principal map. Missing specializations fail closed.
pub fn identity_assignments(
    plan: &ReviewerPlan,
    provider: &str,
    model: &str,
    principals: &std::collections::BTreeMap<ReviewerRole, String>,
) -> Result<Vec<ReviewerIdentityAssignment>, String> {
    plan.validate()?;
    let mut assignments = Vec::new();
    for role in &plan.required {
        let principal = principals
            .get(role)
            .filter(|principal| !principal.trim().is_empty())
            .ok_or_else(|| format!("required reviewer specialization {role:?} has no identity"))?;
        assignments.push(ReviewerIdentityAssignment {
            role: *role,
            principal_id: principal.clone(),
            provider: provider.to_owned(),
            model: model.to_owned(),
        });
    }
    Ok(assignments)
}

pub fn role_slug(role: ReviewerRole) -> &'static str {
    match role {
        ReviewerRole::Functional => "functional",
        ReviewerRole::Architecture => "architecture",
        ReviewerRole::CodeQuality => "code_quality",
        ReviewerRole::Security => "security",
        ReviewerRole::Testing => "testing",
        ReviewerRole::Operability => "operability",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planning::{PlanningLane, ReviewerPlan};

    fn identities(plan: &ReviewerPlan) -> Vec<ReviewerIdentityAssignment> {
        plan.required
            .iter()
            .map(|role| ReviewerIdentityAssignment {
                role: *role,
                principal_id: format!("reviewer-{}", role_slug(*role)),
                provider: "codex".into(),
                model: "gpt-6-luna".into(),
            })
            .collect()
    }

    #[test]
    fn same_provider_and_model_with_distinct_principals_is_independent() {
        let plan = ReviewerPlan::for_lane(PlanningLane::FormalSpec, true);
        let assignments = identities(&plan);
        validate_reviewer_independence(&plan, &assignments, "implementer", "verifier").unwrap();
        assert!(!model_diversity_observation(&assignments));
    }

    #[test]
    fn duplicate_reviewer_principal_is_rejected() {
        let plan = ReviewerPlan::for_lane(PlanningLane::FormalSpec, true);
        let mut assignments = identities(&plan);
        assignments[1].principal_id = assignments[0].principal_id.clone();
        let error = validate_reviewer_independence(&plan, &assignments, "implementer", "verifier")
            .unwrap_err();
        assert!(error.contains("independent and unique"));
    }

    #[test]
    fn one_assignment_for_critical_or_elevated_is_rejected() {
        let plan = ReviewerPlan::for_lane(PlanningLane::FormalSpec, true);
        let assignments = identities(&plan);
        let error =
            validate_reviewer_independence(&plan, &assignments[..1], "implementer", "verifier")
                .unwrap_err();
        assert!(error.contains("independent reviewer identities"));
    }

    #[test]
    fn implementer_or_verifier_collusion_is_rejected() {
        let plan = ReviewerPlan::for_lane(PlanningLane::FormalSpec, true);
        let assignments = identities(&plan);
        let mut implementer = assignments.clone();
        implementer[0].principal_id = "implementer".into();
        assert!(
            validate_reviewer_independence(&plan, &implementer, "implementer", "verifier")
                .unwrap_err()
                .contains("implementer")
        );
        let mut verifier = assignments;
        verifier[0].principal_id = "verifier".into();
        assert!(
            validate_reviewer_independence(&plan, &verifier, "implementer", "verifier")
                .unwrap_err()
                .contains("verifier")
        );
    }

    #[test]
    fn identity_assignments_fail_closed_when_a_specialization_is_missing() {
        let plan = ReviewerPlan::for_lane(PlanningLane::FormalSpec, true);
        let mut principals = std::collections::BTreeMap::new();
        principals.insert(
            ReviewerRole::Functional,
            "reviewer-specialty-functional".into(),
        );
        assert!(identity_assignments(&plan, "codex", "gpt-6-luna", &principals).is_err());
    }

    #[test]
    fn passing_evidence_cannot_review_open_findings() {
        assert!(!reviewer_role_evidence_valid(
            FindingStatus::Open,
            "PASS",
            "EXECUTED"
        ));
        assert!(reviewer_role_evidence_valid(
            FindingStatus::Resolved,
            "PASS",
            "EXECUTED"
        ));
    }

    #[test]
    fn finding_validation_rejects_unknown_points_and_duplicate_ids() {
        let mut finding = crate::review::ReviewFinding {
            id: "f1".into(),
            severity: crate::review::FindingSeverity::Blocking,
            category: crate::review::FindingCategory::Security,
            message: "credential path exposed".into(),
            points: 5,
            rationale: "The diff touches a credential path.".into(),
            evidence_refs: vec!["src/lib.rs".into()],
        };
        validate_review_finding(&finding).unwrap();
        finding.points = 1;
        assert!(validate_review_finding(&finding).is_err());
        finding.points = 5;
        assert!(validate_findings(&[finding.clone(), finding]).is_err());
    }
}
