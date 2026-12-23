//! Deterministic stack decisions.
//!
//! Stack selection is a Core policy decision, not a model privilege. An
//! existing repository stack is preserved. For a greenfield request, one
//! bounded Lead-route model call may select one of the deterministic
//! suggestions or any other bounded language/framework identifier; Core
//! validates the concrete environment proposal and records
//! `StackSource::Model`. The suggestion catalog is advisory, not an allowlist;
//! there is no per-language default. A stack change that exceeds the R0
//! autonomy budget still requires owner approval through the existing autonomy
//! policy.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::agentic::StackProfile;
use crate::planning::environment::EnvironmentProposal;
use crate::planning::route::UserPlanningConstraints;
use crate::planning::{
    DependencyPlan, DependencyStrategy, PlanningLane, StackDecision, StackOption, StackSource,
};

const MAX_CAPABILITIES: usize = 16;
pub const MAX_SELECTION_RATIONALE_CHARS: usize = 500;
const MAX_STACK_IDENTIFIER_CHARS: usize = 64;
const STACK_LANGUAGE_EVIDENCE_PREFIX: &str = "stack-language:";
const STACK_FRAMEWORK_EVIDENCE_PREFIX: &str = "stack-framework:";

/// One deterministic Core-supported stack option. The catalog is a bounded
/// decision surface, not a per-language package or image default. A model may
/// select one of these options for a greenfield request; it cannot add options,
/// capabilities or paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StackSelectionOption {
    pub id: String,
    pub language: String,
    pub framework: String,
    pub summary: String,
    /// Project capability required to execute the selected stack. This is an
    /// authorization fact from the deterministic catalog, never a model grant.
    pub required_capability: String,
}

/// Typed, untrusted stack-selection model output. `optionId` is the exact
/// deterministic option; language and framework must agree with it. A model may
/// also omit `optionId` and return a concrete language/framework that Core maps
/// to exactly one option. A greenfield selection must include a concrete
/// environment proposal covering the selected language/framework; Core
/// validates it with the existing environment compiler.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StackSelectionModel {
    #[serde(default)]
    #[schemars(length(max = 64))]
    pub option_id: String,
    #[schemars(length(min = 1, max = 64))]
    pub language: String,
    #[schemars(length(min = 1, max = 64))]
    pub framework: String,
    /// One concise sentence explaining the selection; bounded to 500
    /// characters so provider structured output advertises the exact policy.
    #[schemars(length(min = 1, max = MAX_SELECTION_RATIONALE_CHARS))]
    pub rationale: String,
    pub environment_proposal: EnvironmentProposal,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StackSelectionError {
    #[error("the stack selection is empty or malformed: {0}")]
    Invalid(String),
    #[error("the stack selection requires a concrete environment proposal: {0}")]
    EnvironmentRequired(String),
    #[error("the environment proposal does not cover the selected stack: {0}")]
    EnvironmentMismatch(String),
    #[error("the selected stack requires an unauthorized project capability: {0:?}")]
    Unauthorized(String),
}

fn validate_stack_identifier(label: &str, value: &str) -> Result<(), StackSelectionError> {
    if value.is_empty() || value.chars().count() > MAX_STACK_IDENTIFIER_CHARS {
        return Err(StackSelectionError::Invalid(format!(
            "{label} must be between 1 and {MAX_STACK_IDENTIFIER_CHARS} characters"
        )));
    }
    if !value.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | '+' | '#')
    }) {
        return Err(StackSelectionError::Invalid(format!(
            "{label} contains characters outside the bounded identifier set"
        )));
    }
    Ok(())
}

/// Common toolchain spellings normalized only as coverage hints. Any other
/// bounded identifier is accepted verbatim; this is not an allowlist.
fn canonical_language_token(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "nodejs" | "node" | "typescript" | "javascript" | "npm" | "pnpm" | "yarn" | "bun" => {
            "node".into()
        }
        "python" | "python3" | "pip" | "pytest" => "python".into(),
        "rust" | "rustc" | "cargo" => "rust".into(),
        other => other.into(),
    }
}

/// Generic identifier evidence for an arbitrary stack. Exact identifiers and
/// version suffixes (`elixir-1.18`, `python3.12`, `node22`) count; unrelated
/// prefixes such as `python-tools` do not.
fn identifier_matches(candidate: &str, expected: &str) -> bool {
    let candidate = candidate.trim().to_ascii_lowercase();
    let expected = expected.trim().to_ascii_lowercase();
    if candidate.is_empty() || expected.is_empty() {
        return false;
    }
    if candidate == expected {
        return true;
    }
    let Some(remainder) = candidate.strip_prefix(&expected) else {
        return false;
    };
    let remainder = remainder.trim_start_matches(['-', '_', '.', '@', '+']);
    remainder
        .chars()
        .next()
        .is_some_and(|character| character.is_ascii_digit())
}

fn normalize_framework(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "nextjs" | "next.js" => "next".into(),
        "reactjs" | "react.js" => "react".into(),
        "vuejs" | "vue.js" => "vue".into(),
        "angularjs" => "angular".into(),
        other => other.into(),
    }
}

fn generic_framework(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "" | "generic" | "none" | "n/a" | "unknown" | "any" | "no-framework"
    )
}

