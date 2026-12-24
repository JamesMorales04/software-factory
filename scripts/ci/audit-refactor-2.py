#!/usr/bin/env python3
"""Deterministic audit for the Refactor 2 contracts (R2-1..R2-5).

This scanner complements `scripts/ci/audit-agent-execution-cutover.py` and
detects active Refactor 2 violations:

  * the retired semantic-review toggle (`semantic_review_enabled`,
    `semanticReviewEnabled`);
  * active capitalized/CAPS semantic reviewer role vocabulary (the retired
    enum/role identifiers);
  * the legacy non-canonical `/quality/receipts` route;
  * free-form role prompts in `lead_model.rs`, `planning/prompts.rs` and
    `bin/core.rs` (`You are the bounded`, `system_prompt = format!`,
    `prompt: format!`, prompt builder functions, public constructors in the
    retired `planning/prompts.rs` module);
  * reviewer override editing in Office that uses free-text `<input>` /
    `<textarea>` controls instead of `<Select>` dropdowns.

Every match is reported as a finding (exit 1) or matched by an explicit,
narrow exclusion below. Exclusions are always reported with path, line, kind
and reason; nothing is silently suppressed. This is static evidence only and
does not replace tests, Compose/Optical acceptance or independent verification.
"""

from __future__ import annotations

import argparse
import re
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Iterable

SKIP_DIRS = {
    ".git",
    ".hg",
    ".svn",
    "target",
    "node_modules",
    "vendor",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".cache",
    ".opencode",
}

TEXT_SUFFIXES = {
    "",
    ".rs",
    ".py",
    ".mjs",
    ".js",
    ".cjs",
    ".ts",
    ".tsx",
    ".jsx",
    ".json",
    ".yaml",
    ".yml",
    ".toml",
    ".md",
    ".sh",
    ".ps1",
    ".sql",
    ".html",
    ".css",
    ".txt",
    ".conf",
    ".env",
    ".ini",
    ".lock",
}

PATTERNS: list[tuple[str, re.Pattern[str]]] = [
    (
        "semantic_review_toggle",
        re.compile(r"\bsemantic[_-]?review[_-]?enabled\b", re.IGNORECASE),
    ),
    (
        "legacy_reviewer_role_active",
        re.compile(r"\b(?:Semantic" r"Reviewer|SEMANTIC_" r"REVIEWER)\b"),
    ),
    (
        "quality_receipts_legacy_route",
        re.compile(r"/quality/receipts\b"),
    ),
]

FREE_PROMPT_FILES = {
    "native/src/lead_model.rs",
    "native/src/planning/prompts.rs",
    "native/src/bin/core.rs",
}
FREE_PROMPT_LITERAL = re.compile(r"\bYou are the bounded\b")
FREE_PROMPT_FORMAT = re.compile(
    r"\b(?:system_prompt|prompt)\s*[:=]\s*format!\s*\("
)
FREE_PROMPT_BUILDER_FN = re.compile(
    r"\bfn\s+[a-z0-9_]*_?prompt\s*\([^)]*\)\s*->\s*(?:Result<)?String",
    re.MULTILINE,
)
PLANNING_PROMPTS_PUBLIC = re.compile(
    r"^\s*pub(?:\([^)]*\))?\s+(?:fn|struct|enum|trait|type|const|static)\b"
)
FORMAT_CALL = re.compile(r"\bformat!\s*\(")

REVIEWER_OVERRIDE_FREE_INPUT = re.compile(
    r"<\s*(?:input|Input|textarea|Textarea|TextInput|TextField)\b|\bcontentEditable\b"
)
REVIEWER_OVERRIDE_SELECT = re.compile(r"<\s*Select\b")
REVIEWER_OVERRIDE_EDIT_INDICATOR = re.compile(
    r"\b(?:onSave|onChange|onSubmit|handleSave|saveOverride|"
    r"setAgentReviewerOverride|updateAgentRole|useMutation|mutate)\b|"
    r"\b(?:fetch|api)\.(?:put|post|patch|delete)\b"
)


@dataclass(frozen=True)
class ExclusionRule:
    path_glob: str
    kinds: frozenset[str] | None
    line_regex: re.Pattern[str] | None
    reason: str


def _glob_match(path: str, glob: str) -> bool:
    from fnmatch import fnmatch

    if glob.endswith("/**"):
        prefix = glob[:-3]
        return path == prefix or path.startswith(prefix + "/")
    return fnmatch(path, glob)


