"""Cutover safety for the Compose E2E compatibility entrypoint.

The thin shell wrapper and the authoritative Python scenario runner must expose
the same scenario listing and help contract. This test executes only those
argument paths; it does not start Compose, Podman, a browser, a provider or a
model. It does not exercise `cargo xtask e2e scenario`, which requires a Rust
build and belongs to the canonical measurement window.
"""

from __future__ import annotations

import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
WRAPPER = ROOT / "scripts" / "compose-e2e.sh"
RUNNER = ROOT / "scripts" / "e2e" / "scenario.py"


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


class ComposeEntrypointContractTests(unittest.TestCase):
    """The wrapper is compatibility only; the runner remains authoritative."""

    @classmethod
    def setUpClass(cls) -> None:
        require_files(WRAPPER, RUNNER)

    def test_positive_cli_and_help_are_nonempty_and_equivalent(self) -> None:
        wrapped_list = run("bash", str(WRAPPER), "--list")
        direct_list = run(sys.executable, str(RUNNER), "--list")
        wrapped_help = run("bash", str(WRAPPER), "--help")
        direct_help = run(sys.executable, str(RUNNER), "--help")

        for result in (wrapped_list, direct_list, wrapped_help, direct_help):
            self.assertEqual(result.returncode, 0, result.stderr)

        self.assertTrue(wrapped_list.stdout.strip(), "scenario listing is empty")
        for stage in ("prepare", "summary", "autonomous_summary"):
            self.assertIn(stage, wrapped_list.stdout)
        self.assertTrue(wrapped_help.stdout.strip(), "help output is empty")
        self.assertIn("usage:", wrapped_help.stdout)
        self.assertIn("--list", wrapped_help.stdout)

        self.assertEqual(wrapped_list.stdout, direct_list.stdout)
        self.assertEqual(wrapped_list.stderr, direct_list.stderr)
        self.assertEqual(wrapped_help.stdout, direct_help.stdout)
        self.assertEqual(wrapped_help.stderr, direct_help.stderr)

    def test_missing_authoritative_runner_fails_closed(self) -> None:
        with self.assertRaisesRegex(AssertionError, "missing coordinator entrypoint"):
            require_files(WRAPPER, ROOT / "scripts" / "e2e" / "missing-scenario.py")


if __name__ == "__main__":
    unittest.main()
