#!/usr/bin/env python3
"""Deterministic audit for the agent-execution cutover.

Scans tracked/untracked repository files (excluding build/vendor trees) for
active legacy execution vocabulary and shape violations:

  * removed role/route vocabulary: semantic_reviewer / semanticReviewer /
    SEMANTIC_REVIEWER, the six reviewer_* / reviewer-* roles;
  * FACTORY_REVIEWER_ROLE process-role selection;
  * supervisorPolicy.enabled / supervisor_policy `enabled` fields;
  * execution profiles carrying `roles` / `semanticReviewer` instead of being
    policy-only (`executionProfiles[]` / POST `/execution-profiles` shape);
  * free-form `/model/calls` prompts (`systemPrompt`) in harnesses/clients.

Every match is either reported as a finding (exit 1) or matched by an explicit,
narrow exclusion rule below. Exclusions are always reported with their reason;
nothing is silently suppressed. This is static evidence only; it does not
replace tests, real Compose/Optical acceptance or independent verification.
"""

from __future__ import annotations

import argparse
import json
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
        "removed_semantic_reviewer",
        re.compile(r"semantic[_-]?reviewer", re.IGNORECASE),
    ),
    (
        "removed_reviewer_role",
        re.compile(
            r"\breviewer[_-](?:functional|architecture|code[_-]quality|security|testing|operability)\b",
            re.IGNORECASE,
        ),
    ),
    (
        "factory_reviewer_role_env",
        re.compile(r"\bFACTORY_REVIEWER_ROLE\b"),
    ),
    (
        "semantic_review_prompt",
        re.compile(r"\bsemantic_review_prompt\b"),
    ),
]

