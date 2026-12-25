//! Deterministic Definition of Done construction.
//!
//! The DoD is a Core-owned contract. It binds the project checks, the
//! documentation baseline and the reviewer plan. Required coverage comes from
//! the project's `QualityPolicy` (`requiredKinds`/`requiredTags`), not from
//! hardcoded test/functional/negative keys or an AGENTS.md contract. A model
//! may propose extra checks, but it cannot remove these checks or weaken
//! `all_findings_block`.

use std::collections::{BTreeMap, BTreeSet};

use crate::agentic::StackProfile;
use crate::lead::{QualityPolicy, SpecCheck};
use crate::planning::environment::CommandRequirement;
use crate::planning::{DefinitionOfDone, DocumentationPlan, PlanningLane, ReviewerPlan};

fn check(
    id: &str,
    kind: String,
    description: &str,
    command: &[&str],
    timeout_secs: u32,
) -> SpecCheck {
    SpecCheck {
        id: id.into(),
        kind,
        description: description.into(),
        command: command.iter().map(|value| (*value).to_string()).collect(),
        tags: Vec::new(),
        expect_exit: 0,
        timeout_secs,
        environment_plan_id: None,
        environment_spec_sha256: None,
    }
}

fn conventional_kind(key: &str) -> Option<(&'static str, String)> {
    let (kind, description) = match key {
        "build" => (
            "build",
            "Build the project using the environment build command.",
        ),
        "lint" => (
            "lint",
            "Lint the project using the environment lint command.",
        ),
        "format" => (
            "format",
            "Check formatting using the environment format command.",
        ),
        "typecheck" => (
            "lint",
            "Typecheck the project using the environment typecheck command.",
        ),
        "test" => (
            "test",
            "Run the project test suite using the environment test command.",
        ),
        "functional" => (
            "functional",
            "Verify functional behavior using the environment functional command.",
        ),
        "negative" => (
            "negative",
            "Verify negative behavior using the environment negative command.",
        ),
        "run" => (
            "functional",
            "Run the project using the environment run command.",
        ),
        _ => return None,
    };
    Some((kind, description.to_string()))
}

/// CI-discovered commands use collision-free `ci-<tool>-<index>` keys. Their
/// purpose is read from the command's own subcommand token so a discovered
/// `cargo test`/`pnpm test` run can satisfy the project's `test` QualityPolicy
/// without renaming or dropping other commands from the same tool.
fn ci_argv_kind(argv: &[String]) -> Option<(&'static str, String)> {
    let mut matched: Option<(&'static str, String)> = None;
    for token in argv.iter().skip(1) {
        let head = token.split(':').next().unwrap_or(token.as_str());
        let kind = match head {
            "test" | "tests" | "testing" => Some((
                "test",
                "Run the project test suite using the discovered CI test command.",
            )),
            "build" | "compile" => Some((
                "build",
                "Build the project using the discovered CI build command.",
            )),
            "lint" => Some((
                "lint",
                "Lint the project using the discovered CI lint command.",
            )),
            "format" | "fmt" => Some((
                "format",
                "Check formatting using the discovered CI format command.",
            )),
            "typecheck" | "type-check" => Some((
                "lint",
                "Typecheck the project using the discovered CI typecheck command.",
            )),
            "functional" => Some((
                "functional",
                "Verify functional behavior using the discovered CI functional command.",
            )),
            "negative" => Some((
                "negative",
                "Verify negative behavior using the discovered CI negative command.",
            )),
            // `npm run <script>` and similar wrappers name the executable's
            // launcher first; a later purpose token (for example `test`) takes
            // precedence over the generic `run` verb.
            "run" => Some((
                "functional",
                "Run the project using the discovered CI run command.",
            )),
            _ => None,
        };
        if let Some((kind, description)) = kind {
            if matched.is_none()
                || (kind != "functional"
                    && matched
                        .as_ref()
                        .is_some_and(|(current, _)| *current == "functional"))
            {
                matched = Some((kind, description.to_string()));
            }
        }
    }
    matched
}

/// Conventional environment command keys keep their established kind mapping;
/// any other valid taxonomy key becomes its own check kind so custom workflows
/// are not rejected by a closed key list. CI-discovered commands classify by
/// their argv subcommand rather than their generated key.
fn command_kind(key: &str, requirement: &CommandRequirement) -> Option<(String, String)> {
    if let Some((kind, description)) = conventional_kind(key) {
        return Some((kind.to_string(), description));
    }
    if key.starts_with("ci-")
        && let Some((kind, description)) = ci_argv_kind(&requirement.argv)
    {
        return Some((kind.to_string(), description));
    }
    if crate::lead::is_taxonomy_token(key) {
        return Some((
            key.to_owned(),
            format!("Run the environment {key} command."),
        ));
    }
    None
}

fn environment_command_check(
    key: &str,
    kind: String,
    description: &str,
    requirement: &CommandRequirement,
) -> SpecCheck {
    SpecCheck {
        id: format!("env-{key}"),
        kind,
        description: description.into(),
        command: requirement.argv.clone(),
        tags: Vec::new(),
        expect_exit: requirement.expect_exit,
        timeout_secs: if requirement.timeout_secs == 0 {
            60
        } else {
            requirement.timeout_secs
        },
        environment_plan_id: None,
        environment_spec_sha256: None,
    }
}

fn append_documentation_checks(
    documentation: &DocumentationPlan,
    project_checks: &mut Vec<SpecCheck>,
) {
    for (index, item) in documentation.required.iter().enumerate() {
        let slug: String = item
            .path
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() {
                    character
                } else {
                    '-'
                }
            })
            .collect();
        let command = item
            .check_command
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>();
        project_checks.push(check(
            &format!("doc-{}-{}", index + 1, slug.trim_matches('-')),
            "documentation".to_string(),
            &format!(
                "Required documentation is a regular non-empty file with a heading: {}",
                item.path
            ),
            &command,
            60,
        ));
    }
}

