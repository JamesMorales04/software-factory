//! Planning lane floors and route decisions.
//!
//! The route is deterministic: [`crate::planning::deterministic_lane`] is the
//! floor and an owner request may only raise it. In particular, an owner
//! request for `DIRECT` can never turn greenfield, large, missing-docs,
//! public-contract, data/schema, security-boundary, cross-module or multi-unit
//! work into a shallow plan.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::agentic::Assurance;
use crate::planning::{
    PlanningLane, PlanningSignals, ReviewerPlan, ReviewerRole, deterministic_lane,
};

/// An artifact that a planning lane must produce before its plan can be frozen.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PlanningArtifactKind {
    Spec,
    Stack,
    Architecture,
    Documentation,
    Skills,
    WorkGraph,
    DoD,
    OpenSpec,
}

/// Validated project planning/workflow policy. Deterministic lane floors and
/// Core's plan-review authority are never weakened: a policy may request
/// additional artifacts/reviewers, require OpenSpec or bound Planner repair
/// attempts. `max_plan_repair_attempts = null` means no product cap.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PlanningWorkflowPolicy {
    #[serde(default)]
    pub openspec_required: bool,
    #[serde(default)]
    pub required_artifacts: Vec<PlanningArtifactKind>,
    #[serde(default)]
    pub required_reviewers: Vec<ReviewerRole>,
    #[serde(default)]
    pub max_plan_repair_attempts: Option<u32>,
}

impl PlanningWorkflowPolicy {
    pub fn validate(&self) -> Result<(), String> {
        let mut artifacts = std::collections::BTreeSet::new();
        for artifact in &self.required_artifacts {
            if !artifacts.insert(*artifact) {
                return Err("planning.requiredArtifacts contains a duplicate".into());
            }
        }
        let mut reviewers = std::collections::BTreeSet::new();
        for reviewer in &self.required_reviewers {
            if !reviewers.insert(*reviewer) {
                return Err("planning.requiredReviewers contains a duplicate".into());
            }
        }
        if self.max_plan_repair_attempts == Some(0) {
            return Err("planning.maxPlanRepairAttempts must be null or positive".into());
        }
        Ok(())
    }
}

/// Owner-supplied planning constraints.
///
/// These are advisory inputs. [`route_for`] applies the deterministic floor and
/// only ever raises the lane; it never treats an owner preference as a reason
/// to weaken planning.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct UserPlanningConstraints {
    /// Requested lane, where `None` means automatic routing. A requested
    /// `DIRECT`/`DELEGATED` lane cannot lower a `FORMAL_SPEC` floor. `REPAIR`
    /// requires an explicit repair signal and is rejected here otherwise.
    #[serde(default)]
    pub requested_lane: Option<PlanningLane>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub framework: Option<String>,
    #[serde(default)]
    pub deploy_target: Option<String>,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub non_goals: Vec<String>,
}

/// Inputs to the deterministic planning route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PlanningRouteInput {
    /// Observed and assessed planning signals. The deterministic floor is
    /// derived from these values alone.
    pub signals: PlanningSignals,
    #[serde(default)]
    pub user_constraints: UserPlanningConstraints,
}

/// Resolve the effective planning lane.
///
/// The deterministic floor always wins. An owner may request a deeper lane
/// (`DIRECT` -> `DELEGATED`/`FORMAL_SPEC`, or `DELEGATED` -> `FORMAL_SPEC`),
/// but may never request a shallower one. An explicit repair signal always
/// resolves to `REPAIR`; requesting `REPAIR` without that signal is rejected
/// rather than silently treating ordinary work as a repair.
pub fn route_for(input: &PlanningRouteInput) -> Result<PlanningLane, String> {
    let floor = deterministic_lane(&input.signals)?;
    if floor == PlanningLane::Repair {
        return Ok(PlanningLane::Repair);
    }
    let Some(requested) = input.user_constraints.requested_lane else {
        return Ok(floor);
    };
    if requested == PlanningLane::Repair {
        return Err("the REPAIR lane requires an explicit repair signal".into());
    }
    Ok(if lane_rank(requested) > lane_rank(floor) {
        requested
    } else {
        floor
    })
}