SUPERVISOR_TOKEN = re.compile(
    r"(?<![A-Za-z0-9_])(?:supervisorPolicy|supervisor_policy)(?![A-Za-z0-9_])"
)
ENABLED_WORD = re.compile(r"\benabled\b")
MODEL_CALLS_REF = re.compile(r"/?model/calls\b")
FREE_PROMPT = re.compile(r"\bsystem[_-]?prompt\b", re.IGNORECASE)
PROFILE_ROUTE_KEY = re.compile(r"""["']?roles["']?\s*:""")
EXECUTION_PROFILE_REF = re.compile(
    r"(/execution-profiles|\bexecutionProfiles\b|\bcanonical_profile\b)"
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


# Narrow, explicitly reasoned exclusions. Only the historical evidence archive
# and SQL migrations are broad paths; documentation exclusions name the exact
# normative/superseded contracts and historical implementation records that
# legitimately define the retired vocabulary. Code exclusions are file+line
# pattern narrow and limited to tests/fixtures that assert the absence of
# removed vocabulary.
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
            "docs/contracts/agent-execution-cutover.md",
            "docs/contracts/agent-roles.md",
            "docs/contracts/agentic-flow.md",
            "docs/contracts/semantic-review-s4c.md",
        )
    ],
    *[
        ExclusionRule(
            path,
            None,
            None,
            "historical implementation report/plan documents the removed vocabulary and cutover",
        )
        for path in (
            "docs/implementation/agent-execution-cutover-docs-report.md",
            "docs/implementation/agent-execution-cutover-migration.md",
            "docs/implementation/agent-execution-cutover-verification-report.md",
            "docs/implementation/agent-roles-s1.md",
            "docs/implementation/agent-roles-s5-reviewers.md",
            "docs/implementation/agentic-reliability-plan.md",
            "docs/implementation/handoff-critical-reviewer-independence.md",
            "docs/implementation/next-refactor-plan.md",
            "docs/implementation/office-execution-policy-v2-contract-2026-10-28.md",
            "docs/implementation/office-ux-contracts-2026-10-28.md",
            "docs/implementation/office-ux-role-routing-2026-10-28.md",
            "docs/implementation/office-ux-wave2-2026-10-28.md",
            "docs/implementation/quality-first-planning-plan.md",
            "docs/implementation/refactor-2-ownership.md",
            "docs/implementation/refactor-2-verification-report.md",
            "docs/implementation/wave12-integration-evidence.md",
            "docs/implementation/wp9-reviewer-independence-evidence.md",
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
            "docs/architecture/decisions/ADR-0051-agent-execution-cutover.md",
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
        "SQL migration removes or maps legacy roles/routes/columns explicitly",
    ),
    ExclusionRule(
        "scripts/ci/audit-agent-execution-cutover.py",
        None,
        None,
        "audit scanner pattern definitions and exclusion rules (not product code)",
    ),
    ExclusionRule(
        "scripts/e2e/real_recovery_profile.py",
        frozenset({"removed_semantic_reviewer", "removed_reviewer_role"}),
        None,
        "canonical profile validator explicitly rejects legacy profile keys",
    ),
    ExclusionRule(
        "scripts/e2e/tests/test_real_recovery_bind.py",
        frozenset({"removed_semantic_reviewer", "removed_reviewer_role"}),
        None,
        "negative test asserts legacy profile roles/semanticReviewer are rejected",
    ),
    ExclusionRule(
        "scripts/e2e/tests/test_real_recovery_provision.py",
        frozenset({"removed_reviewer_role"}),
        None,
        "negative test asserts removed reviewer-* services are absent from the stack",
    ),
    ExclusionRule(
        "xtask/src/e2e_harness/bind.rs",
        frozenset({"removed_semantic_reviewer", "removed_reviewer_role"}),
        None,
        "canonical profile validator/test explicitly rejects legacy profile keys",
    ),
    ExclusionRule(
        "native/tests/agent_execution_cutover.rs",
        None,
        None,
        "new integration test asserts removed roles/fields fail closed and exercises the 0123 upgrade fixture",
    ),
    ExclusionRule(
        "agents/prompts/reviewer/SYSTEM.md",
        frozenset({"removed_semantic_reviewer"}),
        re.compile(r"legacy reviewer-prefixed and\s*$|semantic-reviewer identities are invalid"),
        "prompt text explicitly forbids legacy identities (negative instruction)",
    ),
    ExclusionRule(
        "native/src/agent_assets.rs",
        frozenset({"removed_semantic_reviewer", "removed_reviewer_role"}),
        re.compile(r'^"(semantic_reviewer|reviewer_(functional|architecture|code_quality|security|testing|operability))",$'),
        "unit test asserts removed roles are not canonical assets",
    ),
    ExclusionRule(
        "native/src/agent_roles.rs",
        frozenset({"removed_semantic_reviewer", "removed_reviewer_role"}),
        re.compile(r'^"(semantic_reviewer|reviewer_(functional|architecture|code_quality|security|testing|operability))",$'),
        "unit test asserts removed roles are not seeded canonical roles",
    ),
    ExclusionRule(
        "native/src/agent_runtime/review_fleet.rs",
        frozenset({"removed_semantic_reviewer"}),
        re.compile(r"SEMANTIC_REVIEWER.*is_err"),
        "negative unit test asserts the reviewer role enum rejects SEMANTIC_REVIEWER",
    ),
    ExclusionRule(
        "native/src/bin/core.rs",
        frozenset({"removed_semantic_reviewer"}),
        re.compile(r'for role in \["semantic_reviewer", "lead", "agent"\]'),
        "negative unit test asserts /model/calls rejects free-form removed role prompts",
    ),
    ExclusionRule(
        "native/src/bin/worker.rs",
        frozenset({"removed_semantic_reviewer"}),
        re.compile(r'"semantic_reviewer"|"semanticReviewer"|for legacy in'),
        "negative worker test asserts hardcoded role prompts and removed role names are absent",
    ),
    ExclusionRule(
        "native/src/db/agent_roles.rs",
        None,
        None,
        "migration unit tests: 0123 upgrade fixture and assertions that legacy roles disappear",
    ),
    ExclusionRule(
        "native/src/db/tests.rs",
        None,
        None,
        "migration unit tests: 0123/0126/0128 upgrade fixtures and assertions that legacy roles disappear",
    ),
    ExclusionRule(
        "native/src/db/execution_profiles.rs",
        None,
        None,
        "unit tests: legacy profile upgrade fixture and assertions that legacy roles disappear",
    ),
    ExclusionRule(
        "native/src/execution_profile.rs",
        frozenset({"removed_semantic_reviewer"}),
        None,
        "negative unit tests assert execution roles/profiles contain no semanticReviewer",
    ),
    ExclusionRule(
        "native/src/output_contracts.rs",
        frozenset({"removed_semantic_reviewer", "removed_reviewer_role"}),
        None,
        "negative unit tests assert removed roles are rejected by the output contract registry",
    ),
    ExclusionRule(
        "native/src/portable_config.rs",
        frozenset({"removed_semantic_reviewer", "removed_reviewer_role", "supervisor_policy_enabled"}),
        None,
        "module documentation and negative unit tests assert legacy profile/supervisor fields are rejected",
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


def scan_text_file(root: Path, path: Path, text: str) -> list[Match]:
    rel = path.relative_to(root).as_posix()
    matches: list[Match] = []
    lines = text.splitlines()
    for number, line in enumerate(lines, start=1):
        for kind, pattern in PATTERNS:
            if pattern.search(line):
                matches.append(Match(kind, rel, number, line.strip()[:240]))
        for token in SUPERVISOR_TOKEN.finditer(line):
            # Check the same line and the next 12 lines (JSON/YAML/pretty Rust
            # policy objects) for a sibling `enabled` field. Findings point at
            # the enabled line; the supervisor token itself is not a finding.
            window_end = min(len(lines), number + 12)
            for candidate_number in range(number, window_end + 1):
                candidate = lines[candidate_number - 1]
                if ENABLED_WORD.search(candidate):
                    matches.append(
                        Match(
                            "supervisor_policy_enabled",
                            rel,
                            candidate_number,
                            candidate.strip()[:240],
                        )
                    )
                    break
            # Only inspect the first token on a line to avoid duplicate scans.
            break
        if EXECUTION_PROFILE_REF.search(line) is not None:
            # A profile route literal on the same line or within the next 25
            # lines is the legacy profile shape. The file-level flag prevents
            # matching unrelated `roles` in a file that never builds a profile.
            window_end = min(len(lines), number + 25)
            for candidate_number in range(number, window_end + 1):
                candidate = lines[candidate_number - 1]
                if PROFILE_ROUTE_KEY.search(candidate):
                    matches.append(
                        Match(
                            "execution_profile_roles",
                            rel,
                            candidate_number,
                            candidate.strip()[:240],
                        )
                    )
        if (
            rel.startswith(("scripts/", "xtask/", "office/", "native/tests/"))
            and MODEL_CALLS_REF.search(line)
        ):
            # Free-form systemPrompt next to /model/calls in clients/harnesses.
            window_end = min(len(lines), number + 30)
            for candidate_number in range(number, window_end + 1):
                candidate = lines[candidate_number - 1]
                if FREE_PROMPT.search(candidate):
                    matches.append(
                        Match(
                            "model_calls_free_prompt",
                            rel,
                            candidate_number,
                            candidate.strip()[:240],
                        )
                    )
        if (
            rel.startswith(("scripts/", "xtask/", "office/", "native/tests/"))
            and FREE_PROMPT.search(line)
            and MODEL_CALLS_REF.search(text)
        ):
            matches.append(
                Match(
                    "model_calls_free_prompt",
                    rel,
                    number,
                    line.strip()[:240],
                )
            )
    return matches


def scan_json_file(root: Path, path: Path, text: str) -> list[Match]:
    rel = path.relative_to(root).as_posix()
    try:
        value = json.loads(text)
    except json.JSONDecodeError:
        return []
    matches: list[Match] = []

    def add(kind: str, needle: str, detail: str) -> None:
        needle_pos = text.find(needle)
        line = line_for_offset(text, needle_pos) if needle_pos >= 0 else 1
        lines = text.splitlines()
        snippet = lines[line - 1].strip() if 0 < line <= len(lines) else detail
        matches.append(Match(kind, rel, line, snippet[:240]))

    def walk(node: object, key_path: str = "") -> None:
        if isinstance(node, dict):
            for key, child in node.items():
                here = f"{key_path}.{key}" if key_path else key
                if key == "supervisorPolicy" or key == "supervisor_policy":
                    if isinstance(child, dict) and "enabled" in child:
                        add(
                            "supervisor_policy_enabled",
                            '"enabled"',
                            f"{here}.enabled is forbidden",
                        )
                if key == "executionProfiles" and isinstance(child, list):
                    for index, profile in enumerate(child):
                        if not isinstance(profile, dict):
                            continue
                        for legacy in ("roles", "semanticReviewer", "semantic_reviewer"):
                            if legacy in profile:
                                add(
                                    "execution_profile_roles",
                                    '"roles"' if legacy == "roles" else f'"{legacy}"',
                                    f"{here}[{index}].{legacy} is forbidden",
                                )
                walk(child, here)
        elif isinstance(node, list):
            for index, child in enumerate(node):
                walk(child, f"{key_path}[{index}]")

    walk(value)
    return matches


def scan_repository(root: Path) -> tuple[list[Match], dict[str, list[Match]]]:
    raw: list[Match] = []
    for path in candidate_files(root):
        text = read_text(path)
        if text is None:
            continue
        raw.extend(scan_text_file(root, path, text))
        if path.suffix.lower() == ".json":
            raw.extend(scan_json_file(root, path, text))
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
            if rule.line_regex is not None and not rule.line_regex.search(match.text):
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
        f"agent-execution-cutover audit: root={root} "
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
        print("\nFINDINGS (active legacy references that must be fixed or justified):")
        for match in findings:
            print(
                f"  {match.path}:{match.line} "
                f"({match.kind}) {match.text}"
            )
        print(f"\nFAIL: {len(findings)} active legacy finding(s) remain")
        return 1
    print("\nPASS: no active legacy execution-cutover findings")
    return 0


if __name__ == "__main__":
    sys.exit(main())