fn missing_quality_requirements(
    checks: &[SpecCheck],
    quality_policy: &QualityPolicy,
) -> Vec<String> {
    let present_kinds: BTreeSet<&str> = checks.iter().map(|check| check.kind.as_str()).collect();
    let present_tags: BTreeSet<&str> = checks
        .iter()
        .flat_map(|check| check.tags.iter().map(String::as_str))
        .collect();
    let mut missing = Vec::new();
    for kind in &quality_policy.required_kinds {
        if !present_kinds.contains(kind.as_str()) {
            missing.push(format!("kind:{kind}"));
        }
    }
    for tag in &quality_policy.required_tags {
        if !present_tags.contains(tag.as_str()) {
            missing.push(format!("tag:{tag}"));
        }
    }
    missing
}

/// Build the minimum DoD from the environment proposal commands plus any
/// additional environment checks, driven by the project's QualityPolicy. The
/// generated check ids are `env-<key>`; custom command keys become custom check
/// kinds. Documentation and reviewer requirements are retained and never
/// satisfy policy coverage by themselves.
fn command_checks(commands: &BTreeMap<String, CommandRequirement>) -> Vec<SpecCheck> {
    let test_command = commands.get("test");
    let mut checks = Vec::new();
    for (key, requirement) in commands {
        let Some((kind, description)) = command_kind(key, requirement) else {
            continue;
        };
        if key == "run"
            && let Some(test) = test_command
            && test.argv == requirement.argv
        {
            // A run command identical to the test command is not distinct
            // functional evidence.
            continue;
        }
        checks.push(environment_command_check(
            key,
            kind,
            &description,
            requirement,
        ));
    }
    checks
}

/// Derive the deterministic project checks for an environment command set,
/// applying the same QualityPolicy coverage rule as the Definition of Done.
/// This is the only bridge from untrusted environment commands to executable
/// ActionSpec checks for a deferred fresh-intake proposal.
pub fn project_checks_from_environment_commands(
    commands: &BTreeMap<String, CommandRequirement>,
    quality_policy: &QualityPolicy,
) -> Result<Vec<SpecCheck>, String> {
    let checks = command_checks(commands);
    let missing = missing_quality_requirements(&checks, quality_policy);
    if !missing.is_empty() {
        return Err(format!(
            "environment commands do not satisfy the quality policy ({})",
            missing.join(", ")
        ));
    }
    Ok(checks)
}

pub fn build_definition_of_done_with_commands(
    _lane: PlanningLane,
    _stack: &StackProfile,
    documentation: DocumentationPlan,
    reviewer_plan: ReviewerPlan,
    commands: &BTreeMap<String, CommandRequirement>,
    env_checks: &[SpecCheck],
    quality_policy: &QualityPolicy,
) -> Result<DefinitionOfDone, String> {
    let mut project_checks = command_checks(commands);
    for env_check in env_checks {
        project_checks.push(env_check.clone());
    }

    let missing = missing_quality_requirements(&project_checks, quality_policy);
    if !missing.is_empty() {
        return Err(format!(
            "definition of done cannot be established: quality policy requirements are missing ({})",
            missing.join(", ")
        ));
    }

    append_documentation_checks(&documentation, &mut project_checks);
    Ok(DefinitionOfDone {
        project_checks,
        unit_checks: Vec::new(),
        documentation,
        reviewer_plan,
        all_findings_block: true,
    })
}

