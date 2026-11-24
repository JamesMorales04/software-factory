#!/usr/bin/env python3
"""Regenerate the Rust builder parity fixtures from the Python builder.

This is a development/evidence helper, not a runtime dependency. It imports the
authoritative Python modules so the golden values are produced by the behavior
the Rust port must match. Run from the repository root:

    python3 native/fixtures/environment-builder/generate.py
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "deploy" / "environment-builder"))

from environment_builder import (  # noqa: E402
    BUILDER_POLICY_REVISION,
    SCHEMA_VERSION,
)
from environment_builder import cli, receipt  # noqa: E402
from environment_builder.disk import DiskBudget  # noqa: E402

OUT = Path(__file__).resolve().parent
IMAGE = "localhost/software-factory-environment-builder:fixture"
DIGEST = "sha256:" + "8" * 64
SHA = "3" * 64


def write(name: str, value: object) -> None:
    text = json.dumps(value, indent=2, sort_keys=True) + "\n"
    (OUT / name).write_text(text, encoding="utf-8")


def descriptor(image: str, digest: str) -> dict:
    return {
        "image": image,
        "digest": digest,
        "platform": "x86_64-linux",
        "policyRevision": BUILDER_POLICY_REVISION,
        "status": "READY" if image and digest else "UNAVAILABLE",
    }


def main() -> int:
    write("descriptor.ready.json", descriptor(IMAGE, DIGEST))
    write("descriptor.unavailable.json", descriptor("", ""))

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

    budget = DiskBudget(1, [])
    write("disk-failure.json", budget.failure_record("pre-build", 2 * 1024 * 1024, True))

    write(
        "self-test.json",
        {
            "schemaVersion": SCHEMA_VERSION,
            "builderPolicyRevision": BUILDER_POLICY_REVISION,
            "descriptor": descriptor(IMAGE, DIGEST),
            "nixVersion": "2.28.3",
            "devenvVersion": "1.11.2",
        },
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
