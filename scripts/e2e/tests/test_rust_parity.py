#!/usr/bin/env python3
"""Parity checks between the canonical Python runner and the Rust harness.

These tests are opt-in: they run only when ``FACTORY_E2E_BIN`` points at a
built ``factory-e2e`` binary. They never start Compose, Podman or a provider;
they compare deterministic plan/verdict outputs and manifest fields on a
disposable Git repository.
"""

from __future__ import annotations

import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
E2E = ROOT / "scripts" / "e2e"
FIXTURES = E2E / "fixtures" / "parity"
BINARY = os.environ.get("FACTORY_E2E_BIN")
if str(E2E) not in sys.path:
    sys.path.insert(0, str(E2E))

import common  # noqa: E402


def load(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


@unittest.skipUnless(BINARY and Path(BINARY).is_file(), "FACTORY_E2E_BIN is not set")
class RustParityTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.binary = str(Path(BINARY).resolve())
        cls.binding = load("parity_bind", E2E / "real-recovery-bind.py")
        cls.recovery = load("parity_recovery", E2E / "real_recovery.py")

    def run_binary(self, *args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [self.binary, *args],
            cwd=ROOT,
            text=True,
            capture_output=True,
            timeout=60,
            check=False,
        )

    def test_bind_plan_matches_python(self) -> None:
        args = [
            "--plan",
            "--compose-project",
            "e2e-recovery",
            "--project-repository",
            "http://git-fixture:8080/repo.git",
            "--profile-name",
            "Real recovery e2e-recovery",
        ]
        rust = self.run_binary("bind", *args)
        self.assertEqual(rust.returncode, 0, rust.stderr)
        class Args:
            compose_project = "e2e-recovery"
            project_repository = "http://git-fixture:8080/repo.git"
            project_id = None
            profile_name = "Real recovery e2e-recovery"
            provider = "opencode-go"
            model = "deepseek-v4.1-flash"
            idempotency_key = "real-recovery-bind"
            git_dir = None
            core_api = None
            core_database = None
            operator_token_file = None

        expected = self.binding.plan_document(Args())
        self.assertEqual(json.loads(rust.stdout), expected)

    def test_recovery_plan_matches_python(self) -> None:
        rust = self.run_binary("recovery", "plan")
        self.assertEqual(rust.returncode, 0, rust.stderr)
        expected = self.recovery.plan_document()
        self.assertEqual(json.loads(rust.stdout), expected)

    def test_recovery_verdicts_match_python_live(self) -> None:
        cases = json.loads(
            (FIXTURES / "recovery-verdicts.json").read_text(encoding="utf-8")
        )["cases"]
        with tempfile.TemporaryDirectory() as directory:
            for case in cases:
                fields = dict(case["observation"])
                for key in ("generation_one_receipts", "generation_two_receipts"):
                    fields[key] = [
                        self.recovery.CheckReceipt(**receipt)
                        for receipt in fields.get(key, [])
                    ]
                observation = type("Observation", (), fields)()
                expected = self.recovery.classify_recovery(observation).__dict__
                path = Path(directory) / f"{case['name']}.json"
                path.write_text(json.dumps(case["observation"]), encoding="utf-8")
                rust = self.run_binary("recovery", "classify", "--observation", str(path))
                self.assertEqual(rust.returncode, 0, rust.stderr)
                self.assertEqual(json.loads(rust.stdout), expected)

    def test_manifest_fields_match_python(self) -> None:
        Path("/var/tmp/factory-e2e").mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir="/var/tmp/factory-e2e") as directory:
            root = Path(directory)
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
            subprocess.run(
                ["git", "config", "user.email", "parity@example.invalid"],
                cwd=root,
                check=True,
            )
            subprocess.run(
                ["git", "config", "user.name", "Parity"], cwd=root, check=True
            )
            (root / "seed.txt").write_text("seed\n", encoding="utf-8")
            subprocess.run(["git", "add", "seed.txt"], cwd=root, check=True)
            subprocess.run(["git", "commit", "-qm", "seed"], cwd=root, check=True)
            config = common.Config(
                root=root,
                run_id="parity-run",
                run_dir=root / "run",
                artifacts_dir=root / "artifacts",
                project="software-factory-e2e-parity",
                port=19091,
                provider="fixture",
                github="fake",
                cassette=None,
                browser="none",
                from_stage="prepare",
                to_stage="gate",
                keep=False,
                snapshot=False,
                restore=False,
                snapshot_dir=root / "run" / "snapshots",
                no_build=True,
                operation_timeout=5,
                readiness_timeout=5,
                run_timeout=5,
                scenario="compose-intake",
            )
            state = common.State.load_or_create(config.state_path)
            common.ensure_run_identity(config, state)
            expected = common.write_manifest(
                config,
                state,
                status="PARTIAL",
                started_at="2026-11-12T00:00:00Z",
                scenarios_ran=["prepare", "gate"],
            )
            rust = self.run_binary(
                "manifest",
                "--root",
                str(root),
                "--project",
                config.project,
                "--port",
                str(config.port),
                "--run-dir",
                str(config.run_dir),
                "--run-id",
                "parity-run",
                "--artifacts",
                str(config.artifacts_dir),
                "--status",
                "PARTIAL",
                "--from",
                "prepare",
                "--to",
                "gate",
                "--started-at",
                "2026-11-12T00:00:00Z",
                "--scenarios-ran",
                "prepare,gate",
            )
            self.assertEqual(rust.returncode, 0, rust.stderr)
            observed = json.loads(rust.stdout)
            for field in (
                "status",
                "scenario",
                "runId",
                "project",
                "port",
                "provider",
                "github",
                "browser",
                "paidInference",
                "security",
                "limitations",
                "candidate",
                "dirty",
                "headChanged",
                "scenariosRan",
            ):
                self.assertEqual(observed[field], expected[field], field)

            default_rust = self.run_binary(
                "manifest",
                "--root",
                str(root),
                "--project",
                config.project,
                "--port",
                str(config.port),
                "--run-dir",
                str(config.run_dir),
                "--run-id",
                "parity-run",
                "--artifacts",
                str(config.artifacts_dir),
                "--status",
                "PARTIAL",
                "--from",
                "prepare",
                "--to",
                "gate",
                "--started-at",
                "2026-11-12T00:00:00Z",
            )
            self.assertEqual(default_rust.returncode, 0, default_rust.stderr)
            self.assertEqual(
                json.loads(default_rust.stdout)["scenariosRan"],
                [config.from_stage, config.to_stage],
            )

    def test_bind_refuses_the_installed_project(self) -> None:
        result = self.run_binary(
            "bind",
            "--plan",
            "--compose-project",
            "software-factory",
            "--project-repository",
            "http://git-fixture:8080/repo.git",
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("installed product project", result.stderr)


if __name__ == "__main__":
    unittest.main()
