"""Cutover safety for the Compose E2E compatibility entrypoint.

The thin shell wrapper and the canonical xtask subcommand must forward the
same scenario arguments. This test executes only the argument-listing path; it
does not start Compose, Podman, a browser, a provider or a model.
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


class ComposeEntrypointContractTests(unittest.TestCase):
    """The wrapper is compatibility only; the runner remains authoritative."""

    @classmethod
    def setUpClass(cls) -> None:
        for path in (WRAPPER, RUNNER):
            if not path.is_file():
                raise unittest.SkipTest(f"missing coordinator entrypoint: {path}")

    def test_wrapper_and_runner_list_the_same_scenarios(self) -> None:
        wrapped = run("bash", str(WRAPPER), "--list")
        direct = run(sys.executable, str(RUNNER), "--list")
        self.assertEqual(wrapped.returncode, direct.returncode)
        self.assertEqual(wrapped.stdout, direct.stdout)
        self.assertEqual(wrapped.stderr, direct.stderr)

    def test_wrapper_and_runner_help_are_equivalent(self) -> None:
        wrapped = run("bash", str(WRAPPER), "--help")
        direct = run(sys.executable, str(RUNNER), "--help")
        self.assertEqual(wrapped.returncode, direct.returncode)
        self.assertEqual(wrapped.stdout, direct.stdout)
        self.assertEqual(wrapped.stderr, direct.stderr)


if __name__ == "__main__":
    unittest.main()