/// Deterministic artifacts that the lane must produce before any optional
/// project policy is applied. OpenSpec is not hardcoded mandatory.
pub fn required_artifacts(lane: PlanningLane) -> Vec<PlanningArtifactKind> {
    required_artifacts_for(lane, &PlanningWorkflowPolicy::default())
}

/// Lane artifacts plus validated project policy requirements. The deterministic
/// lane floor is never weakened; policy can only add artifacts.
pub fn required_artifacts_for(
    lane: PlanningLane,
    policy: &PlanningWorkflowPolicy,
) -> Vec<PlanningArtifactKind> {
    use PlanningArtifactKind::*;
    let mut artifacts = match lane {
        PlanningLane::Direct => vec![Spec, Documentation, WorkGraph, DoD],
        PlanningLane::Delegated => {
            vec![Spec, Stack, Architecture, Documentation, WorkGraph, DoD]
        }
        PlanningLane::FormalSpec => vec![
            Spec,
            Stack,
            Architecture,
            Documentation,
            Skills,
            WorkGraph,
            DoD,
        ],
        PlanningLane::Repair => vec![Spec, Documentation, WorkGraph, DoD],
    };
    for requested in &policy.required_artifacts {
        if !artifacts.contains(requested) {
            artifacts.push(*requested);
        }
    }
    if openspec_required_for(lane, policy) && !artifacts.contains(&OpenSpec) {
        artifacts.push(OpenSpec);
    }
    artifacts
}

/// Required and optional reviewer roles for the lane and assurance floor.
pub fn required_reviewers(lane: PlanningLane, assurance: Assurance) -> ReviewerPlan {
    required_reviewers_for(lane, assurance, &PlanningWorkflowPolicy::default())
}

/// Deterministic reviewer plan plus validated project policy additions. Core's
/// independent-principal authority and lane/assurance floors remain intact.
pub fn required_reviewers_for(
    lane: PlanningLane,
    assurance: Assurance,
    policy: &PlanningWorkflowPolicy,
) -> ReviewerPlan {
    let mut plan = ReviewerPlan::for_lane(lane, assurance >= Assurance::Elevated);
    for role in &policy.required_reviewers {
        if !plan.required.contains(role) {
            plan.required.push(*role);
        }
        if !plan.roles.contains(role) {
            plan.roles.push(*role);
        }
    }
    plan
}

/// Plan review is mandatory for every lane, including `DIRECT` and `REPAIR`.
/// Core may auto-approve under a frozen charter, but it never skips review.
pub fn plan_review_required(_lane: PlanningLane) -> bool {
    true
}

/// Policy-aware alias kept explicit for callers that carry project policy.
pub fn plan_review_required_for(_lane: PlanningLane, _policy: &PlanningWorkflowPolicy) -> bool {
    true
}

/// OpenSpec is required only when the validated project policy requests it;
/// the deterministic default is false for every lane.
pub fn openspec_required(lane: PlanningLane) -> bool {
    openspec_required_for(lane, &PlanningWorkflowPolicy::default())
}

pub fn openspec_required_for(lane: PlanningLane, policy: &PlanningWorkflowPolicy) -> bool {
    policy.openspec_required && matches!(lane, PlanningLane::FormalSpec | PlanningLane::Delegated)
}

