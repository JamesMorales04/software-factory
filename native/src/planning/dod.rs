//! Deterministic Definition of Done construction.
//!
//! The DoD is a Core-owned contract. It binds the project checks, the
//! documentation baseline and the reviewer plan. A model may propose extra
//! checks, but it cannot remove these checks or weaken `all_findings_block`.

use std::collections::BTreeMap;

use crate::agentic::StackProfile;
use crate::lead::SpecCheck;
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

fn command_kind(key: &str) -> Option<(String, &'static str)> {
    match key {
        "build" => Some((
            "build".to_string(),
            "Build the project using the environment build command.",
        )),
        "lint" => Some((
            "lint".to_string(),
            "Lint the project using the environment lint command.",
        )),
        "format" => Some((
            "format".to_string(),
            "Check formatting using the environment format command.",
        )),
        "typecheck" => Some((
            "lint".to_string(),
            "Typecheck the project using the environment typecheck command.",
        )),
        "test" => Some((
            "test".to_string(),
            "Run the project test suite using the environment test command.",
        )),
        "functional" => Some((
            "functional".to_string(),
            "Verify functional behavior using the environment functional command.",
        )),
        "negative" => Some((
            "negative".to_string(),
            "Verify negative behavior using the environment negative command.",
        )),
        "run" => Some((
            "functional".to_string(),
            "Run the project using the environment run command.",
        )),
        _ => None,
    }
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

fn append_documentation_and_agents_checks(
    lane: PlanningLane,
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
            "functional".to_string(),
            &format!(
                "Required documentation is a regular non-empty file with a heading: {}",
                item.path
            ),
            &command,
            60,
        ));
    }
    if matches!(lane, PlanningLane::Delegated | PlanningLane::FormalSpec) {
        project_checks.push(check(
            "agents-contract",
            "functional".to_string(),
            "Verify the repository agent contract exists.",
            &["test", "-s", "AGENTS.md"],
            60,
        ));
    }
}