fn proposal_covers_selected_stack(
    language_value: &str,
    framework_value: &str,
    proposal: &EnvironmentProposal,
) -> (bool, bool) {
    let language = canonical_language_token(language_value);
    let framework = normalize_framework(framework_value);
    let require_framework = !generic_framework(framework_value);
    let mut language_covered = false;
    let mut framework_covered = false;
    let mut inspect = |candidate: &str| {
        let candidate = candidate.trim();
        if canonical_language_token(candidate) == language
            || identifier_matches(candidate, &language)
        {
            language_covered = true;
        }
        if require_framework
            && (normalize_framework(candidate) == framework
                || identifier_matches(candidate, &framework))
        {
            framework_covered = true;
        }
    };
    for toolchain in &proposal.toolchains {
        inspect(&toolchain.id);
    }
    for package in &proposal.packages {
        inspect(&package.name);
        for segment in package.attr.split('.') {
            inspect(segment);
        }
    }
    for command in proposal.commands.values() {
        // Only the executable is runtime evidence. Arbitrary arguments such as
        // `echo npm` must not prove Node coverage.
        if let Some(executable) = command.argv.first() {
            inspect(executable);
        }
    }
    (language_covered, !require_framework || framework_covered)
}

/// Deterministically resolve one model stack selection against the exact
/// catalog and the project's authorized capabilities.
pub fn resolve_model_stack_selection(
    options: &[StackSelectionOption],
    selection: &StackSelectionModel,
    project_capabilities: &[String],
) -> Result<StackSelectionOption, StackSelectionError> {
    let language = selection.language.trim();
    let framework = selection.framework.trim();
    let option_id = selection.option_id.trim();
    validate_stack_identifier("language", language)?;
    validate_stack_identifier("framework", framework)?;
    if !option_id.is_empty() {
        validate_stack_identifier("optionId", option_id)?;
    }
    if selection.rationale.trim().is_empty()
        || selection.rationale.chars().count() > MAX_SELECTION_RATIONALE_CHARS
    {
        return Err(StackSelectionError::Invalid(
            "rationale must be non-empty and bounded".into(),
        ));
    }
    let selected = if option_id.is_empty() {
        let mut matches = options.iter().filter(|option| {
            option.language.eq_ignore_ascii_case(language)
                && option.framework.eq_ignore_ascii_case(framework)
        });
        let matched = matches.next().cloned();
        if matches.next().is_some() {
            return Err(StackSelectionError::Invalid(
                "language and framework identify more than one deterministic option".into(),
            ));
        }
        matched
    } else {
        let selected = options
            .iter()
            .find(|option| option.id == option_id)
            .ok_or_else(|| {
                StackSelectionError::Invalid(format!(
                    "option {option_id:?} is not among the supplied stack suggestions"
                ))
            })?;
        if !selected.language.eq_ignore_ascii_case(language)
            || !selected.framework.eq_ignore_ascii_case(framework)
        {
            return Err(StackSelectionError::Invalid(format!(
                "option {option_id:?} does not match the returned language/framework"
            )));
        }
        Some(selected.clone())
    };
    let selected = match selected {
        Some(selected) => {
            if !project_capabilities.contains(&selected.required_capability) {
                return Err(StackSelectionError::Unauthorized(
                    selected.required_capability,
                ));
            }
            selected
        }
        None => {
            // Arbitrary language/framework selection: the concrete environment
            // proposal is the authority-bearing evidence, not the suggestion
            // catalog or a per-language capability mapping.
            let id = arbitrary_stack_id(language, framework);
            StackSelectionOption {
                id,
                language: language.to_owned(),
                framework: framework.to_owned(),
                summary: format!("Model-selected {language} stack using {framework}."),
                required_capability: "generic-toolchain".to_string(),
            }
        }
    };
    selection
        .environment_proposal
        .validate()
        .map_err(|error| StackSelectionError::Invalid(error.to_string()))?;
    let proposal = &selection.environment_proposal;
    if proposal.toolchains.is_empty() && proposal.packages.is_empty() {
        return Err(StackSelectionError::EnvironmentRequired(
            "the selection must name at least one toolchain or package".into(),
        ));
    }
    if proposal.commands.is_empty() {
        return Err(StackSelectionError::EnvironmentRequired(
            "the selection must provide build/test/lint/format/typecheck/run commands".into(),
        ));
    }
    if proposal.packages.iter().any(|package| package.unfree) {
        return Err(StackSelectionError::EnvironmentRequired(
            "a greenfield proposal cannot include an unfree package without an owner override"
                .into(),
        ));
    }
    let (language_covered, framework_covered) =
        proposal_covers_selected_stack(&selected.language, &selected.framework, proposal);
    if !language_covered {
        return Err(StackSelectionError::EnvironmentMismatch(format!(
            "no matching toolchain, package or executable covers language {}",
            selected.language
        )));
    }
    if !framework_covered {
        return Err(StackSelectionError::EnvironmentMismatch(format!(
            "no matching package or executable covers framework {}",
            selected.framework
        )));
    }
    Ok(selected)
}