fn lane_rank(lane: PlanningLane) -> u8 {
    match lane {
        PlanningLane::Direct => 0,
        PlanningLane::Delegated => 1,
        PlanningLane::FormalSpec => 2,
        PlanningLane::Repair => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planning::{ReviewerRole, objective_is_large};

    fn signals() -> PlanningSignals {
        PlanningSignals {
            objective: "bounded change".into(),
            greenfield: false,
            large: false,
            missing_docs: false,
            missing_stack: false,
            architecture_uncertainty: false,
            public_contract: false,
            data_or_schema: false,
            security_boundary: false,
            cross_module: false,
            changed_files: 1,
            expected_units: 0,
            explicit_repair: false,
        }
    }

    fn input(signals: PlanningSignals) -> PlanningRouteInput {
        PlanningRouteInput {
            signals,
            user_constraints: UserPlanningConstraints::default(),
        }
    }

    fn requested(signals: PlanningSignals, lane: PlanningLane) -> PlanningRouteInput {
        PlanningRouteInput {
            signals,
            user_constraints: UserPlanningConstraints {
                requested_lane: Some(lane),
                ..UserPlanningConstraints::default()
            },
        }
    }

    #[test]
    fn greenfield_routes_formal_spec() {
        let mut signals = signals();
        signals.greenfield = true;
        signals.missing_stack = true;
        assert_eq!(
            route_for(&input(signals)).unwrap(),
            PlanningLane::FormalSpec
        );
    }

    #[test]
    fn large_objective_routes_formal_spec() {
        let mut signals = signals();
        signals.large = true;
        assert_eq!(
            route_for(&input(signals)).unwrap(),
            PlanningLane::FormalSpec
        );
    }

    #[test]
    fn the_objective_length_threshold_is_explicit_and_bounded() {
        assert!(!objective_is_large(&"x".repeat(500)));
        assert!(objective_is_large(&"x".repeat(501)));
        // Unicode scalar values, not bytes.
        assert!(!objective_is_large(&"é".repeat(500)));
        assert!(objective_is_large(&"é".repeat(501)));
    }

    #[test]
    fn a_wide_authorization_scope_is_not_a_planning_signal() {
        // `ProjectConfig.allowed_paths` is authority scope, not a changed-file
        // count. Before a validated WorkGraph there are zero observed files, so
        // a project allowing more than five paths must not floor FORMAL_SPEC.
        let mut signals = signals();
        signals.objective = "bounded change".into();
        signals.changed_files = 0;
        signals.expected_units = 0;
        signals.cross_module = false;
        signals.large = objective_is_large(&signals.objective);
        signals.missing_docs = false;
        signals.missing_stack = false;
        signals.greenfield = false;
        assert_eq!(route_for(&input(signals)).unwrap(), PlanningLane::Direct);
    }

    #[test]
    fn the_objective_threshold_changes_the_routing_lane_without_claiming_equivalence() {
        // One concrete scope path and no model sizing stays Direct at the
        // threshold; a longer objective alone floors FORMAL_SPEC. This proves
        // the routing impact of the chosen rule; it does not claim the old
        // Lead-unit rule was equivalent.
        let mut at_threshold = signals();
        at_threshold.objective = "x".repeat(500);
        at_threshold.large = objective_is_large(&at_threshold.objective);
        at_threshold.changed_files = 1;
        at_threshold.expected_units = 0;
        at_threshold.cross_module = false;
        assert_eq!(
            route_for(&input(at_threshold)).unwrap(),
            PlanningLane::Direct
        );

        let mut over_threshold = signals();
        over_threshold.objective = "x".repeat(501);
        over_threshold.large = objective_is_large(&over_threshold.objective);
        over_threshold.changed_files = 1;
        over_threshold.expected_units = 0;
        over_threshold.cross_module = false;
        assert_eq!(
            route_for(&input(over_threshold)).unwrap(),
            PlanningLane::FormalSpec
        );

        // Multi-unit work still floors the lane through the model signal even
        // when the objective is short.
        let mut multi_unit = signals();
        multi_unit.objective = "bounded change".into();
        multi_unit.large = objective_is_large(&multi_unit.objective);
        multi_unit.expected_units = 2;
        assert_eq!(
            route_for(&input(multi_unit)).unwrap(),
            PlanningLane::FormalSpec
        );
    }

    #[test]
    fn missing_docs_routes_formal_spec() {
        let mut signals = signals();
        signals.missing_docs = true;
        assert_eq!(
            route_for(&input(signals)).unwrap(),
            PlanningLane::FormalSpec
        );
    }

    #[test]
    fn user_direct_cannot_lower_a_formal_spec_floor() {
        let mut signals = signals();
        signals.greenfield = true;
        signals.missing_docs = true;
        let routed = route_for(&requested(signals, PlanningLane::Direct)).unwrap();
        assert_eq!(routed, PlanningLane::FormalSpec);
    }

    #[test]
    fn user_can_raise_a_direct_floor() {
        let routed = route_for(&requested(signals(), PlanningLane::FormalSpec)).unwrap();
        assert_eq!(routed, PlanningLane::FormalSpec);
        let routed = route_for(&requested(signals(), PlanningLane::Delegated)).unwrap();
        assert_eq!(routed, PlanningLane::Delegated);
    }

    #[test]
    fn bounded_existing_work_routes_direct() {
        assert_eq!(route_for(&input(signals())).unwrap(), PlanningLane::Direct);
    }

    #[test]
    fn explicit_repair_routes_repair_and_cannot_be_lowered() {
        let mut signals = signals();
        signals.explicit_repair = true;
        assert_eq!(
            route_for(&input(signals.clone())).unwrap(),
            PlanningLane::Repair
        );
        assert_eq!(
            route_for(&requested(signals, PlanningLane::Direct)).unwrap(),
            PlanningLane::Repair
        );
    }

    #[test]
    fn requested_repair_without_a_repair_signal_is_rejected() {
        let error = route_for(&requested(signals(), PlanningLane::Repair)).unwrap_err();
        assert!(error.contains("explicit repair signal"));
    }

    #[test]
    fn formal_spec_requires_every_artifact_but_openspec_only_by_policy() {
        let artifacts = required_artifacts(PlanningLane::FormalSpec);
        for kind in [
            PlanningArtifactKind::Spec,
            PlanningArtifactKind::Stack,
            PlanningArtifactKind::Architecture,
            PlanningArtifactKind::Documentation,
            PlanningArtifactKind::Skills,
            PlanningArtifactKind::WorkGraph,
            PlanningArtifactKind::DoD,
        ] {
            assert!(artifacts.contains(&kind), "missing {kind:?}");
        }
        assert!(!artifacts.contains(&PlanningArtifactKind::OpenSpec));
        let policy = PlanningWorkflowPolicy {
            openspec_required: true,
            ..PlanningWorkflowPolicy::default()
        };
        let with_policy = required_artifacts_for(PlanningLane::FormalSpec, &policy);
        assert!(with_policy.contains(&PlanningArtifactKind::OpenSpec));
        assert!(openspec_required_for(PlanningLane::FormalSpec, &policy));
    }

    #[test]
    fn shallow_lanes_do_not_require_openspec_or_full_stack_artifacts() {
        let direct = required_artifacts(PlanningLane::Direct);
        assert!(direct.contains(&PlanningArtifactKind::WorkGraph));
        assert!(direct.contains(&PlanningArtifactKind::DoD));
        assert!(!direct.contains(&PlanningArtifactKind::OpenSpec));
        assert!(!direct.contains(&PlanningArtifactKind::Stack));

        let delegated = required_artifacts(PlanningLane::Delegated);
        assert!(delegated.contains(&PlanningArtifactKind::Architecture));
        assert!(!delegated.contains(&PlanningArtifactKind::OpenSpec));
    }

    #[test]
    fn plan_review_is_required_for_every_lane() {
        for lane in [
            PlanningLane::Direct,
            PlanningLane::Delegated,
            PlanningLane::FormalSpec,
            PlanningLane::Repair,
        ] {
            assert!(plan_review_required(lane));
        }
    }

    #[test]
    fn openspec_is_never_mandatory_by_default() {
        assert!(!openspec_required(PlanningLane::FormalSpec));
        assert!(!openspec_required(PlanningLane::Direct));
        assert!(!openspec_required(PlanningLane::Delegated));
        assert!(!openspec_required(PlanningLane::Repair));
        let policy = PlanningWorkflowPolicy {
            openspec_required: true,
            ..PlanningWorkflowPolicy::default()
        };
        assert!(openspec_required_for(PlanningLane::FormalSpec, &policy));
        assert!(!openspec_required_for(PlanningLane::Direct, &policy));
    }

    #[test]
    fn reviewers_follow_the_lane_and_escalate_operability() {
        let standard = required_reviewers(PlanningLane::FormalSpec, Assurance::Standard);
        assert!(standard.validate().is_ok());
        assert!(standard.required.contains(&ReviewerRole::Security));
        assert!(!standard.roles.contains(&ReviewerRole::Operability));

        let elevated = required_reviewers(PlanningLane::FormalSpec, Assurance::Elevated);
        assert!(elevated.validate().is_ok());
        assert!(elevated.roles.contains(&ReviewerRole::Operability));
        assert!(elevated.required.contains(&ReviewerRole::Operability));
        assert_eq!(elevated.required_count(), 6);

        let direct = required_reviewers(PlanningLane::Direct, Assurance::None);
        assert_eq!(
            direct.required,
            vec![ReviewerRole::Functional, ReviewerRole::CodeQuality]
        );
    }
}
