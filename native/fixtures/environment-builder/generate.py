#!/usr/bin/env python3
"""Regenerate the Rust builder parity fixtures from the Python builder.

This is a development/evidence helper, not a runtime dependency. It imports the
authoritative Python modules so the golden values are produced by the behavior
the Rust port must match. Run from the repository root:

    python3 native/fixtures/environment-builder/generate.py
"""

from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "deploy" / "environment-builder"))

from environment_builder import (  # noqa: E402
    BUILDER_POLICY_REVISION,
    SCHEMA_VERSION,
)
from environment_builder import cli, receipt, sbom  # noqa: E402
from environment_builder.disk import DiskBudget  # noqa: E402

OUT = Path(__file__).resolve().parent
IMAGE = "localhost/software-factory-environment-builder:fixture"
DIGEST = "sha256:" + "8" * 64
SHA = "3" * 64


def write(name: str, value: object) -> None:
    text = json.dumps(value, indent=2, sort_keys=True) + "\n"
    (OUT / name).write_text(text, encoding="utf-8")


def write_exact(name: str, text: str) -> None:
    (OUT / name).write_text(text, encoding="utf-8")


def spaced(value: object) -> str:
    """The Python CLI's `print(json.dumps(value, sort_keys=True))` bytes."""
    return json.dumps(value, sort_keys=True) + "\n"


def descriptor(image: str, digest: str) -> dict:
    return {
        "image": image,
        "digest": digest,
        "platform": "x86_64-linux",
        "policyRevision": BUILDER_POLICY_REVISION,
        "status": "READY" if image and digest else "UNAVAILABLE",
    }


def main() -> int:
    ready = descriptor(IMAGE, DIGEST)
    unavailable = descriptor("", "")
    write("descriptor.ready.json", ready)
    write("descriptor.unavailable.json", unavailable)
    write_exact("descriptor.ready.spaced.json", spaced(ready))
    write_exact("descriptor.unavailable.spaced.json", spaced(unavailable))

    spec = {
        "specSha256": SHA,
        "platform": "x86_64-linux",
        "builderImage": IMAGE,
        "builderImageDigest": DIGEST,
        "sbomSha256": "4" * 64,
    }
    original_receipt_id = receipt.receipt_id
    original_now = receipt.now_rfc3339
    receipt.receipt_id = lambda: "00000000-0000-4000-8000-000000000000"
    receipt.now_rfc3339 = lambda: "2026-11-24T00:00:00Z"
    try:
        succeeded = receipt.build_receipt(
            spec=spec,
            status="SUCCEEDED",
            store_path="/nix/store/" + "a" * 32 + "-devenv-shell-env",
            output_sha256="5" * 64,
            log_ref="build.log",
            attestation={
                "nonRoot": True,
                "noSecrets": True,
                "noHostNetwork": True,
                "noHostSocket": True,
                "noHostMount": True,
                "sandbox": True,
                "impure": False,
                "boundedResources": True,
            },
            blockers=[],
            duration_ms=1,
            sbom_sha256="",
        )
        failed = receipt.build_receipt(
            spec=spec,
            status="FAILED",
            store_path="",
            output_sha256="",
            log_ref="build.log",
            attestation={
                "nonRoot": True,
                "noSecrets": False,
                "noHostNetwork": True,
                "noHostSocket": True,
                "noHostMount": True,
                "sandbox": False,
                "impure": False,
                "boundedResources": False,
            },
            blockers=[{"code": "ENVIRONMENT_NETWORK_DENIED", "message": "offline miss"}],
            duration_ms=1,
        )
    finally:
        receipt.receipt_id = original_receipt_id
        receipt.now_rfc3339 = original_now
    write("receipt.succeeded.json", succeeded)
    write("receipt.failed.json", failed)
    write_exact(
        "receipt.succeeded.pretty.json",
        json.dumps(succeeded, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
    )
    write_exact(
        "receipt.failed.pretty.json",
        json.dumps(failed, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
    )

    budget = DiskBudget(1, [])
    write("disk-failure.json", budget.failure_record("pre-build", 2 * 1024 * 1024, True))

    sbom_spec = {
        "specSha256": "a" * 64,
        "platform": "x86_64-linux",
        "frozenAt": "2026-11-24T00:00:00Z",
    }
    sbom_plan = {
        "planSha256": "b" * 64,
        "licenseInventory": {
            "entries": [
                {
                    "name": "nodejs",
                    "version": "22.20.0",
                    "license": "MIT",
                    "source": "nixpkgs",
                    "sha256": "",
                    "unfree": False,
                    "ownerOverrideId": None,
                    "attribution": "Node.js is MIT licensed.",
                }
            ]
        },
        "packages": [
            {
                "name": "nodejs",
                "version": "22.20.0",
                "license": "MIT",
                "source": "nixpkgs:nodejs_22",
                "attr": "nodejs_22",
                "sha256": "",
                "unfree": False,
                "attribution": "Node.js is MIT licensed.",
            }
        ],
        "browsers": [],
    }
    sbom_packages = [
        {
            "name": "nodejs",
            "attr": "nodejs_22",
            "storePath": "/nix/store/" + "c" * 32 + "-nodejs-22.20.0",
            "version": "22.20.0",
            "versionConstraint": "22.20.0",
            "license": "MIT",
            "unfree": False,
        }
    ]
    sbom_manifest = [
        {
            "path": "/nix/store/" + "c" * 32 + "-nodejs-22.20.0",
            "narHash": "sha256-" + "A" * 43 + "=",
            "narSize": 1024,
            "deriver": "/nix/store/" + "d" * 32 + "-nodejs-22.20.0.drv",
            "references": [],
        }
    ]
    sbom_closure = [
        {
            "path": "/nix/store/" + "c" * 32 + "-nodejs-22.20.0",
            "name": "nodejs",
            "version": "22.20.0",
            "versionState": "known",
            "license": "MIT",
            "unfree": False,
        }
    ]
    document = sbom.build_sbom(
        spec=sbom_spec,
        plan=sbom_plan,
        manifest=sbom_manifest,
        closure_licenses=sbom_closure,
        packages=sbom_packages,
        nix_version="2.28.3",
        devenv_version="1.11.2",
    )
    write_exact("sbom.succeeded.json", sbom.sbom_text(document))

    self_test = {
        "schemaVersion": SCHEMA_VERSION,
        "builderPolicyRevision": BUILDER_POLICY_REVISION,
        "descriptor": ready,
        "nixVersion": "2.28.3",
        "devenvVersion": "1.11.2",
    }
    write("self-test.json", self_test)
    write_exact("self-test.spaced.json", spaced(self_test))

    sample = {
        "z": {"b": 2, "a": 1},
        "a": [{"d": 4, "c": 5}, 3],
        "m": "é",
    }
    canonical = json.dumps(
        sample, ensure_ascii=False, separators=(",", ":"), sort_keys=True
    )
    write_exact("canonical.sample.json", canonical + "\n")
    write_exact(
        "canonical.sample.sha256",
        hashlib.sha256(canonical.encode("utf-8")).hexdigest() + "\n",
    )

    write(
        "request.valid.json",
        {
            "schemaVersion": 1,
            "workspace": "/inputs/workspace",
            "runDir": "/cache/runs/fixture",
            "plan": {},
            "spec": {},
        },
    )
    print(f"wrote fixtures under {OUT}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
