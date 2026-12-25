#!/usr/bin/env python3
"""Regression checks for the Compose image build context.

The Rust workspace embeds code-owned prompt and skill assets with
``include_str!``. Those files live under the repository ``agents/`` tree, so a
clean Compose build fails if the Containerfile forgets to copy that tree into
the ``workspace`` stage. Keep this check dependency-free so it can run in the
quality harness and in CI before an expensive image build.
"""

from __future__ import annotations

import pathlib
import re
import sys
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
CONTAINERFILE = ROOT / "deploy" / "Containerfile"
AGENT_ASSETS = ROOT / "native" / "src" / "agent_assets.rs"


def copy_sources(containerfile: pathlib.Path) -> list[str]:
    sources: list[str] = []
    for raw in containerfile.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line.startswith("COPY "):
            continue
        if line.startswith("COPY --from="):
            continue
        parts = line.split()
        if len(parts) < 3:
            continue
        sources.extend(parts[1:-1])
    return sources


def embedded_agent_paths(source: pathlib.Path) -> list[str]:
    return re.findall(r'^\s*"([a-z0-9_/-]+\.(?:md|json))",\s*$', source.read_text(encoding="utf-8"), re.MULTILINE)


def containerignore_patterns(path: pathlib.Path) -> list[str]:
    patterns: list[str] = []
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#") or line.startswith("!"):
            continue
        patterns.append(line.lstrip("/"))
    return patterns


class ContainerBuildContextTest(unittest.TestCase):
    def test_workspace_stage_copies_code_owned_agent_assets(self) -> None:
        sources = copy_sources(CONTAINERFILE)
        self.assertIn(
            "agents",
            sources,
            "deploy/Containerfile must copy agents/ into the workspace stage",
        )

    def test_environment_builder_stage_copies_code_owned_agent_assets(self) -> None:
        sources = copy_sources(
            ROOT / "deploy" / "environment-builder" / "Containerfile"
        )
        self.assertIn(
            "agents",
            sources,
            "environment-builder Containerfile must copy agents/ for factory-native",
        )

    def test_environment_fetch_allowlist_includes_project_registries(self) -> None:
        compose = (ROOT / "compose.yaml").read_text(encoding="utf-8")
        match = re.search(
            r"FACTORY_ENVIRONMENT_FETCH_ALLOWLIST:\s*([^\n]+)", compose
        )
        self.assertIsNotNone(match, "compose.yaml must set the environment fetch allowlist")
        entries = {entry.strip() for entry in match.group(1).split(",")}
        for required in (
            "https://cache.nixos.org",
            "https://github.com",
            "https://codeload.github.com",
            "https://objects.githubusercontent.com",
            "https://channels.nixos.org",
            "https://tarballs.nixos.org",
            "https://releases.nixos.org",
            "https://nix-community.cachix.org",
            "https://index.crates.io",
            "https://static.crates.io",
            "https://static.rust-lang.org",
            "https://registry.npmjs.org",
            "https://pypi.org",
            "https://proxy.golang.org",
        ):
            self.assertIn(
                required,
                entries,
                f"environment fetch allowlist is missing {required}",
            )

    def test_worker_has_read_only_project_mount_for_source_context(self) -> None:
        compose = (ROOT / "compose.yaml").read_text(encoding="utf-8")
        start = compose.index("\n  worker:\n")
        end = compose.index("\n  verifier:\n", start)
        worker = compose[start:end]
        self.assertIn(
            "- factory-projects:/projects:ro",
            worker,
            "the Worker needs the managed projects checkout mounted read-only for Git source context",
        )

    def test_every_agent_asset_is_present_and_not_image_ignored(self) -> None:
        patterns = containerignore_patterns(ROOT / ".containerignore")
        self.assertFalse(
            any(pattern == "agents" or pattern.startswith("agents/") for pattern in patterns),
            ".containerignore must not exclude agents/",
        )
        assets = embedded_agent_paths(AGENT_ASSETS)
        self.assertGreater(len(assets), 0, "no embedded agent assets were found")
        for relative in assets:
            self.assertTrue(
                (ROOT / "agents" / relative).is_file(),
                f"missing embedded asset agents/{relative}",
            )


if __name__ == "__main__":
    result = unittest.main(argv=[sys.argv[0]], exit=False).result
    sys.exit(0 if result.wasSuccessful() else 1)