fn policy_placeholder_checks(quality_policy: &QualityPolicy) -> Vec<SpecCheck> {
    let mut kinds = quality_policy.required_kinds.clone();
    if kinds.is_empty() && !quality_policy.required_tags.is_empty() {
        kinds.push("quality".into());
    }
    kinds
        .into_iter()
        .map(|kind| {
            let mut check = check(
                &format!("project-{kind}"),
                kind.clone(),
                &format!("Fail-closed placeholder: no environment {kind} command was supplied."),
                &["false"],
                60,
            );
            check.tags = quality_policy.required_tags.clone();
            check
        })
        .collect()
}

/// DoD builder for callers without environment commands. It delegates to the
/// command-aware builder with empty commands; when that contract cannot be
/// established it emits explicit fail-closed placeholders for the configured
/// QualityPolicy kinds instead of a documentation-only check.
pub fn build_definition_of_done(
    lane: PlanningLane,
    stack: &StackProfile,
    documentation: DocumentationPlan,
    reviewer_plan: ReviewerPlan,
    quality_policy: &QualityPolicy,
) -> DefinitionOfDone {
    let empty = BTreeMap::new();
    match build_definition_of_done_with_commands(
        lane,
        stack,
        documentation.clone(),
        reviewer_plan.clone(),
        &empty,
        &[],
        quality_policy,
    ) {
        Ok(definition) => definition,
        Err(_) => {
            let mut project_checks = policy_placeholder_checks(quality_policy);
            append_documentation_checks(&documentation, &mut project_checks);
            DefinitionOfDone {
                project_checks,
                unit_checks: Vec::new(),
                documentation,
                reviewer_plan,
                all_findings_block: true,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agentic::StackProfile;
    use crate::lead::QualityPolicy;
    use crate::planning::environment::CommandRequirement;
    use crate::planning::{DocumentationItem, DocumentationPlan, PlanningLane, ReviewerPlan};

    fn command(argv: &[&str]) -> CommandRequirement {
        CommandRequirement {
            argv: argv.iter().map(|value| (*value).to_string()).collect(),
            cwd: ".".into(),
            timeout_secs: 300,
            expect_exit: 0,
        }
    }

    fn elixir_commands() -> BTreeMap<String, CommandRequirement> {
        BTreeMap::from([
            ("build".into(), command(&["mix", "compile"])),
            (
                "format".into(),
                command(&["mix", "format", "--check-formatted"]),
            ),
            (
                "functional".into(),
                command(&["mix", "run", "-e", "Demo.run()"]),
            ),
            ("lint".into(), command(&["mix", "credo", "--strict"])),
            (
                "negative".into(),
                command(&["mix", "test", "test/negative_test.exs"]),
            ),
            ("test".into(), command(&["mix", "test"])),
            ("typecheck".into(), command(&["mix", "dialyzer"])),
        ])
    }

    fn elixir_stack() -> StackProfile {
        StackProfile {
            languages: vec!["elixir".into()],
            frameworks: vec!["phoenix".into()],
            package_managers: vec!["mix".into()],
            build_tools: vec!["mix".into()],
            ..StackProfile::default()
        }
    }

    fn quality(kinds: &[&str], tags: &[&str]) -> QualityPolicy {
        QualityPolicy {
            required_kinds: kinds.iter().map(|kind| (*kind).to_owned()).collect(),
            required_tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
        }
    }

    #[test]
    fn arbitrary_language_and_custom_command_keys_generate_stack_agnostic_checks() {
        let commands = BTreeMap::from([
            ("build".into(), command(&["mix", "compile"])),
            ("smoke".into(), command(&["mix", "run", "--smoke"])),
        ]);
        let policy = quality(&["build", "smoke"], &[]);
        let dod = build_definition_of_done_with_commands(
            PlanningLane::FormalSpec,
            &elixir_stack(),
            DocumentationPlan::default(),
            ReviewerPlan::for_lane(PlanningLane::FormalSpec, true),
            &commands,
            &[],
            &policy,
        )
        .unwrap();
        dod.validate().unwrap();
        assert!(dod.all_findings_block);
        for (key, kind) in [("build", "build"), ("smoke", "smoke")] {
            let check = dod
                .project_checks
                .iter()
                .find(|check| check.id == format!("env-{key}"))
                .unwrap_or_else(|| panic!("missing env-{key}"));
            assert_eq!(check.kind, kind);
            assert_eq!(check.command, commands[key].argv);
            assert!(!check.command.iter().any(|value| value.contains("cargo")));
        }
        assert!(
            !dod.project_checks
                .iter()
                .any(|check| check.id == "agents-contract")
        );
    }

    #[test]
    fn discovered_ci_commands_classify_by_argv_for_quality_policy() {
        let policy = quality(&["test"], &[]);
        let commands = BTreeMap::from([(
            "ci-cargo-0".into(),
            command(&["cargo", "test", "--all-targets"]),
        )]);
        let checks = project_checks_from_environment_commands(&commands, &policy)
            .expect("a committed CI test command satisfies the test kind");
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].id, "env-ci-cargo-0");
        assert_eq!(checks[0].kind, "test");
        assert_eq!(checks[0].command, vec!["cargo", "test", "--all-targets"]);
        let dod = build_definition_of_done_with_commands(
            PlanningLane::Direct,
            &elixir_stack(),
            DocumentationPlan::default(),
            ReviewerPlan::for_lane(PlanningLane::Direct, false),
            &commands,
            &[],
            &policy,
        )
        .expect("the Definition of Done uses the same CI classification");
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "env-ci-cargo-0" && check.kind == "test")
        );

        let wrapper = BTreeMap::from([("ci-npm-0".into(), command(&["npm", "run", "test:unit"]))]);
        let checks = project_checks_from_environment_commands(&wrapper, &policy)
            .expect("npm run test:unit classifies as test, not the generic run verb");
        assert_eq!(checks[0].kind, "test");

        let wrong = BTreeMap::from([(
            "ci-cargo-0".into(),
            command(&["cargo", "build", "--release"]),
        )]);
        let error = project_checks_from_environment_commands(&wrong, &policy)
            .expect_err("a CI build command does not satisfy a required test kind");
        assert!(error.contains("kind:test"), "{error}");
    }

    #[test]
    fn quality_policy_drives_required_coverage_and_missing_kinds_error() {
        let stack = elixir_stack();
        let reviewer_plan = ReviewerPlan::for_lane(PlanningLane::FormalSpec, true);
        let policy = quality(&["test", "functional", "negative"], &[]);
        let mut test_only = BTreeMap::new();
        test_only.insert("test".into(), command(&["mix", "test"]));
        let error = build_definition_of_done_with_commands(
            PlanningLane::FormalSpec,
            &stack,
            DocumentationPlan::default(),
            reviewer_plan.clone(),
            &test_only,
            &[],
            &policy,
        )
        .unwrap_err();
        assert!(error.contains("kind:functional"), "{error}");
        assert!(error.contains("kind:negative"), "{error}");

        // An empty QualityPolicy accepts whatever commands the environment
        // provides without hardcoding test/functional/negative.
        let empty_policy = QualityPolicy::default();
        let dod = build_definition_of_done_with_commands(
            PlanningLane::Direct,
            &stack,
            DocumentationPlan::default(),
            reviewer_plan.clone(),
            &test_only,
            &[],
            &empty_policy,
        )
        .unwrap();
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "env-test")
        );

        let mut complete = elixir_commands();
        complete.remove("build");
        complete.remove("format");
        complete.remove("lint");
        complete.remove("typecheck");
        let dod = build_definition_of_done_with_commands(
            PlanningLane::FormalSpec,
            &stack,
            DocumentationPlan::default(),
            reviewer_plan,
            &complete,
            &[],
            &policy,
        )
        .unwrap();
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.kind == "functional")
        );
    }

    #[test]
    fn required_tags_must_be_supplied_by_checks() {
        let reviewer_plan = ReviewerPlan::for_lane(PlanningLane::Direct, false);
        let commands = BTreeMap::from([("test".into(), command(&["mix", "test"]))]);
        let policy = quality(&["test"], &["security"]);
        let error = build_definition_of_done_with_commands(
            PlanningLane::Direct,
            &elixir_stack(),
            DocumentationPlan::default(),
            reviewer_plan.clone(),
            &commands,
            &[],
            &policy,
        )
        .unwrap_err();
        assert!(error.contains("tag:security"), "{error}");

        let mut tagged = SpecCheck {
            id: "oracle-security".into(),
            kind: "test".into(),
            tags: vec!["security".into()],
            description: "Security check.".into(),
            command: vec!["mix".into(), "test".into()],
            expect_exit: 0,
            timeout_secs: 60,
            environment_plan_id: None,
            environment_spec_sha256: None,
        };
        let dod = build_definition_of_done_with_commands(
            PlanningLane::Direct,
            &elixir_stack(),
            DocumentationPlan::default(),
            reviewer_plan,
            &commands,
            std::slice::from_ref(&tagged),
            &policy,
        )
        .unwrap();
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "oracle-security")
        );
        tagged.tags.clear();
    }

    #[test]
    fn documentation_checks_are_retained_but_do_not_satisfy_coverage() {
        let documentation = DocumentationPlan {
            required: vec![DocumentationItem {
                path: "docs/README.md".into(),
                purpose: "Document the service.".into(),
                required: true,
                check_command: vec!["test".into(), "-s".into(), "docs/README.md".into()],
            }],
            owner: "owner".into(),
            ..DocumentationPlan::default()
        };
        let reviewer_plan = ReviewerPlan::for_lane(PlanningLane::FormalSpec, true);
        let policy = quality(&["test"], &[]);
        let mut test_only = BTreeMap::new();
        test_only.insert("test".into(), command(&["mix", "test"]));
        let mut wrong_policy = policy.clone();
        wrong_policy.required_kinds.push("functional".into());
        let error = build_definition_of_done_with_commands(
            PlanningLane::FormalSpec,
            &elixir_stack(),
            documentation.clone(),
            reviewer_plan.clone(),
            &test_only,
            &[],
            &wrong_policy,
        )
        .unwrap_err();
        assert!(error.contains("kind:functional"), "{error}");

        let dod = build_definition_of_done_with_commands(
            PlanningLane::FormalSpec,
            &elixir_stack(),
            documentation,
            reviewer_plan,
            &elixir_commands(),
            &[],
            &policy,
        )
        .unwrap();
        dod.validate().unwrap();
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "doc-1-docs-README-md")
        );
        assert!(
            !dod.project_checks
                .iter()
                .any(|check| check.id == "agents-contract")
        );
        assert!(dod.all_findings_block);
    }

    #[test]
    fn env_checks_can_supply_policy_coverage() {
        let mut commands = BTreeMap::new();
        commands.insert("test".into(), command(&["mix", "test"]));
        let env_checks = vec![
            SpecCheck {
                id: "oracle-functional".into(),
                kind: "functional".to_string(),
                tags: Vec::new(),
                description: "Independent functional oracle.".into(),
                command: vec!["mix".into(), "run".into()],
                expect_exit: 0,
                timeout_secs: 60,
                environment_plan_id: None,
                environment_spec_sha256: None,
            },
            SpecCheck {
                id: "oracle-negative".into(),
                kind: "negative".to_string(),
                tags: Vec::new(),
                description: "Independent negative oracle.".into(),
                command: vec!["mix".into(), "run".into(), "--bad".into()],
                expect_exit: 1,
                timeout_secs: 60,
                environment_plan_id: None,
                environment_spec_sha256: None,
            },
        ];
        let policy = quality(&["test", "functional", "negative"], &[]);
        let dod = build_definition_of_done_with_commands(
            PlanningLane::Direct,
            &elixir_stack(),
            DocumentationPlan::default(),
            ReviewerPlan::for_lane(PlanningLane::Direct, true),
            &commands,
            &env_checks,
            &policy,
        )
        .unwrap();
        dod.validate().unwrap();
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "env-test")
        );
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "oracle-functional")
        );
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "oracle-negative")
        );
        assert!(dod.all_findings_block);
    }

    #[test]
    fn legacy_builder_without_commands_uses_policy_driven_fail_closed_placeholders() {
        let stack = StackProfile {
            languages: vec!["rust".into()],
            ..StackProfile::default()
        };
        let policy = quality(&["test", "functional", "negative"], &[]);
        let dod = build_definition_of_done(
            PlanningLane::FormalSpec,
            &stack,
            DocumentationPlan::default(),
            ReviewerPlan::for_lane(PlanningLane::FormalSpec, true),
            &policy,
        );
        dod.validate().unwrap();
        assert!(dod.all_findings_block);
        for kind in ["test", "functional", "negative"] {
            assert!(dod.project_checks.iter().any(
                |check| check.id == format!("project-{kind}") && check.command == vec!["false"]
            ));
        }
        assert!(
            !dod.project_checks
                .iter()
                .any(|check| check.command.iter().any(|value| value.contains("README")))
        );

        let empty = build_definition_of_done(
            PlanningLane::Direct,
            &stack,
            DocumentationPlan::default(),
            ReviewerPlan::for_lane(PlanningLane::Direct, false),
            &QualityPolicy::default(),
        );
        assert!(empty.project_checks.is_empty());
    }
}
