"""Cutover safety for the canonical Compose E2E coordinator.

The authoritative coordinator is the Python stage runner, reached in
development through `cargo xtask e2e scenario`. `scripts/compose-e2e.sh` is
retained as a thin compatibility shim that delegates to that runner. This test
executes only the runner's listing/help paths through both entrypoints; it does
not start Compose, Podman, a browser, a provider or a model, and it does not
build Rust.
"""

from __future__ import annotations

import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
RUNNER = ROOT / "scripts" / "e2e" / "scenario.py"
WRAPPER = ROOT / "scripts" / "compose-e2e.sh"


def run(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        list(args),
        cwd=ROOT,
        text=True,
        capture_output=True,
        timeout=30,
        check=False,
    )


def require_files(*paths: Path) -> None:
    missing = [str(path) for path in paths if not path.is_file()]
    if missing:
        raise AssertionError("missing coordinator entrypoint: " + ", ".join(missing))


class ComposeCoordinatorContractTests(unittest.TestCase):
    """The Python runner is authoritative; the shell wrapper only delegates."""

    @classmethod
    def setUpClass(cls) -> None:
        require_files(RUNNER, WRAPPER)

    def test_positive_cli_and_help_are_nonempty_and_known(self) -> None:
        listed = run(sys.executable, str(RUNNER), "--list")
        helped = run(sys.executable, str(RUNNER), "--help")

        for result in (listed, helped):
            self.assertEqual(result.returncode, 0, result.stderr)

        self.assertTrue(listed.stdout.strip(), "scenario listing is empty")
        for stage in ("prepare", "summary", "autonomous_summary"):
            self.assertIn(stage, listed.stdout)
        self.assertTrue(helped.stdout.strip(), "help output is empty")
        self.assertIn("usage:", helped.stdout)
        self.assertIn("--list", helped.stdout)

    def test_wrapper_is_a_delegating_compatibility_shim(self) -> None:
        for flag in ("--list", "--help"):
            direct = run(sys.executable, str(RUNNER), flag)
            wrapped = run("bash", str(WRAPPER), flag)
            self.assertEqual(wrapped.returncode, direct.returncode, wrapped.stderr)
            self.assertEqual(
                wrapped.stdout,
                direct.stdout,
                f"wrapper {flag} output differs from the canonical runner",
            )

    def test_missing_runner_fails_closed(self) -> None:
        with self.assertRaisesRegex(AssertionError, "missing coordinator entrypoint"):
            require_files(RUNNER, ROOT / "scripts" / "e2e" / "missing-scenario.py")


if __name__ == "__main__":
    unittest.main()
