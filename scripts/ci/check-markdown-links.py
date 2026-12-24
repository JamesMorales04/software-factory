#!/usr/bin/env python3
"""Check relative Markdown links in the active documentation set.

Scans the documentation trees owned by the repository governance entry gate:
`docs/**` (excluding the archived historical evidence under
`docs/evidence/history/**`, whose links are preserved verbatim as provenance),
plus the root and component README/index files. It verifies that every relative
inline link, image target and reference definition resolves to an existing file
or directory. External URLs, mail links, anchors and fenced/inline code are
ignored. Archived history is intentionally not rewritten.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path
from urllib.parse import unquote

DEFAULT_TARGETS = (
    "docs",
    "README.md",
    "AGENTS.md",
    "native/README.md",
    "office/README.md",
    "deploy/README.md",
)
DEFAULT_EXCLUDES = ("docs/evidence/history",)
INLINE_LINK = re.compile(r"!?\[[^\]]*\]\(\s*(<[^>]+>|[^)\s]+)(?:\s+[\"'][^\"']*[\"'])?\s*\)")
REFERENCE_DEFINITION = re.compile(r"^\s{0,3}\[[^\]]+\]:\s*(<[^>]+>|\S+)")
INLINE_CODE = re.compile(r"`[^`]*`")
EXTERNAL_PREFIXES = (
    "http://",
    "https://",
    "mailto:",
    "tel:",
    "data:",
    "ftp://",
    "ssh://",
)


def markdown_files(root: Path, targets: list[str], excludes: tuple[str, ...]) -> list[Path]:
    files: list[Path] = []
    seen: set[Path] = set()
    for target in targets:
        path = (root / target).resolve()
        if not path.exists():
            continue
        candidates = [path] if path.is_file() else sorted(path.rglob("*.md"))
        for candidate in candidates:
            rel = candidate.relative_to(root.resolve()).as_posix()
            if any(rel == ex or rel.startswith(ex + "/") for ex in excludes):
                continue
            if any(part in {".git", "node_modules", "target", "vendor"} for part in candidate.parts):
                continue
            if candidate not in seen:
                seen.add(candidate)
                files.append(candidate)
    return sorted(files)


def strip_code(text: str) -> list[str]:
    """Replace fenced code blocks with blank lines and strip inline code."""
    output: list[str] = []
    fence: str | None = None
    for line in text.splitlines():
        stripped = line.lstrip()
        if fence is not None:
            if stripped.startswith(fence):
                fence = None
            output.append("")
            continue
        if stripped.startswith("```") or stripped.startswith("~~~"):
            fence = stripped[:3]
            output.append("")
            continue
        output.append(INLINE_CODE.sub("", line))
    return output


def is_external(target: str) -> bool:
    lowered = target.lower()
    return lowered.startswith(EXTERNAL_PREFIXES)


def normalized_target(raw: str) -> str:
    target = raw.strip()
    if target.startswith("<") and target.endswith(">"):
        target = target[1:-1].strip()
    return target


def check_file(root: Path, path: Path) -> tuple[int, list[tuple[int, str]]]:
    root_resolved = root.resolve()
    lines = strip_code(path.read_text(encoding="utf-8", errors="replace"))
    checked = 0
    broken: list[tuple[int, str]] = []
    for number, line in enumerate(lines, start=1):
        targets = [match.group(1) for match in INLINE_LINK.finditer(line)]
        reference = REFERENCE_DEFINITION.match(line)
        if reference:
            targets.append(reference.group(1))
        for raw_target in targets:
            target = normalized_target(raw_target)
            if not target or target.startswith("#") or is_external(target):
                continue
            checked += 1
            path_part = unquote(target.split("#", 1)[0].split("?", 1)[0])
            if not path_part:
                continue
            if path_part.startswith("/"):
                candidate = root_resolved / path_part.lstrip("/")
            else:
                candidate = (path.parent / path_part).resolve()
            if not candidate.exists():
                broken.append((number, target))
    return checked, broken


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", default=str(Path(__file__).resolve().parents[2]))
    parser.add_argument(
        "--target",
        action="append",
        default=None,
        help="relative file or directory to scan (repeatable; defaults to the docs set)",
    )
    args = parser.parse_args(argv)
    root = Path(args.root).resolve()
    targets = args.target if args.target else list(DEFAULT_TARGETS)
    files = markdown_files(root, targets, DEFAULT_EXCLUDES)
    total_links = 0
    all_broken: list[tuple[str, int, str]] = []
    for path in files:
        checked, broken = check_file(root, path)
        total_links += checked
        rel = path.relative_to(root).as_posix()
        for line, target in broken:
            all_broken.append((rel, line, target))
    if all_broken:
        for rel, line, target in all_broken:
            print(f"markdown-links: {rel}:{line} -> broken link {target!r}", file=sys.stderr)
        print(
            f"markdown-links: FAIL: {len(all_broken)} broken link(s) across {len(files)} file(s)",
            file=sys.stderr,
        )
        return 1
    print(f"markdown-links: PASS ({len(files)} files, {total_links} relative links)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