fn arbitrary_stack_id(language: &str, framework: &str) -> String {
    let mut id = format!(
        "{}-{}",
        language.trim().to_ascii_lowercase(),
        framework.trim().to_ascii_lowercase()
    );
    if id.chars().count() > MAX_STACK_IDENTIFIER_CHARS {
        id = id.chars().take(MAX_STACK_IDENTIFIER_CHARS).collect();
    }
    id
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StackBuildError {
    #[error("stack selection is required before planning")]
    SelectionRequired { options: Vec<StackSelectionOption> },
    #[error("invalid stack input: {0}")]
    Invalid(String),
}

/// Deterministic options shown to the owner when a project has no stack. The
/// list is a Core-supported catalog, not a model recommendation.
pub fn selection_options(objective: &str) -> Vec<StackSelectionOption> {
    let lower = objective.to_ascii_lowercase();
    let words = lower
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<std::collections::BTreeSet<_>>();
    let web = ["web", "ui", "browser", "frontend", "office", "dashboard"]
        .iter()
        .any(|word| words.contains(word));
    let cli = words.contains("cli") || lower.contains("command line");
    let mut options = Vec::new();
    if web {
        options.push(StackSelectionOption {
            id: "typescript-react".into(),
            language: "typescript".into(),
            framework: "react".into(),
            summary: "TypeScript, React and Vite for a browser application.".into(),
            required_capability: "node-toolchain".to_string(),
        });
    }
    if cli {
        options.push(StackSelectionOption {
            id: "rust-cli".into(),
            language: "rust".into(),
            framework: "clap".into(),
            summary: "Rust with clap for a small, portable command-line tool.".into(),
            required_capability: "generic-toolchain".to_string(),
        });
    }
    options.push(StackSelectionOption {
        id: "rust-service".into(),
        language: "rust".into(),
        framework: "axum".into(),
        summary: "Rust, axum and SQLx for a typed local service.".into(),
        required_capability: "generic-toolchain".to_string(),
    });
    options.push(StackSelectionOption {
        id: "python-service".into(),
        language: "python".into(),
        framework: "fastapi".into(),
        summary: "Python and FastAPI for a compact service.".into(),
        required_capability: "generic-toolchain".to_string(),
    });
    options
}

fn stack_language_evidence(language: &str) -> String {
    format!(
        "{STACK_LANGUAGE_EVIDENCE_PREFIX}{}",
        language.trim().to_ascii_lowercase()
    )
}

fn stack_framework_evidence(framework: &str) -> String {
    format!(
        "{STACK_FRAMEWORK_EVIDENCE_PREFIX}{}",
        framework.trim().to_ascii_lowercase()
    )
}

fn option(id: &str, summary: String, evidence_refs: Vec<String>) -> StackOption {
    StackOption {
        id: id.into(),
        summary,
        fit: 5,
        security: 4,
        maintainability: 4,
        operability: 4,
        time_to_value: 4,
        exit_cost: 3,
        pros: vec!["Matches the observed or explicitly selected repository stack.".into()],
        cons: Vec::new(),
        evidence_refs,
    }
}

fn capabilities(detected: &StackProfile, language: &str, framework: &str) -> Vec<String> {
    let mut values = Vec::new();
    for value in detected
        .languages
        .iter()
        .chain(detected.frameworks.iter())
        .chain(detected.package_managers.iter())
        .chain(detected.build_tools.iter())
    {
        if !values.iter().any(|existing| existing == value) {
            values.push(value.clone());
        }
    }
    for value in [language, framework] {
        if !value.is_empty() && !values.iter().any(|existing| existing == value) {
            values.push(value.to_string());
        }
    }
    values.sort();
    values.truncate(MAX_CAPABILITIES);
    values
}

/// Build a stack decision from the observed repository stack or an explicit
/// owner selection. No model call is made.
pub fn build_stack_decision(
    lane: PlanningLane,
    detected: &StackProfile,
    constraints: &UserPlanningConstraints,
    objective: &str,
) -> Result<StackDecision, StackBuildError> {
    let selected_language = constraints
        .language
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let selected_framework = constraints
        .framework
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());

    if !detected.languages.is_empty() {
        let summary = format!(
            "Existing repository stack: {}; frameworks: {}; package managers: {}.",
            detected.languages.join(", "),
            if detected.frameworks.is_empty() {
                "none detected".into()
            } else {
                detected.frameworks.join(", ")
            },
            if detected.package_managers.is_empty() {
                "none detected".into()
            } else {
                detected.package_managers.join(", ")
            }
        );
        let capabilities = capabilities(
            detected,
            selected_language.unwrap_or_default(),
            selected_framework.unwrap_or_default(),
        );
        let dependency_plan = dependency_plan_for(
            if detected.languages.iter().any(|language| language == "rust") {
                "rust"
            } else {
                ""
            },
        );
        let decision = StackDecision {
            schema_version: crate::planning::SCHEMA_VERSION,
            source: StackSource::Existing,
            constraints: constraints.dependencies.clone(),
            options: vec![option("existing", summary, detected.evidence_refs.clone())],
            selected: "existing".into(),
            reason: "Preserve the stack already pinned by the repository; no unapproved stack change is introduced."
                .into(),
            confidence: detected.confidence.clone(),
            required_capabilities: capabilities,
            dependency_plan,
            stack_change: false,
            autonomy_points: 0,
            owner_approval: None,
            adr_path: "docs/architecture/decisions/ADR-0001-existing-stack.md".into(),
        };
        decision.validate(lane).map_err(StackBuildError::Invalid)?;
        return Ok(decision);
    }

    let (language, framework) = match (selected_language, selected_framework) {
        (Some(language), Some(framework)) => (language, framework),
        (Some(language), None) => (language, "none"),
        _ => {
            return Err(StackBuildError::SelectionRequired {
                options: selection_options(objective),
            });
        }
    };
    validate_stack_identifier("language", language)
        .and_then(|()| validate_stack_identifier("framework", framework))
        .map_err(|error| StackBuildError::Invalid(error.to_string()))?;
    let capabilities = capabilities(detected, language, framework);
    let dependency_plan = dependency_plan_for(language);
    let decision = StackDecision {
        schema_version: crate::planning::SCHEMA_VERSION,
        source: StackSource::User,
        constraints: constraints.dependencies.clone(),
        options: vec![option(
            "user-selected",
            format!("Owner-selected stack: {language} / {framework}."),
            vec![
                stack_language_evidence(language),
                stack_framework_evidence(framework),
            ],
        )],
        selected: "user-selected".into(),
        reason:
            "The owner explicitly selected the language and framework for this greenfield request."
                .into(),
        confidence: "owner-selected".into(),
        required_capabilities: capabilities,
        dependency_plan,
        stack_change: false,
        autonomy_points: 0,
        owner_approval: None,
        adr_path: "docs/architecture/decisions/ADR-0001-stack.md".into(),
    };
    decision.validate(lane).map_err(StackBuildError::Invalid)?;
    Ok(decision)
}