# Narrow, explicitly reasoned exclusions. Only the historical evidence archive,
# SQL migrations and the generated sqlx offline cache are broad paths;
# documentation exclusions name the exact normative/superseded contracts and
# historical implementation records that legitimately define the retired
# vocabulary. Code exclusions are single-file + kind/line-pattern narrow and
# reported.
EXCLUSIONS: list[ExclusionRule] = [
    ExclusionRule(
        "docs/evidence/**",
        None,
        None,
        "historical evidence archive (provenance; not active vocabulary)",
    ),
    *[
        ExclusionRule(
            path,
            None,
            None,
            "normative/superseded contract defines the removed vocabulary and its absence",
        )
        for path in (
            "docs/contracts/agent-roles.md",
            "docs/contracts/semantic-review-s4c.md",
        )
    ],
    *[
        ExclusionRule(
            path,
            None,
            None,
            "historical implementation report/plan documents the removed toggle, route and prompts",
        )
        for path in (
            "docs/implementation/agent-execution-cutover-verification-report.md",
            "docs/implementation/agent-roles-s5-reviewers.md",
            "docs/implementation/next-refactor-plan.md",
            "docs/implementation/office-execution-policy-v2-contract-2026-10-28.md",
            "docs/implementation/refactor-2-ownership.md",
            "docs/implementation/refactor-2-verification-report.md",
        )
    ],
    *[
        ExclusionRule(
            path,
            None,
            None,
            "ADR decision/amendment record documents the superseded vocabulary and cutover decision",
        )
        for path in (
            "docs/architecture/decisions/ADR-0033-provider-agnostic-review-and-bounded-autonomy.md",
            "docs/architecture/decisions/ADR-0037-agent-topology-context-and-composition.md",
            "docs/architecture/decisions/ADR-0039-quality-first-planning-and-stack-selection.md",
            "docs/architecture/decisions/ADR-0049-per-role-agents-and-operation-supervision.md",
            "docs/architecture/decisions/ADR-0052-agent-execution-cutover.md",
            "docs/architecture/decisions/README.md",
        )
    ],
    ExclusionRule(
        "docs/architecture/MASTER.md",
        None,
        None,
        "architecture status records the removed vocabulary in the target",
    ),
    *[
        ExclusionRule(
            path,
            None,
            None,
            "product/parity documentation records the cutover target vocabulary and absence",
        )
        for path in (
            "docs/product/capabilities.yaml",
            "docs/product/office-parity.json",
            "docs/product/office-ux-wave2-uat-2026-10-28.md",
        )
    ],
    ExclusionRule(
        "docs/README.md",
        None,
        None,
        "documentation index",
    ),
    ExclusionRule(
        "migrations/**",
        None,
        None,
        "SQL migrations add/remove/map legacy columns and routes explicitly",
    ),
    ExclusionRule(
        ".sqlx/**",
        None,
        None,
        "generated sqlx offline query cache; not executable and refreshed with queries",
    ),
    ExclusionRule(
        "scripts/ci/audit-refactor-2.py",
        None,
        None,
        "audit scanner pattern definitions and exclusion rules (not product code)",
    ),
    ExclusionRule(
        "scripts/ci/test_audit_refactor_2.py",
        None,
        None,
        "audit self-test fixtures containing the patterns under test",
    ),
    ExclusionRule(
        "scripts/ci/audit-agent-execution-cutover.py",
        frozenset({"legacy_reviewer_role_active"}),
        None,
        "cutover audit scanner pattern definitions for the retired reviewer role",
    ),
    ExclusionRule(
        "native/src/db/tests.rs",
        None,
        None,
        "migration unit tests: 0123/0126/0128 upgrade fixtures and assertions that legacy roles disappear",
    ),
    ExclusionRule(
        "native/tests/refactor_2_gate_quality.rs",
        frozenset(
            {
                "semantic_review_toggle",
                "legacy_reviewer_role_active",
                "quality_receipts_legacy_route",
                "free_role_prompt_literal",
                "free_role_prompt_builder",
                "planning_prompts_public_constructor",
            }
        ),
        None,
        "new R2 verification test asserts legacy symbols/routes/prompts are absent",
    ),
    ExclusionRule(
        "native/src/agent_runtime/review_fleet.rs",
        frozenset({"legacy_reviewer_role_active"}),
        re.compile(r"SEMANTIC_" r"REVIEWER.*is_err"),
        "negative unit test asserts ReviewerRole rejects the retired reviewer role",
    ),
    ExclusionRule(
        "native/src/bin/core.rs",
        frozenset({"quality_receipts_legacy_route"}),
        re.compile(r"office_route_not_found"),
        "explicit 404 fallback for retired Office route; it never serves receipts",
    ),
]


@dataclass(frozen=True)
class Match:
    kind: str
    path: str
    line: int
    text: str


def candidate_files(root: Path) -> list[Path]:
    files: list[Path] = []
    for path in root.rglob("*"):
        if not path.is_file():
            continue
        rel_parts = path.relative_to(root).parts
        if any(part in SKIP_DIRS for part in rel_parts):
            continue
        if path.suffix.lower() not in TEXT_SUFFIXES:
            continue
        files.append(path)
    return sorted(files)


def read_text(path: Path) -> str | None:
    try:
        data = path.read_bytes()
    except OSError:
        return None
    if b"\x00" in data[:4096]:
        return None
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        return None


def line_for_offset(text: str, offset: int) -> int:
    return text.count("\n", 0, offset) + 1


