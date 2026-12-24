#!/usr/bin/env python3
"""Unit tests for the deterministic Refactor 2 audit scanner."""

from __future__ import annotations

import importlib.util
import sys
import tempfile
import unittest
from pathlib import Path

SCANNER_PATH = Path(__file__).with_name("audit-refactor-2.py")


def load_scanner():
    spec = importlib.util.spec_from_file_location("audit_refactor_2", SCANNER_PATH)
    module = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


SCANNER = load_scanner()


def write(root: Path, relative: str, content: str) -> None:
    path = root / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


class AuditRefactor2Tests(unittest.TestCase):
    def audit(self, files: dict[str, str]):
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            for relative, content in files.items():
                write(root, relative, content)
            return SCANNER.scan_repository(root)

    def kinds(self, files: dict[str, str]) -> list[str]:
        findings, _ = self.audit(files)
        return [match.kind for match in findings]

    def test_detects_semantic_toggle_and_legacy_reviewer_role(self) -> None:
        kinds = self.kinds(
            {
                "native/src/db/runtime_settings.rs": (
                    "pub semantic_review_enabled: bool,\n"
                    "let semanticReviewEnabled = true;\n"
                ),
                "native/src/execution_policy.rs": (
                    "enum InferenceRole { Semantic" "Reviewer }\n"
                    'const ROLE: &str = "SEMANTIC_'
                    'REVIEWER";\n'
                ),
            }
        )
        self.assertEqual(kinds.count("semantic_review_toggle"), 2)
        self.assertEqual(kinds.count("legacy_reviewer_role_active"), 2)

    def test_detects_legacy_quality_receipts_route_but_allows_404_fallback(self) -> None:
        kinds = self.kinds(
            {
                "native/src/bin/core.rs": (
                    '.route("/quality/receipts", post(quality_receipt))\n'
                    '.route("/quality/receipts", any(office_route_not_found))\n'
                ),
                "native/tests/e2e_dispatch_negative.rs": (
                    'client.post(format!("{base_url}/quality/receipts"))\n'
                ),
            }
        )
        # The active POST route and the integration test are findings; the
        # explicit 404 fallback is excluded with a reported reason.
        self.assertEqual(kinds.count("quality_receipts_legacy_route"), 2)

    def test_detects_free_role_prompts_in_scoped_files_only(self) -> None:
        kinds = self.kinds(
            {
                "native/src/lead_model.rs": (
                    '"You are the bounded Intelligent Lead"\n'
                    "fn assessment_prompt() -> String { format!(\"x\") }\n"
                ),
                "native/src/bin/core.rs": (
                    "let system_prompt = format!(\"You are the bounded Planner\");\n"
                    "fn planner_prompt() -> String { todo!() }\n"
                ),
                "native/src/planning/prompts.rs": (
                    "pub fn role_prompt() -> String { format!(\"x\") }\n"
                ),
                "native/src/agent_runtime/mod.rs": 'let text = "You are the bounded";\n',
            }
        )
        self.assertEqual(kinds.count("free_role_prompt_literal"), 2)
        self.assertGreaterEqual(kinds.count("free_role_prompt_builder"), 3)
        self.assertEqual(kinds.count("planning_prompts_public_constructor"), 1)

    def test_detects_free_text_reviewer_override_inputs_and_missing_select(self) -> None:
        kinds = self.kinds(
            {
                "office/src/components/agent-roles/ReviewerOverrides.tsx": (
                    "export function ReviewerOverrides() {\n"
                    "  return <form onSubmit={save}><input value={model} onChange={setModel} /></form>;\n"
                    "}\n"
                ),
                "office/src/components/agent-roles/AgentRoleEditor.tsx": (
                    "const draft = { provider: 'x' };\n"
                    "<input value={draft.provider} />\n"
                ),
            }
        )
        self.assertEqual(kinds.count("reviewer_override_free_text_input"), 1)
        self.assertEqual(kinds.count("reviewer_override_missing_select"), 1)

    def test_select_based_reviewer_override_passes(self) -> None:
        kinds = self.kinds(
            {
                "office/src/components/agent-roles/ReviewerOverrides.tsx": (
                    "export function ReviewerOverrides() {\n"
                    "  const save = () => api.put('/agent-roles/reviewer/reviewer-overrides', {});\n"
                    "  return <form onSubmit={save}><Select value={model} onChange={setModel} /></form>;\n"
                    "}\n"
                )
            }
        )
        self.assertEqual(kinds, [])

    def test_excludes_historical_docs_migrations_and_reports_each_match(self) -> None:
        findings, excluded = self.audit(
            {
                "docs/implementation/refactor-2-verification-report.md": (
                    "semantic_review_enabled\n"
                ),
                "docs/implementation/current-guidance.md": (
                    "semantic_review_enabled\n"
                ),
                "migrations/0126_retire.sql": "DROP COLUMN semantic_review_enabled;\n",
                ".sqlx/query-abc.json": '{"query":"UPDATE ... semantic_review_enabled"}\n',
                "native/tests/refactor_2_gate_quality.rs": (
                    'assert!(!source.contains("semantic_review_enabled"));\n'
                    "const LEGACY_ROUTE: &str = \"/quality/receipts\";\n"
                ),
                "native/src/agent_runtime/review_fleet.rs": (
                    'assert!(serde_json::from_str("\'SEMANTIC_'
                    'REVIEWER\'").is_err());\n'
                ),
            }
        )
        # Historical implementation docs are excluded explicitly; a non-historical
        # implementation doc is still scanned and reported as a finding.
        self.assertEqual(
            [(match.path, match.kind) for match in findings],
            [("docs/implementation/current-guidance.md", "semantic_review_toggle")],
        )
        flat = [match for items in excluded.values() for match in items]
        self.assertGreaterEqual(len(flat), 4)
        reasons = set(excluded)
        self.assertIn(
            "historical implementation report/plan documents the removed toggle, route and prompts",
            reasons,
        )
        self.assertIn(
            "new R2 verification test asserts legacy symbols/routes/prompts are absent",
            reasons,
        )
        self.assertIn(
            "negative unit test asserts ReviewerRole rejects the retired reviewer role",
            reasons,
        )


if __name__ == "__main__":
    unittest.main()