fn dependency_plan_for(language: &str) -> DependencyPlan {
    if language.eq_ignore_ascii_case("rust") {
        DependencyPlan {
            strategy: DependencyStrategy::VendorCache,
            items: Vec::new(),
            cache_ref: "vendor".into(),
            sbom_ref: "artifacts/sbom.json".into(),
            owner_approval: None,
        }
    } else {
        DependencyPlan::default()
    }
}

fn catalog_option(candidate: &StackSelectionOption, selected_id: &str) -> StackOption {
    let selected = candidate.id == selected_id;
    let mut evidence_refs = vec!["deterministic-stack-options".into()];
    if selected {
        evidence_refs.push(stack_language_evidence(&candidate.language));
        evidence_refs.push(stack_framework_evidence(&candidate.framework));
    }
    StackOption {
        id: candidate.id.clone(),
        summary: candidate.summary.clone(),
        fit: 5,
        security: 4,
        maintainability: 4,
        operability: 4,
        time_to_value: 4,
        exit_cost: 3,
        pros: vec![if selected {
            "Selected by the bounded Lead planner model and validated by Core.".into()
        } else {
            "Deterministic Core candidate considered by the Lead planner.".into()
        }],
        cons: Vec::new(),
        evidence_refs,
    }
}

/// Build a stack decision after Core has resolved and validated one
/// model-selected deterministic option. The recorded decision names every
/// candidate, the exact selected id and the model-selected source. The model
/// never supplies capabilities, paths or a package mapping.
pub fn build_model_stack_decision(
    lane: PlanningLane,
    detected: &StackProfile,
    selected: &StackSelectionOption,
    candidates: &[StackSelectionOption],
    _objective: &str,
) -> Result<StackDecision, StackBuildError> {
    validate_stack_identifier("selected stack id", &selected.id)
        .map_err(|error| StackBuildError::Invalid(error.to_string()))?;
    let mut options: Vec<StackOption> = candidates
        .iter()
        .map(|option| catalog_option(option, &selected.id))
        .collect();
    if !options.iter().any(|option| option.id == selected.id) {
        options.push(catalog_option(selected, &selected.id));
    }
    let decision = StackDecision {
        schema_version: crate::planning::SCHEMA_VERSION,
        source: StackSource::Model,
        constraints: Vec::new(),
        options,
        selected: selected.id.clone(),
        reason: format!(
            "The semantic triage and deterministic stack were empty. The bounded Lead planner selected {} / {}; Core validated the concrete environment proposal. Model output granted no capabilities or paths.",
            selected.language, selected.framework
        ),
        confidence: "model-selected".into(),
        required_capabilities: capabilities(detected, &selected.language, &selected.framework),
        dependency_plan: dependency_plan_for(&selected.language),
        stack_change: false,
        autonomy_points: 0,
        owner_approval: None,
        adr_path: "docs/architecture/decisions/ADR-0001-stack.md".into(),
    };
    decision.validate(lane).map_err(StackBuildError::Invalid)?;
    Ok(decision)
}