def is_reviewer_override_component(rel: str, text: str) -> bool:
    if not rel.startswith("office/src/") or not rel.endswith((".tsx", ".ts")):
        return False
    name = rel.rsplit("/", 1)[-1].lower()
    if "reviewer" in name and "override" in name:
        return True
    if not rel.startswith("office/src/components/agent-roles/"):
        return False
    return (
        "reviewerSpecializationOverrides" in text
        or "reviewer-overrides" in text
        or "reviewerSpecializationOverride" in text
    )


def scan_text_file(root: Path, path: Path, text: str) -> list[Match]:
    rel = path.relative_to(root).as_posix()
    matches: list[Match] = []
    lines = text.splitlines()
    prompt_builder_lines: set[int] = set()
    if rel in FREE_PROMPT_FILES:
        for builder in FREE_PROMPT_BUILDER_FN.finditer(text):
            prompt_builder_lines.add(line_for_offset(text, builder.start()))
    for number, line in enumerate(lines, start=1):
        for kind, pattern in PATTERNS:
            if pattern.search(line):
                matches.append(
                    Match(kind, rel, number, line.strip()[:240])
                )
        if rel in FREE_PROMPT_FILES:
            if FREE_PROMPT_LITERAL.search(line):
                matches.append(
                    Match(
                        "free_role_prompt_literal",
                        rel,
                        number,
                        line.strip()[:240],
                    )
                )
            if FREE_PROMPT_FORMAT.search(line) or number in prompt_builder_lines:
                matches.append(
                    Match(
                        "free_role_prompt_builder",
                        rel,
                        number,
                        line.strip()[:240],
                    )
                )
            if rel == "native/src/planning/prompts.rs" and (
                PLANNING_PROMPTS_PUBLIC.search(line)
                or FORMAT_CALL.search(line)
            ):
                matches.append(
                    Match(
                        "planning_prompts_public_constructor",
                        rel,
                        number,
                        line.strip()[:240],
                    )
                )
    if is_reviewer_override_component(rel, text):
        for number, line in enumerate(lines, start=1):
            if REVIEWER_OVERRIDE_FREE_INPUT.search(line):
                matches.append(
                    Match(
                        "reviewer_override_free_text_input",
                        rel,
                        number,
                        line.strip()[:240],
                    )
                )
        indicator = REVIEWER_OVERRIDE_EDIT_INDICATOR.search(text)
        if indicator and not REVIEWER_OVERRIDE_SELECT.search(text):
            matches.append(
                Match(
                    "reviewer_override_missing_select",
                    rel,
                    line_for_offset(text, indicator.start()),
                    "reviewer override editor has edit controls without <Select>",
                )
            )
    return matches


def scan_repository(root: Path) -> tuple[list[Match], dict[str, list[Match]]]:
    raw: list[Match] = []
    for path in candidate_files(root):
        text = read_text(path)
        if text is None:
            continue
        raw.extend(scan_text_file(root, path, text))
    findings: list[Match] = []
    excluded: dict[str, list[Match]] = {}
    seen: set[tuple[str, str, int, str]] = set()
    for match in raw:
        key = (match.kind, match.path, match.line, match.text)
        if key in seen:
            continue
        seen.add(key)
        matched_rule: ExclusionRule | None = None
        for rule in EXCLUSIONS:
            if not _glob_match(match.path, rule.path_glob):
                continue
            if rule.kinds is not None and match.kind not in rule.kinds:
                continue
            if rule.line_regex is not None and not rule.line_regex.search(
                match.text
            ):
                continue
            matched_rule = rule
            break
        if matched_rule is None:
            findings.append(match)
        else:
            excluded.setdefault(matched_rule.reason, []).append(match)
    findings.sort(key=lambda item: (item.path, item.line, item.kind, item.text))
    for items in excluded.values():
        items.sort(key=lambda item: (item.path, item.line, item.kind, item.text))
    return findings, excluded


def main(argv: Iterable[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--root",
        default=str(Path(__file__).resolve().parents[2]),
        help="repository/worktree root to audit",
    )
    parser.add_argument(
        "--quiet-exclusions",
        action="store_true",
        help="do not print each excluded historical/normative/migration match",
    )
    args = parser.parse_args(list(argv) if argv is not None else None)
    root = Path(args.root).resolve()
    findings, excluded = scan_repository(root)
    excluded_count = sum(len(items) for items in excluded.values())
    print(
        f"refactor-2 audit: root={root} "
        f"findings={len(findings)} exclusions={excluded_count}"
    )
    if excluded:
        print("\nEXCLUDED (explicit allowlist; reason per match):")
        for reason in sorted(excluded):
            items = excluded[reason]
            print(f"  [{len(items)}] {reason}")
            if not args.quiet_exclusions:
                for match in items:
                    print(
                        f"      {match.path}:{match.line} "
                        f"({match.kind}) {match.text}"
                    )
    if findings:
        print(
            "\nFINDINGS (active Refactor 2 violations that must be fixed or justified):"
        )
        for match in findings:
            print(
                f"  {match.path}:{match.line} "
                f"({match.kind}) {match.text}"
            )
        print(f"\nFAIL: {len(findings)} active Refactor 2 finding(s) remain")
        return 1
    print("\nPASS: no active Refactor 2 findings")
    return 0


if __name__ == "__main__":
    sys.exit(main())