/// Build the minimum DoD from the environment proposal commands plus any
/// additional environment checks. The command keys are stack-agnostic and the
/// generated check ids are `env-<key>`. The contract requires at least Test,
/// Functional and Negative coverage; a `run` command may supply Functional only
/// when it is distinct from the Test command. Documentation and AGENTS checks
/// are always retained and never satisfy the executable coverage requirement.
pub fn build_definition_of_done_with_commands(
    lane: PlanningLane,
    _stack: &StackProfile,
    documentation: DocumentationPlan,
    reviewer_plan: ReviewerPlan,
    commands: &BTreeMap<String, CommandRequirement>,
    env_checks: &[SpecCheck],
) -> Result<DefinitionOfDone, String> {
    let test_command = commands.get("test");
    let mut project_checks = Vec::new();
    let mut has_test = false;
    let mut has_functional = false;
    let mut has_negative = false;

    for (key, requirement) in commands {
        let Some((kind, description)) = command_kind(key) else {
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
        match kind.as_str() {
            "test" => has_test = true,
            "functional" => has_functional = true,
            "negative" => has_negative = true,
            _ => {}
        }
        project_checks.push(environment_command_check(
            key,
            kind,
            description,
            requirement,
        ));
    }
    for env_check in env_checks {
        match env_check.kind.as_str() {
            "test" => has_test = true,
            "functional" => has_functional = true,
            "negative" => has_negative = true,
            _ => {}
        }
        project_checks.push(env_check.clone());
    }

    let mut missing = Vec::new();
    if !has_test {
        missing.push("test");
    }
    if !has_functional {
        missing.push("functional");
    }
    if !has_negative {
        missing.push("negative");
    }
    if !missing.is_empty() {
        return Err(format!(
            "definition of done cannot be established: required test/functional/negative checks are missing ({})",
            missing.join(", ")
        ));
    }

    append_documentation_and_agents_checks(lane, &documentation, &mut project_checks);
    Ok(DefinitionOfDone {
        project_checks,
        unit_checks: Vec::new(),
        documentation,
        reviewer_plan,
        all_findings_block: true,
    })
}

fn legacy_placeholder_checks() -> Vec<SpecCheck> {
    vec![
        check(
            "project-test",
            "test".to_string(),
            "Fail-closed placeholder: no environment test command was supplied.",
            &["false"],
            60,
        ),
        check(
            "project-functional",
            "functional".to_string(),
            "Fail-closed placeholder: no environment functional command was supplied.",
            &["false"],
            60,
        ),
        check(
            "project-negative",
            "negative".to_string(),
            "Fail-closed placeholder: no environment negative command was supplied.",
            &["false"],
            60,
        ),
    ]
}

/// Legacy DoD builder for callers without environment commands. It delegates
/// to the command-aware builder with empty commands; when that contract cannot
/// be established it emits explicit fail-closed placeholders instead of a
/// documentation-only check.
pub fn build_definition_of_done(
    lane: PlanningLane,
    stack: &StackProfile,
    documentation: DocumentationPlan,
    reviewer_plan: ReviewerPlan,
) -> DefinitionOfDone {
    let empty = BTreeMap::new();
    match build_definition_of_done_with_commands(
        lane,
        stack,
        documentation.clone(),
        reviewer_plan.clone(),
        &empty,
        &[],
    ) {
        Ok(definition) => definition,
        Err(_) => {
            let mut project_checks = legacy_placeholder_checks();
            append_documentation_and_agents_checks(lane, &documentation, &mut project_checks);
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

    #[test]
    fn arbitrary_language_commands_generate_stack_agnostic_checks() {
        let commands = elixir_commands();
        let dod = build_definition_of_done_with_commands(
            PlanningLane::FormalSpec,
            &elixir_stack(),
            DocumentationPlan::default(),
            ReviewerPlan::for_lane(PlanningLane::FormalSpec, true),
            &commands,
            &[],
        )
        .unwrap();
        dod.validate().unwrap();
        assert!(dod.all_findings_block);
        for (key, kind) in [
            ("build", "build".to_string()),
            ("format", "format".to_string()),
            ("functional", "functional".to_string()),
            ("lint", "lint".to_string()),
            ("negative", "negative".to_string()),
            ("test", "test".to_string()),
            ("typecheck", "lint".to_string()),
        ] {
            let check = dod
                .project_checks
                .iter()
                .find(|check| check.id == format!("env-{key}"))
                .unwrap_or_else(|| panic!("missing env-{key}"));
            assert_eq!(check.kind, kind);
            assert_eq!(check.command, commands[key].argv);
            assert!(!check.id.contains("elixir"));
            assert!(!check.id.contains("rust"));
            assert!(!check.command.iter().any(|value| value.contains("cargo")));
        }
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "agents-contract")
        );
    }

    #[test]
    fn missing_functional_or_negative_returns_an_explicit_error() {
        let stack = elixir_stack();
        let reviewer_plan = ReviewerPlan::for_lane(PlanningLane::FormalSpec, true);

        let mut test_only = BTreeMap::new();
        test_only.insert("test".into(), command(&["mix", "test"]));
        let error = build_definition_of_done_with_commands(
            PlanningLane::FormalSpec,
            &stack,
            DocumentationPlan::default(),
            reviewer_plan.clone(),
            &test_only,
            &[],
        )
        .unwrap_err();
        assert!(
            error.contains("required test/functional/negative"),
            "{error}"
        );
        assert!(error.contains("functional"), "{error}");
        assert!(error.contains("negative"), "{error}");

        let mut same_run = test_only.clone();
        same_run.insert("run".into(), command(&["mix", "test"]));
        assert!(
            build_definition_of_done_with_commands(
                PlanningLane::FormalSpec,
                &stack,
                DocumentationPlan::default(),
                reviewer_plan.clone(),
                &same_run,
                &[],
            )
            .is_err()
        );

        let mut distinct_run = BTreeMap::new();
        distinct_run.insert("test".into(), command(&["mix", "test"]));
        distinct_run.insert("run".into(), command(&["mix", "run"]));
        let error = build_definition_of_done_with_commands(
            PlanningLane::FormalSpec,
            &stack,
            DocumentationPlan::default(),
            reviewer_plan.clone(),
            &distinct_run,
            &[],
        )
        .unwrap_err();
        assert!(error.contains("missing (negative)"), "{error}");

        let mut complete = distinct_run;
        complete.insert(
            "negative".into(),
            command(&["mix", "test", "test/negative_test.exs"]),
        );
        let dod = build_definition_of_done_with_commands(
            PlanningLane::FormalSpec,
            &stack,
            DocumentationPlan::default(),
            reviewer_plan,
            &complete,
            &[],
        )
        .unwrap();
        assert!(dod.project_checks.iter().any(|check| check.id == "env-run"));
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.kind == "functional")
        );
    }

    #[test]
    fn documentation_and_agents_checks_are_retained_but_do_not_satisfy_coverage() {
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
        let mut test_only = BTreeMap::new();
        test_only.insert("test".into(), command(&["mix", "test"]));
        let error = build_definition_of_done_with_commands(
            PlanningLane::FormalSpec,
            &elixir_stack(),
            documentation.clone(),
            reviewer_plan.clone(),
            &test_only,
            &[],
        )
        .unwrap_err();
        assert!(error.contains("functional"), "{error}");

        let dod = build_definition_of_done_with_commands(
            PlanningLane::FormalSpec,
            &elixir_stack(),
            documentation,
            reviewer_plan,
            &elixir_commands(),
            &[],
        )
        .unwrap();
        dod.validate().unwrap();
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "doc-1-docs-README-md")
        );
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "agents-contract")
        );
        assert!(dod.all_findings_block);
    }

    #[test]
    fn env_checks_can_supply_functional_and_negative_coverage() {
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
        let dod = build_definition_of_done_with_commands(
            PlanningLane::Direct,
            &elixir_stack(),
            DocumentationPlan::default(),
            ReviewerPlan::for_lane(PlanningLane::Direct, true),
            &commands,
            &env_checks,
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
    fn legacy_builder_without_commands_uses_fail_closed_placeholders() {
        let stack = StackProfile {
            languages: vec!["rust".into()],
            ..StackProfile::default()
        };
        let dod = build_definition_of_done(
            PlanningLane::FormalSpec,
            &stack,
            DocumentationPlan::default(),
            ReviewerPlan::for_lane(PlanningLane::FormalSpec, true),
        );
        dod.validate().unwrap();
        assert!(dod.all_findings_block);
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "project-test")
        );
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "project-functional")
        );
        assert!(
            dod.project_checks
                .iter()
                .any(|check| check.id == "project-negative")
        );
        assert!(
            !dod.project_checks
                .iter()
                .any(|check| check.command.iter().any(|value| value.contains("README")))
        );
    }
}
