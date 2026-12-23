//! Deterministic documentation baseline planning.
//!
//! The plan records which baseline documents already exist and which the
//! delivery must create. The baseline is project configuration
//! (`none`/preset/custom); there is no global AGENTS.md or OpenSpec mandate.
//! Every required document carries a deterministic structural check command so
//! "documented" is an observable fact, not a prose claim.

use std::path::Path;

use crate::lead::{
    DocumentationBaseline, DocumentationBaselineCustom, DocumentationBaselineDocument,
    DocumentationBaselinePreset,
};
use crate::planning::{DocumentationItem, DocumentationPlan, PlanningLane};

fn check_command(path: &str) -> Vec<String> {
    // A baseline document must be a regular, non-empty file with a Markdown
    // heading. This is a structural check, not a claim that prose is correct.
    vec![
        "sh".into(),
        "-c".into(),
        "test -f \"$1\" && test -s \"$1\" && grep -q '^#' \"$1\"".into(),
        "sh".into(),
        path.into(),
    ]
}

fn baseline_documents(baseline: &DocumentationBaseline) -> Vec<DocumentationBaselineDocument> {
    let preset = |items: &[(&str, &str)]| -> Vec<DocumentationBaselineDocument> {
        items
            .iter()
            .map(|(path, purpose)| DocumentationBaselineDocument {
                path: (*path).to_owned(),
                purpose: (*purpose).to_owned(),
            })
            .collect()
    };
    match baseline {
        DocumentationBaseline::Preset(DocumentationBaselinePreset::None) => Vec::new(),
        DocumentationBaseline::Preset(DocumentationBaselinePreset::Minimal) => {
            preset(&[("README.md", "Project purpose, setup and run instructions.")])
        }
        DocumentationBaseline::Preset(DocumentationBaselinePreset::Standard) => preset(&[
            ("README.md", "Project purpose, setup and run instructions."),
            (
                "docs/architecture/README.md",
                "Architecture overview and component boundaries.",
            ),
            (
                "docs/architecture/decisions/README.md",
                "Architecture decision record index and status.",
            ),
            (
                "docs/quality/definition-of-done.md",
                "Definition of Done, test strategy and evidence requirements.",
            ),
        ]),
        DocumentationBaseline::Custom(DocumentationBaselineCustom { documents }) => documents
            .iter()
            .map(|document| DocumentationBaselineDocument {
                path: document.path.clone(),
                purpose: if document.purpose.trim().is_empty() {
                    "Project documentation baseline document.".into()
                } else {
                    document.purpose.clone()
                },
            })
            .collect(),
    }
}

/// True when the configured documentation baseline is satisfied by the current
/// repository tree. `none` is always satisfied; it never produces a false
/// missing-docs planning signal.
pub fn documentation_baseline_satisfied(
    repository: &Path,
    baseline: &DocumentationBaseline,
) -> bool {
    baseline_documents(baseline)
        .iter()
        .all(|document| repository.join(&document.path).is_file())
}

/// Build the documentation plan from the project's configured baseline. The
/// lane no longer hardcodes which documents are mandatory.
pub fn build_documentation_plan(
    repository: &Path,
    _lane: PlanningLane,
    baseline: &DocumentationBaseline,
) -> DocumentationPlan {
    let mut existing = Vec::new();
    let mut required = Vec::new();
    for document in baseline_documents(baseline) {
        if repository.join(&document.path).is_file() {
            existing.push(document.path);
        } else {
            required.push(DocumentationItem {
                check_command: check_command(&document.path),
                path: document.path,
                purpose: document.purpose,
                required: true,
            });
        }
    }
    DocumentationPlan {
        existing,
        required,
        owner: "Planner".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planning::PlanningLane;
    use std::path::PathBuf;

    fn temp_repo() -> PathBuf {
        let root = std::env::temp_dir().join(format!("factory-docs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn baseline_none_requires_no_documents() {
        let root = temp_repo();
        let plan = build_documentation_plan(
            &root,
            PlanningLane::FormalSpec,
            &DocumentationBaseline::default(),
        );
        assert!(plan.required.is_empty());
        assert!(plan.existing.is_empty());
        assert!(documentation_baseline_satisfied(
            &root,
            &DocumentationBaseline::default()
        ));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn minimal_requires_only_readme_and_standard_has_no_agents_mandate() {
        let root = temp_repo();
        let minimal = DocumentationBaseline::Preset(DocumentationBaselinePreset::Minimal);
        let plan = build_documentation_plan(&root, PlanningLane::Direct, &minimal);
        assert_eq!(plan.required.len(), 1);
        assert_eq!(plan.required[0].path, "README.md");
        assert!(!documentation_baseline_satisfied(&root, &minimal));

        std::fs::write(root.join("README.md"), "# Project\n").unwrap();
        assert!(documentation_baseline_satisfied(&root, &minimal));
        let plan = build_documentation_plan(
            &root,
            PlanningLane::Delegated,
            &DocumentationBaseline::Preset(DocumentationBaselinePreset::Standard),
        );
        assert_eq!(plan.existing, vec!["README.md"]);
        assert_eq!(plan.required.len(), 3);
        assert!(
            plan.required
                .iter()
                .all(|item| !item.path.contains("AGENTS") && !item.check_command.is_empty())
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn custom_baseline_requires_exact_configured_documents() {
        let root = temp_repo();
        let baseline = DocumentationBaseline::Custom(DocumentationBaselineCustom {
            documents: vec![
                DocumentationBaselineDocument {
                    path: "docs/guide.md".into(),
                    purpose: "Guide".into(),
                },
                DocumentationBaselineDocument {
                    path: "CHANGELOG.md".into(),
                    purpose: String::new(),
                },
            ],
        });
        baseline.validate().unwrap();
        let plan = build_documentation_plan(&root, PlanningLane::FormalSpec, &baseline);
        assert_eq!(
            plan.required
                .iter()
                .map(|item| item.path.as_str())
                .collect::<Vec<_>>(),
            vec!["docs/guide.md", "CHANGELOG.md"]
        );
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/guide.md"), "# Guide\n").unwrap();
        std::fs::write(root.join("CHANGELOG.md"), "# Changes\n").unwrap();
        assert!(documentation_baseline_satisfied(&root, &baseline));
        let _ = std::fs::remove_dir_all(root);
    }
}