/// Project the selected stack decision into the `StackProfile` consumed by the
/// architecture, skill and Definition of Done artifacts. Detected evidence is
/// preserved; the selected language/framework is added from the exact catalog.
pub fn selected_stack_profile(
    detected: &StackProfile,
    decision: &StackDecision,
    _objective: &str,
) -> StackProfile {
    let mut profile = detected.clone();
    let Some(selected) = decision
        .options
        .iter()
        .find(|option| option.id == decision.selected)
    else {
        return profile;
    };
    let language = selected
        .evidence_refs
        .iter()
        .find_map(|value| value.strip_prefix(STACK_LANGUAGE_EVIDENCE_PREFIX));
    let framework = selected
        .evidence_refs
        .iter()
        .find_map(|value| value.strip_prefix(STACK_FRAMEWORK_EVIDENCE_PREFIX));
    if language.is_none() && framework.is_none() {
        return profile;
    }
    for (target, value) in [
        (&mut profile.languages, language),
        (&mut profile.frameworks, framework),
    ] {
        if let Some(value) = value
            && !value.is_empty()
            && !target.iter().any(|item| item.eq_ignore_ascii_case(value))
        {
            target.push(value.to_owned());
        }
    }
    if profile.confidence.trim().is_empty() || profile.confidence == "low" {
        profile.confidence = "model-selected".into();
    }
    profile
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agentic::StackProfile;
    use crate::planning::PlanningLane;

    fn detected() -> StackProfile {
        StackProfile {
            languages: vec!["rust".into()],
            frameworks: vec!["axum".into()],
            package_managers: vec!["cargo".into()],
            build_tools: vec!["cargo".into()],
            evidence_refs: vec!["Cargo.toml".into()],
            confidence: "high".into(),
            ..StackProfile::default()
        }
    }

    #[test]
    fn existing_stack_is_preserved_without_owner_escalation() {
        let decision = build_stack_decision(
            PlanningLane::FormalSpec,
            &detected(),
            &UserPlanningConstraints::default(),
            "add a route",
        )
        .unwrap();
        assert_eq!(decision.source, StackSource::Existing);
        assert_eq!(decision.selected, "existing");
        assert!(!decision.stack_change);
        assert_eq!(decision.autonomy_points, 0);
        assert!(decision.required_capabilities.contains(&"rust".into()));
    }

    #[test]
    fn greenfield_without_selection_fails_closed_with_options() {
        let error = build_stack_decision(
            PlanningLane::FormalSpec,
            &StackProfile::default(),
            &UserPlanningConstraints::default(),
            "build a web dashboard",
        )
        .unwrap_err();
        match error {
            StackBuildError::SelectionRequired { options } => {
                assert!(options.iter().any(|option| option.id == "typescript-react"));
                assert!(options.iter().any(|option| option.id == "rust-service"));
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn selection_options_do_not_treat_build_as_a_ui_word() {
        let options = selection_options("Build a calculator application. You choose the stack.");
        assert!(!options.iter().any(|option| option.id == "typescript-react"));
        assert!(options.iter().any(|option| option.id == "rust-service"));
        assert!(options.iter().any(|option| option.id == "python-service"));
    }

    fn python_proposal() -> EnvironmentProposal {
        use crate::planning::environment::{
            CommandRequirement, PackageRequirement, ToolchainRequirement,
        };
        EnvironmentProposal {
            toolchains: vec![ToolchainRequirement {
                id: "python".into(),
                version: "3.12.7".into(),
                source: "stack-selection".into(),
                evidence: vec!["selected python-service".into()],
            }],
            packages: vec![
                PackageRequirement {
                    name: "fastapi".into(),
                    version: "0.115".into(),
                    license: "MIT".into(),
                    source: "nixpkgs".into(),
                    attr: "python312Packages.fastapi".into(),
                    sha256: String::new(),
                    unfree: false,
                    attribution: "FastAPI is MIT licensed.".into(),
                },
                PackageRequirement {
                    name: "pytest".into(),
                    version: "8".into(),
                    license: "MIT".into(),
                    source: "nixpkgs".into(),
                    attr: "python312Packages.pytest".into(),
                    sha256: String::new(),
                    unfree: false,
                    attribution: "pytest is MIT licensed.".into(),
                },
            ],
            commands: std::collections::BTreeMap::from([(
                "test".into(),
                CommandRequirement {
                    argv: vec!["python3".into(), "-m".into(), "pytest".into()],
                    cwd: ".".into(),
                    timeout_secs: 300,
                    expect_exit: 0,
                },
            )]),
            nixpkgs: Some("github:NixOS/nixpkgs/2222222222222222222222222222222222222222".into()),
            ..EnvironmentProposal::default()
        }
    }

    #[test]
    fn greenfield_selection_requires_a_concrete_environment_proposal() {
        let options = selection_options("Build a calculator application. You choose the stack.");
        let missing = StackSelectionModel {
            option_id: "python-service".into(),
            language: "python".into(),
            framework: "fastapi".into(),
            rationale: "A small calculator is quickly testable as a Python service.".into(),
            environment_proposal: EnvironmentProposal::default(),
        };
        assert!(matches!(
            resolve_model_stack_selection(&options, &missing, &["generic-toolchain".to_string()]),
            Err(StackSelectionError::EnvironmentRequired(_))
        ));

        let mut no_commands = python_proposal();
        no_commands.commands.clear();
        let selection = StackSelectionModel {
            option_id: "python-service".into(),
            language: "python".into(),
            framework: "fastapi".into(),
            rationale: "A small calculator is quickly testable as a Python service.".into(),
            environment_proposal: no_commands,
        };
        assert!(matches!(
            resolve_model_stack_selection(&options, &selection, &["generic-toolchain".to_string()]),
            Err(StackSelectionError::EnvironmentRequired(_))
        ));
    }

    fn rust_proposal() -> EnvironmentProposal {
        use crate::planning::environment::{
            CommandRequirement, PackageRequirement, ToolchainRequirement,
        };
        EnvironmentProposal {
            toolchains: vec![ToolchainRequirement {
                id: "rust".into(),
                version: "1.90.0".into(),
                source: "stack-selection".into(),
                evidence: vec!["selected rust-service".into()],
            }],
            packages: vec![
                PackageRequirement {
                    name: "cargo".into(),
                    version: "1.90.0".into(),
                    license: "MIT".into(),
                    source: "nixpkgs".into(),
                    attr: "cargo".into(),
                    sha256: String::new(),
                    unfree: false,
                    attribution: "Cargo is MIT licensed.".into(),
                },
                PackageRequirement {
                    name: "axum".into(),
                    version: "0.8".into(),
                    license: "MIT".into(),
                    source: "nixpkgs".into(),
                    attr: "axum".into(),
                    sha256: String::new(),
                    unfree: false,
                    attribution: "axum is MIT licensed.".into(),
                },
            ],
            commands: std::collections::BTreeMap::from([(
                "test".into(),
                CommandRequirement {
                    argv: vec!["cargo".into(), "test".into()],
                    cwd: ".".into(),
                    timeout_secs: 300,
                    expect_exit: 0,
                },
            )]),
            nixpkgs: Some("github:NixOS/nixpkgs/2222222222222222222222222222222222222222".into()),
            ..EnvironmentProposal::default()
        }
    }

    fn typescript_proposal() -> EnvironmentProposal {
        use crate::planning::environment::{
            CommandRequirement, PackageRequirement, ToolchainRequirement,
        };
        EnvironmentProposal {
            toolchains: vec![ToolchainRequirement {
                id: "node".into(),
                version: "22.14.0".into(),
                source: "stack-selection".into(),
                evidence: vec!["selected typescript-react".into()],
            }],
            packages: vec![PackageRequirement {
                name: "react".into(),
                version: "19".into(),
                license: "MIT".into(),
                source: "nixpkgs".into(),
                attr: "nodePackages.react".into(),
                sha256: String::new(),
                unfree: false,
                attribution: "React is MIT licensed.".into(),
            }],
            commands: std::collections::BTreeMap::from([(
                "test".into(),
                CommandRequirement {
                    argv: vec!["npm".into(), "test".into()],
                    cwd: ".".into(),
                    timeout_secs: 300,
                    expect_exit: 0,
                },
            )]),
            nixpkgs: Some("github:NixOS/nixpkgs/2222222222222222222222222222222222222222".into()),
            ..EnvironmentProposal::default()
        }
    }

    #[test]
    fn greenfield_proposal_must_cover_the_selected_stack() {
        let options = selection_options("Build a calculator application. You choose the stack.");
        let python = StackSelectionModel {
            option_id: "python-service".into(),
            language: "python".into(),
            framework: "fastapi".into(),
            rationale: "A small calculator is quickly testable as a Python service.".into(),
            environment_proposal: python_proposal(),
        };
        assert_eq!(
            resolve_model_stack_selection(&options, &python, &["generic-toolchain".to_string()])
                .unwrap()
                .id,
            "python-service"
        );

        let rust = StackSelectionModel {
            option_id: "rust-service".into(),
            language: "rust".into(),
            framework: "axum".into(),
            rationale: "A typed local service fits the bounded objective.".into(),
            environment_proposal: rust_proposal(),
        };
        assert_eq!(
            resolve_model_stack_selection(&options, &rust, &["generic-toolchain".to_string()])
                .unwrap()
                .id,
            "rust-service"
        );

        let mismatch = StackSelectionModel {
            option_id: "python-service".into(),
            language: "python".into(),
            framework: "fastapi".into(),
            rationale: "A small calculator is quickly testable as a Python service.".into(),
            environment_proposal: rust_proposal(),
        };
        assert!(matches!(
            resolve_model_stack_selection(&options, &mismatch, &["generic-toolchain".to_string()]),
            Err(StackSelectionError::EnvironmentMismatch(_))
        ));

        let mut prefixed = python_proposal();
        prefixed.toolchains.clear();
        prefixed.packages = vec![crate::planning::environment::PackageRequirement {
            name: "python-tools".into(),
            version: "1".into(),
            license: "MIT".into(),
            source: "nixpkgs".into(),
            attr: "python-tools".into(),
            sha256: String::new(),
            unfree: false,
            attribution: "Python tools".into(),
        }];
        prefixed.commands = std::collections::BTreeMap::from([(
            "test".into(),
            crate::planning::environment::CommandRequirement {
                argv: vec!["echo".into(), "python3".into()],
                cwd: ".".into(),
                timeout_secs: 300,
                expect_exit: 0,
            },
        )]);
        let prefixed_selection = StackSelectionModel {
            option_id: "python-service".into(),
            language: "python".into(),
            framework: "fastapi".into(),
            rationale: "A small calculator is quickly testable as a Python service.".into(),
            environment_proposal: prefixed,
        };
        assert!(matches!(
            resolve_model_stack_selection(
                &options,
                &prefixed_selection,
                &["generic-toolchain".to_string()]
            ),
            Err(StackSelectionError::EnvironmentMismatch(_))
        ));

        let web_options = selection_options("Build a web dashboard. You choose the stack.");
        let mut echo_npm = typescript_proposal();
        echo_npm.toolchains.clear();
        echo_npm.packages = vec![crate::planning::environment::PackageRequirement {
            name: "node-tools".into(),
            version: "1".into(),
            license: "MIT".into(),
            source: "nixpkgs".into(),
            attr: "node-tools".into(),
            sha256: String::new(),
            unfree: false,
            attribution: "Node tools".into(),
        }];
        echo_npm.commands = std::collections::BTreeMap::from([(
            "test".into(),
            crate::planning::environment::CommandRequirement {
                argv: vec!["echo".into(), "npm".into()],
                cwd: ".".into(),
                timeout_secs: 300,
                expect_exit: 0,
            },
        )]);
        let echo_npm_selection = StackSelectionModel {
            option_id: "typescript-react".into(),
            language: "typescript".into(),
            framework: "react".into(),
            rationale: "A browser dashboard fits the requested web interface.".into(),
            environment_proposal: echo_npm,
        };
        assert!(matches!(
            resolve_model_stack_selection(
                &web_options,
                &echo_npm_selection,
                &["node-toolchain".to_string()]
            ),
            Err(StackSelectionError::EnvironmentMismatch(_))
        ));

        let typescript = StackSelectionModel {
            option_id: "typescript-react".into(),
            language: "typescript".into(),
            framework: "react".into(),
            rationale: "A browser dashboard fits the requested web interface.".into(),
            environment_proposal: typescript_proposal(),
        };
        assert_eq!(
            resolve_model_stack_selection(
                &web_options,
                &typescript,
                &["node-toolchain".to_string()]
            )
            .unwrap()
            .id,
            "typescript-react"
        );
    }

    #[test]
    fn model_selection_resolves_an_exact_option_and_fails_closed() {
        let options = selection_options("Build a calculator application. You choose the stack.");
        let selection = StackSelectionModel {
            option_id: "python-service".into(),
            language: "python".into(),
            framework: "fastapi".into(),
            rationale: "A small calculator is quickly testable as a Python service.".into(),
            environment_proposal: python_proposal(),
        };
        let selected =
            resolve_model_stack_selection(&options, &selection, &["generic-toolchain".to_string()])
                .unwrap();
        assert_eq!(selected.id, "python-service");

        let unknown = StackSelectionModel {
            option_id: "go-service".into(),
            language: "go".into(),
            framework: "gin".into(),
            rationale: "A Go service is not in the deterministic catalog.".into(),
            environment_proposal: python_proposal(),
        };
        assert!(matches!(
            resolve_model_stack_selection(&options, &unknown, &["generic-toolchain".to_string()]),
            Err(StackSelectionError::Invalid(_))
        ));

        let unauthorized = StackSelectionModel {
            option_id: "python-service".into(),
            language: "python".into(),
            framework: "fastapi".into(),
            rationale: "A small calculator is quickly testable as a Python service.".into(),
            environment_proposal: python_proposal(),
        };
        assert_eq!(
            resolve_model_stack_selection(
                &options,
                &unauthorized,
                &["repository-edit".to_string()]
            )
            .unwrap_err(),
            StackSelectionError::Unauthorized("generic-toolchain".to_string())
        );

        let mismatched = StackSelectionModel {
            option_id: "python-service".into(),
            language: "rust".into(),
            framework: "axum".into(),
            rationale: "Mismatched fields must be rejected.".into(),
            environment_proposal: python_proposal(),
        };
        assert!(matches!(
            resolve_model_stack_selection(
                &options,
                &mismatched,
                &["generic-toolchain".to_string()]
            ),
            Err(StackSelectionError::Invalid(_))
        ));
    }

    #[test]
    fn model_selected_stack_decision_records_candidates_and_model_source() {
        let options = selection_options("Build a calculator application. You choose the stack.");
        let selected = options
            .iter()
            .find(|option| option.id == "rust-service")
            .unwrap()
            .clone();
        let decision = build_model_stack_decision(
            PlanningLane::FormalSpec,
            &StackProfile::default(),
            &selected,
            &options,
            "Build a calculator application. You choose the stack.",
        )
        .unwrap();
        assert_eq!(decision.source, StackSource::Model);
        assert_eq!(decision.selected, "rust-service");
        assert_eq!(decision.options.len(), options.len());
        assert!(!decision.stack_change);
        assert!(
            decision
                .required_capabilities
                .iter()
                .any(|value| value == "rust")
        );
    }

    #[test]
    fn rationale_bound_is_exactly_500_characters() {
        let options = selection_options("Build a calculator application. You choose the stack.");
        let mut selection = StackSelectionModel {
            option_id: "python-service".into(),
            language: "python".into(),
            framework: "fastapi".into(),
            rationale: "a".repeat(MAX_SELECTION_RATIONALE_CHARS),
            environment_proposal: python_proposal(),
        };
        resolve_model_stack_selection(&options, &selection, &["generic-toolchain".to_string()])
            .expect("a 500-character rationale is valid");

        selection.rationale.push('a');
        assert!(matches!(
            resolve_model_stack_selection(&options, &selection, &["generic-toolchain".to_string()]),
            Err(StackSelectionError::Invalid(_))
        ));
    }

    #[test]
    fn selected_stack_profile_carries_the_model_choice() {
        let options = selection_options("Build a calculator application. You choose the stack.");
        let selected = options
            .iter()
            .find(|option| option.id == "python-service")
            .unwrap()
            .clone();
        let decision = build_model_stack_decision(
            PlanningLane::FormalSpec,
            &StackProfile::default(),
            &selected,
            &options,
            "Build a calculator application. You choose the stack.",
        )
        .unwrap();
        let profile = selected_stack_profile(
            &StackProfile::default(),
            &decision,
            "Build a calculator application. You choose the stack.",
        );
        assert!(profile.languages.iter().any(|value| value == "python"));
        assert!(profile.frameworks.iter().any(|value| value == "fastapi"));
        assert_eq!(profile.confidence, "model-selected");
    }

    #[test]
    fn owner_selection_builds_a_user_decision() {
        let constraints = UserPlanningConstraints {
            language: Some("python".into()),
            framework: Some("fastapi".into()),
            ..UserPlanningConstraints::default()
        };
        let decision = build_stack_decision(
            PlanningLane::FormalSpec,
            &StackProfile::default(),
            &constraints,
            "build a service",
        )
        .unwrap();
        assert_eq!(decision.source, StackSource::User);
        assert_eq!(decision.selected, "user-selected");
        assert!(decision.required_capabilities.contains(&"python".into()));
        let profile =
            selected_stack_profile(&StackProfile::default(), &decision, "build a service");
        assert!(profile.languages.iter().any(|value| value == "python"));
        assert!(profile.frameworks.iter().any(|value| value == "fastapi"));
    }

    fn arbitrary_proposal(language: &str, framework: &str) -> EnvironmentProposal {
        use crate::planning::environment::{
            CommandRequirement, PackageRequirement, ToolchainRequirement,
        };
        EnvironmentProposal {
            toolchains: vec![ToolchainRequirement {
                id: language.into(),
                version: "1.0.0".into(),
                source: "stack-selection".into(),
                evidence: vec![format!("selected {language}")],
            }],
            packages: vec![PackageRequirement {
                name: framework.into(),
                version: "1.0".into(),
                license: "MIT".into(),
                source: "nixpkgs".into(),
                attr: framework.into(),
                sha256: String::new(),
                unfree: false,
                attribution: format!("{framework} is MIT licensed."),
            }],
            commands: std::collections::BTreeMap::from([(
                "test".into(),
                CommandRequirement {
                    argv: vec![language.into(), "test".into()],
                    cwd: ".".into(),
                    timeout_secs: 300,
                    expect_exit: 0,
                },
            )]),
            nixpkgs: Some("github:NixOS/nixpkgs/2222222222222222222222222222222222222222".into()),
            ..EnvironmentProposal::default()
        }
    }

    #[test]
    fn arbitrary_language_stacks_are_accepted_with_concrete_proposals() {
        let options = selection_options("Build a calculator application. You choose the stack.");
        for (language, framework) in [
            ("elixir", "phoenix"),
            ("zig", "zap"),
            ("haskell", "servant"),
        ] {
            let selection = StackSelectionModel {
                option_id: String::new(),
                language: language.into(),
                framework: framework.into(),
                rationale: format!("A {language} stack fits this objective."),
                environment_proposal: arbitrary_proposal(language, framework),
            };
            let selected = resolve_model_stack_selection(&options, &selection, &[])
                .unwrap_or_else(|error| panic!("{language}/{framework} rejected: {error}"));
            assert_eq!(selected.language, language);
            assert_eq!(selected.framework, framework);
            assert_eq!(selected.id, format!("{language}-{framework}"));

            let decision = build_model_stack_decision(
                PlanningLane::FormalSpec,
                &StackProfile::default(),
                &selected,
                &options,
                "Build a calculator application. You choose the stack.",
            )
            .unwrap();
            assert!(
                decision
                    .options
                    .iter()
                    .any(|option| option.id == selected.id)
            );
            let profile = selected_stack_profile(
                &StackProfile::default(),
                &decision,
                "Build a calculator application. You choose the stack.",
            );
            assert!(profile.languages.iter().any(|value| value == language));
            assert!(profile.frameworks.iter().any(|value| value == framework));
        }
    }

    #[test]
    fn arbitrary_language_stack_requires_a_covering_proposal() {
        let options = selection_options("Build a calculator application. You choose the stack.");
        let missing = StackSelectionModel {
            option_id: String::new(),
            language: "elixir".into(),
            framework: "phoenix".into(),
            rationale: "A small Elixir service fits.".into(),
            environment_proposal: EnvironmentProposal::default(),
        };
        assert!(matches!(
            resolve_model_stack_selection(&options, &missing, &[]),
            Err(StackSelectionError::EnvironmentRequired(_))
        ));

        let mut no_commands = arbitrary_proposal("elixir", "phoenix");
        no_commands.commands.clear();
        let selection = StackSelectionModel {
            option_id: String::new(),
            language: "elixir".into(),
            framework: "phoenix".into(),
            rationale: "A small Elixir service fits.".into(),
            environment_proposal: no_commands,
        };
        assert!(matches!(
            resolve_model_stack_selection(&options, &selection, &[]),
            Err(StackSelectionError::EnvironmentRequired(_))
        ));

        let mismatch = StackSelectionModel {
            option_id: String::new(),
            language: "elixir".into(),
            framework: "phoenix".into(),
            rationale: "A small Elixir service fits.".into(),
            environment_proposal: arbitrary_proposal("zig", "zap"),
        };
        assert!(matches!(
            resolve_model_stack_selection(&options, &mismatch, &[]),
            Err(StackSelectionError::EnvironmentMismatch(_))
        ));

        let mut unfree = arbitrary_proposal("elixir", "phoenix");
        unfree.packages[0].unfree = true;
        let unauthorized = StackSelectionModel {
            option_id: String::new(),
            language: "elixir".into(),
            framework: "phoenix".into(),
            rationale: "A small Elixir service fits.".into(),
            environment_proposal: unfree,
        };
        assert!(matches!(
            resolve_model_stack_selection(&options, &unauthorized, &[]),
            Err(StackSelectionError::EnvironmentRequired(_))
        ));

        let invalid = StackSelectionModel {
            option_id: String::new(),
            language: "elixir language".into(),
            framework: "phoenix".into(),
            rationale: "Unsafe identifier characters must be rejected.".into(),
            environment_proposal: arbitrary_proposal("elixir", "phoenix"),
        };
        assert!(matches!(
            resolve_model_stack_selection(&options, &invalid, &[]),
            Err(StackSelectionError::Invalid(_))
        ));

        let too_long = StackSelectionModel {
            option_id: String::new(),
            language: "a".repeat(65),
            framework: "phoenix".into(),
            rationale: "Overlong identifiers must be rejected.".into(),
            environment_proposal: arbitrary_proposal("elixir", "phoenix"),
        };
        assert!(matches!(
            resolve_model_stack_selection(&options, &too_long, &[]),
            Err(StackSelectionError::Invalid(_))
        ));
    }
}
