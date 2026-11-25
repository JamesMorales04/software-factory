"""Deterministic unit tests for the containerized environment builder.

Most tests exercise policy, receipt and SBOM logic without Nix, Podman or
network. The closure-expression tests evaluate real Nix semantics against
synthetic attrsets and are skipped when ``nix`` is not installed; they never
fetch nixpkgs. Real container evidence is recorded separately and is not
implied by a green unit test.
"""

from __future__ import annotations

import io
import json
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))

from environment_builder import BUILDER_POLICY_REVISION, LICENSE_POLICY_REVISION  # noqa: E402
import environment_builder.cli as cli  # noqa: E402
import environment_builder.license_policy as license_policy_data  # noqa: E402
_LICENSE_CATALOG, _LICENSE_PROFILE = license_policy_data.load_default()
_CATALOG_SHA = license_policy_data.catalog_content_sha256(_LICENSE_CATALOG)
_PROFILE_SHA = license_policy_data.profile_content_sha256(_LICENSE_PROFILE)
from environment_builder.cli import _resolution_file  # noqa: E402
from environment_builder.errors import BuilderError  # noqa: E402
from environment_builder.policy import (  # noqa: E402
    EnvironmentFile,
    core_entries_sha256,
    validate_check,
    validate_closure_licenses,
    validate_fetch_policy,
    validate_license_expression,
    validate_license_inventory,
    validate_network,
    validate_nix_constructs,
    validate_package_source,
    validate_resources,
    validate_sandbox,
    validate_sbom_binding,
    validate_secrets,
)
from environment_builder.nix import (  # noqa: E402
    BuildLog,
    child_environment,
    closure_manifest_sha256,
    nix_eval_json,
    run_check,
)
import environment_builder.nix as nix_module  # noqa: E402
from environment_builder.util import last_nonempty_line  # noqa: E402
from environment_builder.receipt import (  # noqa: E402
    _mount_attestation,
    _mounts_authorized,
    build_receipt,
    limits_within_plan,
)
from environment_builder.sbom import (  # noqa: E402
    _disambiguate_bom_refs,
    build_sbom,
    license_inventory_copy,
)

SHA = "a" * 64


def env_file(path: str, content: str) -> EnvironmentFile:
    from environment_builder.util import sha256_text

    return EnvironmentFile(path, sha256_text(content), "GENERATED", content)


def spec() -> dict:
    return {
        "schemaVersion": 1,
        "specId": "spec-1",
        "specSha256": SHA,
        "projectId": "project-1",
        "requestId": "request-1",
        "actionId": "action-1",
        "baseCommit": "b" * 40,
        "planId": "plan-1",
        "planSha256": "c" * 64,
        "conventionsSha256": "d" * 64,
        "reviewId": "review-1",
        "platform": "x86_64-linux",
        "nixVersion": "2.28.3",
        "devenvVersion": "1.11.2",
        "flakeLockSha256": "e" * 64,
        "devenvLockSha256": "",
        "licenseInventorySha256": "f" * 64,
        "sbomSha256": "1" * 64,
        "builderImage": "localhost/software-factory-environment-builder:dev",
        "builderImageDigest": "sha256:" + "2" * 64,
        "status": "FROZEN",
        "frozenAt": "2026-11-10T00:00:00Z",
    }


def license_inventory(packages: list[dict], overrides: list[dict] | None = None) -> dict:
    entries = [
        {
            "name": "nix",
            "version": "pinned by builder receipt",
            "license": "LGPL-2.1-only",
            "source": "https://github.com/NixOS/nix/blob/master/COPYING",
            "sha256": "",
            "unfree": False,
            "ownerOverrideId": None,
            "attribution": "LGPL-2.1 tool",
        },
        {
            "name": "nixpkgs",
            "version": "pinned by the environment plan",
            "license": "MIT",
            "source": "https://github.com/NixOS/nixpkgs/blob/master/COPYING",
            "sha256": "",
            "unfree": False,
            "ownerOverrideId": None,
            "attribution": "MIT",
        },
        {
            "name": "devenv",
            "version": "pinned by builder receipt",
            "license": "Apache-2.0",
            "source": "https://github.com/cachix/devenv/blob/main/LICENSE",
            "sha256": "",
            "unfree": False,
            "ownerOverrideId": None,
            "attribution": "Apache-2.0",
        },
    ]
    for package in packages:
        entries.append(
            {
                "name": package["name"],
                "version": package["version"],
                "license": package["license"],
                "source": package.get("source", "nixpkgs"),
                "sha256": package.get("sha256", ""),
                "unfree": bool(package.get("unfree", False)),
                "ownerOverrideId": "override-1" if package.get("unfree") else None,
                "attribution": package.get("attribution", ""),
            }
        )
    return {
        "schemaVersion": 1,
        "policyRevision": LICENSE_POLICY_REVISION,
        "allowUnfree": False,
        "catalogSha256": _CATALOG_SHA,
        "profileSha256": _PROFILE_SHA,
        "entries": entries,
        "overrides": overrides or [],
        "blockers": [],
        "inventorySha256": "f" * 64,
        "sbomSha256": "1" * 64,
    }


class PolicyTests(unittest.TestCase):
    def test_secret_shaped_file_is_rejected(self) -> None:
        with self.assertRaises(BuilderError) as raised:
            validate_secrets([env_file("devenv.nix", 'env.GITHUB_TOKEN = "ghp_' + "a" * 30 + '";')], {})
        self.assertEqual(raised.exception.code, "ENVIRONMENT_SECRET_DETECTED")

    def test_builtins_exec_is_rejected(self) -> None:
        with self.assertRaises(BuilderError) as raised:
            validate_nix_constructs([env_file("devenv.nix", "{ builtins.exec [ \"true\" ]; }")])
        self.assertEqual(raised.exception.code, "ENVIRONMENT_SANDBOX_DENIED")

    def test_unpinned_fetch_is_rejected(self) -> None:
        with self.assertRaises(BuilderError) as raised:
            validate_nix_constructs(
                [env_file("flake.nix", "inputs.x.url = \"https://example.invalid/source.tar.gz\";")]
            )
        self.assertEqual(raised.exception.code, "ENVIRONMENT_PIN_MISSING")

    def test_every_unfree_policy_form_is_rejected(self) -> None:
        for content in [
            "config.allowUnfree = true;",
            "allowUnfree = (true);",
            "allowUnfreePredicate = _: true;",
            "permittedUnfreePackages = [ \"nixpkgs.hello\" ];",
            "nixpkgs.config.allowUnfree = true;",
            "config.${builtins.getAttr (\"allow\" + \"Unfree\") { allowUnfree = true; }} = true;",
            "let allow = \"allowUn\" + \"freePredicate\"; in import nixpkgs { config = builtins.listToAttrs [ { name = allow; value = _: true; } ]; }",
        ]:
            with self.assertRaises(BuilderError) as raised:
                validate_nix_constructs([env_file("flake.nix", content)])
            self.assertIn(
                raised.exception.code,
                ("ENVIRONMENT_LICENSE_DENIED", "ENVIRONMENT_SANDBOX_DENIED"),
                content,
            )

    def test_builder_metadata_rejects_licence_or_version_lies(self) -> None:
        plan = {
            "packages": [
                {
                    "name": "ripgrep",
                    "version": "14.1.1",
                    "license": "MIT",
                    "source": "nixpkgs",
                    "attr": "ripgrep",
                    "unfree": False,
                }
            ]
        }
        workspace = Path(tempfile.mkdtemp())
        log = BuildLog(workspace / "resolve.log")
        try:
            for observed, expected_code in [
                (
                    {
                        "name": "ripgrep",
                        "attr": "ripgrep",
                        "storePath": "/nix/store/" + "c" * 32 + "-ripgrep-14.1.1",
                        "version": "14.1.1",
                        "license": "Apache-2.0",
                        "unfree": False,
                    },
                    "ENVIRONMENT_LICENSE_UNKNOWN",
                ),
                (
                    {
                        "name": "ripgrep",
                        "attr": "ripgrep",
                        "storePath": "/nix/store/" + "c" * 32 + "-ripgrep-14.1.1",
                        "version": "0.0.1",
                        "license": "MIT",
                        "unfree": False,
                    },
                    "ENVIRONMENT_PIN_MISSING",
                ),
                (
                    {
                        "name": "ripgrep",
                        "attr": "ripgrep",
                        "storePath": "/nix/store/" + "c" * 32 + "-ripgrep-14.1.1",
                        "version": "14.1.1",
                        "license": "MIT",
                        "unfree": True,
                    },
                    "ENVIRONMENT_UNFREE_REQUIRES_OWNER",
                ),
            ]:
                with mock.patch(
                    "environment_builder.cli.nix_eval_json", return_value=[observed]
                ):
                    with self.assertRaises(BuilderError) as raised:
                        cli._package_metadata(
                            "github:NixOS/nixpkgs/" + "a" * 40,
                            plan,
                            {},
                            30,
                            log,
                        )
                self.assertEqual(raised.exception.code, expected_code)
        finally:
            log.close()

    def test_version_constraint_matching_uses_a_numeric_dot_boundary(self) -> None:
        for constraint, observed, accepted in [
            ("22", "22.20.0", True),
            ("22.20", "22.20.0", True),
            ("22.20.0", "22.20.0", True),
            ("22", "220.0", False),
            ("22.2", "22.20.0", False),
            ("22.21", "22.20.0", False),
            ("23", "22.20.0", False),
            ("22.x", "22.20.0", False),
            ("^22", "22.20.0", False),
            ("~22.20", "22.20.0", False),
            (">=22", "22.20.0", False),
            ("22.", "22.20.0", False),
            ("", "22.20.0", False),
        ]:
            self.assertEqual(
                cli.version_constraint_matches(constraint, observed),
                accepted,
                (constraint, observed),
            )

    def test_builder_resolves_numeric_prefix_versions_to_the_observed_exact_version(
        self,
    ) -> None:
        workspace = Path(tempfile.mkdtemp())
        log = BuildLog(workspace / "resolve.log")
        observed_version = "22.20.0"
        try:
            for constraint in ("22", "22.20", "22.20.0"):
                plan = {
                    "packages": [
                        {
                            "name": "nodejs",
                            "attr": "nodejs_22",
                            "version": constraint,
                            "license": "MIT",
                            "source": "nixpkgs",
                            "unfree": False,
                        }
                    ]
                }
                observed = {
                    "name": "nodejs",
                    "attr": "nodejs_22",
                    "storePath": "/nix/store/"
                    + "d" * 32
                    + f"-nodejs-{observed_version}",
                    "version": observed_version,
                    "license": "MIT",
                    "unfree": False,
                }
                with mock.patch(
                    "environment_builder.cli.nix_eval_json", return_value=[observed]
                ):
                    metadata = cli._package_metadata(
                        "github:NixOS/nixpkgs/" + "a" * 40, plan, {}, 30, log
                    )
                self.assertEqual(metadata[0]["version"], observed_version)
                self.assertEqual(metadata[0]["versionConstraint"], constraint)

            for constraint in ("22.21", "23", "22.x", "^22", "~22.20", ">=22", ""):
                plan["packages"][0]["version"] = constraint
                with mock.patch(
                    "environment_builder.cli.nix_eval_json", return_value=[observed]
                ):
                    with self.assertRaises(BuilderError) as raised:
                        cli._package_metadata(
                            "github:NixOS/nixpkgs/" + "a" * 40, plan, {}, 30, log
                        )
                self.assertEqual(
                    raised.exception.code, "ENVIRONMENT_PIN_MISSING", constraint
                )
        finally:
            log.close()

    def test_internal_xgcc_exception_requires_exact_identity(self) -> None:
        pin = "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d"
        real_path = "/nix/store/16hvpw4b3r05girazh4rnwbw0jgjkb4l-xgcc-14.3.0-libgcc"
        real_driver = "/nix/store/p8vpplfq13sjvxxvcfswp8p2rajji7yh-xgcc-14.3.0.drv"
        workspace = Path(tempfile.mkdtemp())
        log = BuildLog(workspace / "resolve.log")
        try:
            with mock.patch("environment_builder.cli.nix_eval_json", return_value=[]):
                entries = cli._closure_license_entries(
                    {"nix": {"nixpkgs": pin}},
                    [{"path": real_path, "deriver": real_driver}],
                    {},
                    30,
                    log,
                )
            self.assertEqual(entries[0]["name"], "xgcc")
            self.assertEqual(entries[0]["license"], "GPL-3.0-or-later")

            fabricated = "/nix/store/" + "f" * 32 + "-xgcc-1.0"
            with mock.patch("environment_builder.cli.nix_eval_json", return_value=[]):
                with self.assertRaises(BuilderError) as raised:
                    cli._closure_license_entries(
                        {"nix": {"nixpkgs": pin}},
                        [{"path": fabricated, "deriver": "/nix/store/" + "e" * 32 + "-xgcc-1.0.drv"}],
                        {},
                        30,
                        log,
                    )
            self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_UNKNOWN")
        finally:
            log.close()

    # Exact deriver-less identities observed in the Run8 closure inventory
    # (sha256 6a355fcc…97c50): 14 paths, of which move-docs.sh and strip.sh are
    # the two legacy reviewed helpers and the other twelve are unauthorized.
    REAL_DERIVERLESS_HELPERS = [
        ("/nix/store/5yzw0vhkyszf2d179m0qfkgxmp5wjjx4-move-docs.sh", "sha256-LFXKr+/5UKMCEYyEpyotSs23Xr0Vwhzlv6YGyO/dqzI=", 816),
        ("/nix/store/cickvswrvann041nqxb0rxilc46svw1n-prune-libtool-files.sh", "sha256-0DC4P4/oI7F2AJ/9K6MUMNP818Ol4i+fvpJt3D2HyJs=", 1072),
        ("/nix/store/cmzya9irvxzlkh7lfy6i82gbp0saxqj3-multiple-outputs.sh", "sha256-9xd9l6/GeN1DX0xqIZtdJltbBaUBOAJAuFIlvdduqRc=", 8432),
        ("/nix/store/fyaryjvghbkpfnsyw97hb3lyb37s1pd6-move-lib64.sh", "sha256-SDQRJiS2AfWlONR8W8dEGuNPeLET7IuPLOm5vQBh2C0=", 904),
        ("/nix/store/h9lc1dpi14z7is86ffhl3ld569138595-audit-tmpdir.sh", "sha256-tMYdNz2xetDsQK1FEy3126+UqdkB8cXN4l/Zgbv3tm0=", 1520),
        ("/nix/store/hxv896faph0rqxjq2ycxpcrbnngc95sz-patch-shebangs.sh", "sha256-TRd6N2KO74qqyBQxi1ihprZTMcgR6eAw5Z+HxpwF9Tc=", 5248),
        ("/nix/store/jjhw2phnaip4kg0qjas3x3fsaifi8y0w-no-broken-symlinks.sh", "sha256-/t5eWNc5nQI9BbgQQFRVf4dy5Ph0lNq7fK24H8Pmjxc=", 3104),
        ("/nix/store/kd4xwxjpjxi71jkm6ka0np72if9rm3y0-move-sbin.sh", "sha256-exQDue2oXLDKVrh7CiPpj7WjA5qhZfskrLzpYkAFiy0=", 664),
        ("/nix/store/m54bmrhj6fqz8nds5zcj97w9s9bckc9v-compress-man-pages.sh", "sha256-nvkpux1XBRA6JnXeEphB25xVbHKTz1bkBF3/K7HGbU0=", 1088),
        ("/nix/store/pag6l61paj1dc9sv15l7bm5c17xn5kyk-move-systemd-user-units.sh", "sha256-ApvZCwlSSuSA6bGuBQGi+EIncpLHju2Uhro27Mb8wMA=", 880),
        ("/nix/store/pilsssjjdxvdphlg2h19p0bfx5q0jzkn-strip.sh", "sha256-/kocrQCaIGEh7zh26MuHLTtmIp5yJylHriY/yVFhPk4=", 4616),
        ("/nix/store/wgrbkkaldkrlrni33ccvm3b6vbxzb656-make-symlinks-relative.sh", "sha256-M5wxSjy928eIoBBePFKFPVHxbvVNJaOSHGej8zueD0A=", 1280),
        ("/nix/store/xyff06pkhki3qy1ls77w10s0v79c9il0-reproducible-builds.sh", "sha256-9TquSNTf3+sENOwMmBFmniGPTzbIX9Sn2PFfuJ4i0UA=", 608),
        ("/nix/store/z7k98578dfzi6l3hsvbivzm7hfqlk0zc-set-source-date-epoch-to-latest.sh", "sha256-O6Gjn5FQzTLFmOLmXU5J4i6ei4gvLK7fo6vA+C0lmn0=", 1696),
    ]
    LEGACY_DERIVERLESS_HELPERS = {
        "/nix/store/5yzw0vhkyszf2d179m0qfkgxmp5wjjx4-move-docs.sh",
        "/nix/store/pilsssjjdxvdphlg2h19p0bfx5q0jzkn-strip.sh",
    }

    # Real referrers observed for all fourteen helpers in the same inventory.
    STDENV = "/nix/store/lfwfj17y9fpjb73nsj2m35rmkh587a0x-stdenv-linux"
    NIX_SHELL_ENV = "/nix/store/xp720k4l3krsg7fjdjhpv45300ghgr6s-nix-shell-env"

    def _real_deriverless_manifest(self) -> list[dict]:
        helpers = [path for path, _, _ in self.REAL_DERIVERLESS_HELPERS]
        return [
            {
                "path": self.STDENV,
                "deriver": "/nix/store/nsvrknrqxdf2lxcfbqkr0p05897ww5lx-stdenv-linux.drv",
                "narHash": "sha256-7uyA5WT1X+9o1QV/Dqs7GsmWtellurWH5ipGyZK8Szk=",
                "narSize": 1,
                "references": helpers,
            },
            {
                "path": self.NIX_SHELL_ENV,
                "deriver": "/nix/store/gkp675qsx7wg4rij541kzmi49skfzsnv-nix-shell-env.drv",
                "narHash": "sha256-lH0a8hOLzQfqRQDAP8xrNxGxwVW7EcjXyDOakbb+MCw=",
                "narSize": 1,
                "references": helpers,
            },
            *[
                {
                    "path": path,
                    "deriver": "",
                    "narHash": nar_hash,
                    "narSize": nar_size,
                    "references": [],
                }
                for path, nar_hash, nar_size in self.REAL_DERIVERLESS_HELPERS
            ],
        ]

    def test_real_inventory_reports_the_twelve_unauthorized_helpers(self) -> None:
        pin = "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d"
        manifest = self._real_deriverless_manifest()
        expected = {
            path for path, _, _ in self.REAL_DERIVERLESS_HELPERS
        } - self.LEGACY_DERIVERLESS_HELPERS
        self.assertEqual(len(self.REAL_DERIVERLESS_HELPERS), 14)
        self.assertEqual(len(expected), 12)

        workspace = Path(tempfile.mkdtemp())
        log = BuildLog(workspace / "closure.log")
        try:
            with mock.patch("environment_builder.cli.nix_eval_json", return_value=[]):
                with self.assertRaises(BuilderError) as raised:
                    cli._closure_license_entries(
                        {"nix": {"nixpkgs": pin}}, manifest, {}, 30, log
                    )
            message = raised.exception.message
            self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_UNKNOWN")
            self.assertIn("total=12", message)
            self.assertIn("captured=closure-license-inventory.json", message)
            self.assertIn("truncated=true", message)
            self.assertLessEqual(len(message), 1_000)

            captured = json.loads(
                (workspace / "closure-license-inventory.json").read_text()
            )
            self.assertEqual(captured["source"], "builder-deriver-less-helpers")
            self.assertEqual(captured["total"], 12)
            self.assertTrue(captured["captureComplete"])
            self.assertEqual(captured["captureReason"], "")
            reported = {candidate["storePath"] for candidate in captured["candidates"]}
            self.assertEqual(reported, expected)
            self.assertFalse(reported & self.LEGACY_DERIVERLESS_HELPERS)
            self.assertEqual(
                captured["sha256"],
                cli.sha256_text(cli.canonical_json(captured["candidates"])),
            )
            expected_referrers_sha256 = cli.sha256_text(
                cli.canonical_json(sorted([self.STDENV, self.NIX_SHELL_ENV]))
            )
            for candidate in captured["candidates"]:
                self.assertTrue(candidate["storePath"].startswith("/nix/store/"))
                self.assertTrue(candidate["narHash"].startswith("sha256-"))
                self.assertEqual(
                    candidate["referrerSetSha256"], expected_referrers_sha256
                )
                self.assertIn("regularFile", candidate)
        finally:
            log.close()

    def test_plan_supplied_exception_fields_never_authorize(self) -> None:
        pin = "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d"
        path, nar_hash, nar_size = next(
            row
            for row in self.REAL_DERIVERLESS_HELPERS
            if row[0] not in self.LEGACY_DERIVERLESS_HELPERS
        )
        entry = {
            "path": path,
            "deriver": "",
            "narHash": nar_hash,
            "narSize": nar_size,
            "references": [],
        }
        manifest = [entry]
        crafted_plan = {
            "nix": {"nixpkgs": pin},
            "planSha256": "a" * 64,
            "licenseInventory": {
                "helperExceptions": [
                    {
                        "storePath": entry["path"],
                        "narHash": entry["narHash"],
                        "name": "helper-0.sh",
                        "referrerSetSha256": cli.sha256_text(cli.canonical_json([])),
                        "regularFile": True,
                        "ruleSha256": "b" * 64,
                        "planSha256": "a" * 64,
                    }
                ],
                "sbomSha256": "c" * 64,
            },
        }
        workspace = Path(tempfile.mkdtemp())
        log = BuildLog(workspace / "closure.log")
        try:
            with mock.patch("environment_builder.cli.nix_eval_json", return_value=[]):
                with self.assertRaises(BuilderError) as raised:
                    cli._closure_license_entries(crafted_plan, manifest, {}, 30, log)
            self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_UNKNOWN")
            self.assertIn("total=1", raised.exception.message)
            self.assertIn(entry["path"], raised.exception.message)
        finally:
            log.close()

    def test_committed_environment_uses_the_devenv_package_profile(self) -> None:
        workspace = Path(tempfile.mkdtemp())
        (workspace / ".devenv").mkdir()
        target = "/nix/store/" + "a" * 32 + "-devenv-profile"
        (workspace / ".devenv" / "profile").symlink_to(target)
        self.assertEqual(
            cli._environment_profile(workspace, workspace / "run"), target
        )

    def test_committed_substrate_closure_entries_require_exact_reviewed_identities(self) -> None:
        pin = "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d"
        reviewed = [
            (
                "/nix/store/aiijyyiz8mrml76mr1kvx0r62aw8ccbn-devenv-1.11.2.drv",
                "/nix/store/mxi4r8qi2y79pybxyfzlqg5i8hl5a910-devenv-1.11.2",
                "devenv",
                "Apache-2.0",
            ),
            (
                "/nix/store/dzwdvpqgiv9ja73r6pfnkf4gdjk34x3n-nix-2.28.5.drv",
                "/nix/store/mxafjxh0amr24d2gb7n3km6hljj79qsj-nix-2.28.5",
                "nix",
                "LGPL-2.1-only",
            ),
            (
                "/nix/store/10jdyhddq82xfyfyrid403bdfsyq2l00-githooks-3.0.4.drv",
                "/nix/store/7s93k2darc8ba3n36j17dafzw7z165ck-githooks-3.0.4",
                "githooks",
                "MIT",
            ),
            ("", "/nix/store/3p306srz83h9z9v0ma9xcxb8y8cdxkxj-source", "nixpkgs", "MIT"),
            (
                "",
                "/nix/store/q8g9dljvn01w9fn5ih0yam13z96lxfa2-source",
                "git-hooks.nix",
                "MIT",
            ),
        ]
        workspace = Path(tempfile.mkdtemp())
        log = BuildLog(workspace / "resolve.log")
        try:
            for deriver, path, name, license_value in reviewed:
                with mock.patch(
                    "environment_builder.cli.nix_eval_json", return_value=[]
                ):
                    entries = cli._closure_license_entries(
                        {"nix": {"nixpkgs": pin}},
                        [{"path": path, "deriver": deriver}],
                        {},
                        30,
                        log,
                    )
                self.assertEqual(entries[0]["name"], name)
                self.assertEqual(entries[0]["license"], license_value)

            for fabricate in [
                "/nix/store/" + "f" * 32 + "-devenv-1.0",
                "/nix/store/" + "f" * 32 + "-nix-1.0",
                "/nix/store/" + "f" * 32 + "-nixpkgs-1.0",
                "/nix/store/" + "f" * 32 + "-git-hooks-1.0",
            ]:
                with mock.patch(
                    "environment_builder.cli.nix_eval_json", return_value=[]
                ):
                    with self.assertRaises(BuilderError) as raised:
                        cli._closure_license_entries(
                            {"nix": {"nixpkgs": pin}},
                            [{"path": fabricate, "deriver": "/nix/store/fabricated.drv"}],
                            {},
                            30,
                            log,
                        )
                self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_UNKNOWN")
        finally:
            log.close()

    def test_fabricated_sh_package_with_deriver_fails_closed(self) -> None:
        pin = "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d"
        workspace = Path(tempfile.mkdtemp())
        log = BuildLog(workspace / "resolve.log")
        try:
            with mock.patch(
                "environment_builder.cli.nix_eval_json", return_value=[]
            ) as evaluate:
                with self.assertRaises(BuilderError) as raised:
                    cli._closure_license_entries(
                        {"nix": {"nixpkgs": pin}},
                        [
                            {
                                "path": "/nix/store/" + "e" * 32 + "-concealed-package.sh",
                                "deriver": "/nix/store/concealed-package.drv",
                            }
                        ],
                        {},
                        30,
                        log,
                    )
            self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_UNKNOWN")
            self.assertTrue(evaluate.called)
            expressions = [call.args[0] for call in evaluate.call_args_list]
            self.assertIn('safePackageSet "python312Packages"', expressions[0])
            self.assertTrue(expressions[-1].endswith("in builtins.attrNames pkgs"))
        finally:
            log.close()

    def test_strip_sh_helper_without_deriver_is_not_a_package(self) -> None:
        pin = "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d"
        workspace = Path(tempfile.mkdtemp())
        log = BuildLog(workspace / "resolve.log")
        try:
            with mock.patch(
                "environment_builder.cli.nix_eval_json", return_value=[]
            ) as evaluate:
                entries = cli._closure_license_entries(
                    {"nix": {"nixpkgs": pin}},
                    [
                        {
                            "path": "/nix/store/pilsssjjdxvdphlg2h19p0bfx5q0jzkn-strip.sh",
                            "deriver": None,
                        }
                    ],
                    {},
                    30,
                    log,
                )
            self.assertEqual(entries, [])
            evaluate.assert_not_called()
        finally:
            log.close()

    def test_move_docs_helper_without_deriver_is_not_a_package(self) -> None:
        pin = "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d"
        workspace = Path(tempfile.mkdtemp())
        log = BuildLog(workspace / "resolve.log")
        try:
            with mock.patch(
                "environment_builder.cli.nix_eval_json", return_value=[]
            ) as evaluate:
                entries = cli._closure_license_entries(
                    {"nix": {"nixpkgs": pin}},
                    [
                        {
                            "path": "/nix/store/5yzw0vhkyszf2d179m0qfkgxmp5wjjx4-move-docs.sh",
                            "deriver": None,
                        }
                    ],
                    {},
                    30,
                    log,
                )
            self.assertEqual(entries, [])
            evaluate.assert_not_called()
        finally:
            log.close()

    def test_unreviewed_deriverless_closure_path_fails_closed(self) -> None:
        pin = "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d"
        workspace = Path(tempfile.mkdtemp())
        log = BuildLog(workspace / "resolve.log")
        try:
            with mock.patch(
                "environment_builder.cli.nix_eval_json", return_value=[]
            ) as evaluate:
                with self.assertRaises(BuilderError) as raised:
                    cli._closure_license_entries(
                        {"nix": {"nixpkgs": pin}},
                        [
                            {
                                "path": "/nix/store/" + "f" * 32 + "-unknown-source",
                                "deriver": None,
                            }
                        ],
                        {},
                        30,
                        log,
                    )
            self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_UNKNOWN")
            evaluate.assert_not_called()
        finally:
            log.close()

    def test_closure_audit_excludes_only_the_exact_devshell_wrapper(self) -> None:
        root = "/nix/store/" + "a" * 32 + "-devshell"
        package = "/nix/store/" + "b" * 32 + "-bash-5.2"
        unknown = "/nix/store/" + "c" * 32 + "-mystery-1.0"
        manifest = [
            {"path": root, "deriver": "/nix/store/root.drv"},
            {"path": package, "deriver": "/nix/store/bash.drv"},
        ]
        plan = {"nix": {"nixpkgs": "github:NixOS/nixpkgs/" + "d" * 40}}
        workspace = Path(tempfile.mkdtemp())
        log = BuildLog(workspace / "resolve.log")
        observed = {
            "path": package,
            "name": "bash",
            "version": "5.2",
            "license": "GPL-3.0-or-later",
            "unfree": False,
        }
        try:
            with mock.patch(
                "environment_builder.cli.nix_eval_json", return_value=[observed]
            ):
                entries = cli._closure_license_entries(
                    plan, manifest, {}, 30, log, exclude={root}
                )
            self.assertEqual([entry["path"] for entry in entries], [package])

            # An arbitrary unknown package output is not silently excluded.
            manifest.append({"path": unknown, "deriver": "/nix/store/mystery.drv"})

            def evaluate(expression, *_args, **_kwargs):
                if expression.endswith("in builtins.attrNames pkgs"):
                    return ["bash"]
                return [observed]

            with mock.patch(
                "environment_builder.cli.nix_eval_json", side_effect=evaluate
            ):
                with self.assertRaises(BuilderError) as raised:
                    cli._closure_license_entries(
                        plan, manifest, {}, 30, log, exclude={root}
                    )
            self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_UNKNOWN")
        finally:
            log.close()

    def test_committed_dynamic_config_ast_is_rejected(self) -> None:
        from environment_builder.util import sha256_text

        # Normalised `nix-instantiate --parse` ASTs: direct, merged, long
        # whitespace and a nested `let` between the merge and the dynamic key.
        rejected_asts = [
            '{ outputs = ({ nixpkgs }: import nixpkgs { config = { "${key}" = (_: true); }; }); }',
            '{ outputs = ({ nixpkgs }: import nixpkgs { config = ({ } // { "${key}" = (_: true); }); }); }',
            '{ outputs = ({ nixpkgs }: import nixpkgs { config = ({ } // (let x = 1; in { "${key}" = (_: true); })); }); }',
            '{ outputs = ({ nixpkgs }: let settings = { "${allow}" = (_: true); }; in import nixpkgs { config = settings; }); }',
        ]
        from environment_builder.policy import (
            reject_computed_nixpkgs_import,
            reject_dynamic_config_ast,
        )

        for ast in rejected_asts:
            with self.assertRaises(BuilderError) as raised:
                reject_dynamic_config_ast(ast, "flake.nix")
            self.assertEqual(raised.exception.code, "ENVIRONMENT_SANDBOX_DENIED")

        rejected_import_asts = [
            '{ outputs = ({ nixpkgs }: let configKey = ("con" + "fig"); settings = { "${allow}" = (_: true); }; in (import nixpkgs { "${configKey}" = settings; })); }',
            '{ outputs = ({ nixpkgs }: let args = { config = { allowUnfree = false; }; }; in (import nixpkgs args)); }',
            '{ outputs = ({ nixpkgs }: import nixpkgs ({} // { "${key}" = (_: true); })); }',
            '{ outputs = ({ nixpkgs }: let f = import; in (f nixpkgs { config = { allowUnfree = false; }; })); }',
        ]
        for ast in rejected_import_asts:
            with self.assertRaises(BuilderError) as raised:
                reject_computed_nixpkgs_import(ast, "flake.nix")
            self.assertEqual(raised.exception.code, "ENVIRONMENT_SANDBOX_DENIED")

        accepted_import_asts = [
            '{ outputs = ({ nixpkgs }: import nixpkgs { config = { allowUnfree = false; }; }); }',
            '{ outputs = ({ nixpkgs }: import nixpkgs { overlays = [ ]; }); }',
            '{ outputs = ({ nixpkgs }: let system = "x86_64-linux"; pkgs = import nixpkgs { inherit system; }; in { devShells = { "${system}" = { default = (pkgs.mkShell { }); }; }; }); }',
        ]
        for ast in accepted_import_asts:
            reject_dynamic_config_ast(ast, "flake.nix")
            reject_computed_nixpkgs_import(ast, "flake.nix")

        conventional_ast = (
            '{ outputs = ({ nixpkgs }: let system = "x86_64-linux"; '
            'pkgs = import nixpkgs { inherit system; }; in '
            '{ devShells = { "${system}" = { default = (pkgs.mkShell { }); }; }; }); }'
        )
        reject_dynamic_config_ast(conventional_ast, "flake.nix")
        reject_computed_nixpkgs_import(conventional_ast, "flake.nix")
        reject_dynamic_config_ast(
            '{ outputs = ({ nixpkgs }: import nixpkgs { config = { allowUnfree = false; }; }); }',
            "flake.nix",
        )

        raw = (
            "let key = \"allowUn\" + \"freePredicate\"; "
            "in import nixpkgs { config = {} // "
            + " " * 4000
            + " (let x = 1; in { ${key} = _: true; }); }"
        )
        file = EnvironmentFile("flake.nix", sha256_text(raw), "PROJECT", raw)
        with mock.patch(
            "environment_builder.cli.nix_parse", return_value=rejected_asts[2]
        ) as parse:
            with self.assertRaises(BuilderError) as raised:
                cli.validate_nix_config_ast([file])
        self.assertEqual(raised.exception.code, "ENVIRONMENT_SANDBOX_DENIED")
        parse.assert_called_once()

        alias_raw = (
            'let allow = "allowUn" + "freePredicate"; '
            'settings = { ${allow} = _: true; }; '
            'in import nixpkgs { config = settings; }'
        )
        alias_file = EnvironmentFile(
            "flake.nix", sha256_text(alias_raw), "PROJECT", alias_raw
        )
        with mock.patch(
            "environment_builder.cli.nix_parse", return_value=rejected_asts[3]
        ):
            with self.assertRaises(BuilderError) as raised:
                cli.validate_nix_config_ast([alias_file])
        self.assertEqual(raised.exception.code, "ENVIRONMENT_SANDBOX_DENIED")

        computed_key_raw = (
            'let configKey = "con" + "fig"; '
            'allow = "allowUn" + "freePredicate"; '
            'settings = { ${allow} = _: true; }; '
            'in import nixpkgs { ${configKey} = settings; }'
        )
        computed_file = EnvironmentFile(
            "flake.nix", sha256_text(computed_key_raw), "PROJECT", computed_key_raw
        )
        with mock.patch(
            "environment_builder.cli.nix_parse",
            return_value=rejected_import_asts[0],
        ):
            with self.assertRaises(BuilderError) as raised:
                cli.validate_nix_config_ast([computed_file])
        self.assertEqual(raised.exception.code, "ENVIRONMENT_SANDBOX_DENIED")

        conventional = (
            "outputs = { self, nixpkgs }: "
            "let system = \"x86_64-linux\"; in "
            "{ devShells.${system}.default = nixpkgs.legacyPackages.${system}.mkShell { }; };"
        )
        validate_nix_constructs(
            [EnvironmentFile("flake.nix", sha256_text(conventional), "PROJECT", conventional)]
        )

    def test_command_check_rejects_shell_builtins_and_accepts_real_binary(self) -> None:
        script = (
            'p=$(command -v "$1") || exit 1; '
            'case "$p" in /*) ;; *) exit 1;; esac; '
            'test -x "$p" && printf "%s" "$p"'
        )
        for executable, expected in [("source", False), ("sh", True)]:
            result = subprocess.run(
                ["sh", "-c", script, "sh", executable],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(result.returncode == 0, expected, executable)

    def test_package_metadata_uses_the_plan_pin_not_a_workspace_flake(self) -> None:
        pin = "github:NixOS/nixpkgs/" + "a" * 40
        expression = cli._package_metadata_expression(
            pin, [{"name": "ripgrep", "attr": "ripgrep"}]
        )
        self.assertIn(pin, expression)
        self.assertNotIn("path:", expression)
        closure = cli._closure_metadata_expression(
            pin, ["/nix/store/" + "b" * 32 + "-bash-5.2"]
        )
        self.assertIn(pin, closure)
        self.assertIn("/nix/store/" + "b" * 32 + "-bash-5.2", closure)

    def test_closure_license_policy_rejects_unfree_denied_and_unknown(self) -> None:
        base = {
            "path": "/nix/store/" + "a" * 32 + "-bash-5.2",
            "name": "bash",
            "version": "5.2",
            "license": "GPL-3.0-or-later",
            "unfree": False,
        }
        self.assertEqual(validate_closure_licenses([base])[0]["name"], "bash")
        for change, code in [
            ({"unfree": True}, "ENVIRONMENT_UNFREE_REQUIRES_OWNER"),
            ({"license": "AGPL-3.0-only"}, "ENVIRONMENT_LICENSE_DENIED"),
            ({"license": "NOASSERTION"}, "ENVIRONMENT_LICENSE_UNKNOWN"),
            ({"license": "Unknown-Proprietary"}, "ENVIRONMENT_LICENSE_UNKNOWN"),
        ]:
            entry = {**base, **change}
            with self.assertRaises(BuilderError) as raised:
                validate_closure_licenses([entry])
            self.assertEqual(raised.exception.code, code, change)

    def test_exact_source_license_origin_accepts_unversioned_identities(self) -> None:
        pin = next(iter(cli.SOURCE_LICENSE_ORIGINS))
        for (deriver, path), origin in cli.SOURCE_LICENSE_ORIGINS[pin].items():
            entry = {"path": path, "version": "", **origin}
            validated = validate_closure_licenses([entry])[0]
            self.assertEqual(validated["name"], origin["name"])
            self.assertEqual(validated["version"], "")
            self.assertEqual(validated["versionState"], "unversioned")
            self.assertEqual(validated["license"], "MIT")
            self.assertEqual(
                validated["sourceOrigin"]["deriver"], deriver
            )
            self.assertEqual(
                validated["sourceOrigin"]["storePath"], path
            )
            self.assertEqual(
                len(validated["sourceOrigin"]["inputSources"]),
                16 if origin["name"] == "stdenv-linux" else 3,
            )

        base = {"path": path, "version": "", **origin}
        mutations = [
            ("pin", "github:NixOS/nixpkgs/" + "b" * 40),
            ("deriver", "/nix/store/" + "b" * 32 + "-other.drv"),
            ("storePath", "/nix/store/" + "b" * 32 + "-other"),
            ("narHash", "sha256-" + "A" * 43 + "="),
            ("sourceStorePath", "/nix/store/" + "b" * 32 + "-source"),
            ("sourceNarSha256", "sha256-" + "A" * 43 + "="),
            ("licenseFile", "LICENSE"),
            ("licenseFileSha256", "b" * 64),
            ("compositionNarSha256", "sha256-" + "A" * 43 + "="),
            ("compositionNarSize", 0),
        ]
        for field, value in mutations:
            entry = json.loads(json.dumps(base))
            entry["sourceOrigin"][field] = value
            with self.assertRaises(BuilderError) as raised:
                validate_closure_licenses([entry])
            self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_UNKNOWN", field)

        # The output composition NAR must be the exact output NAR itself.
        entry = json.loads(json.dumps(base))
        entry["sourceOrigin"]["compositionNarSha256"] = "sha256-" + "A" * 43 + "="
        with self.assertRaises(BuilderError) as raised:
            validate_closure_licenses([entry])
        self.assertIn("inconsistent", raised.exception.message)
        # The explicit version state is refused when it disagrees with the
        # exact origin: no empty-version or origin-carrying "known" exception.
        entry = json.loads(json.dumps(base))
        entry["versionState"] = "known"
        with self.assertRaises(BuilderError):
            validate_closure_licenses([entry])
        entry = json.loads(json.dumps(base))
        entry["version"] = "1.0"
        with self.assertRaises(BuilderError):
            validate_closure_licenses([entry])
        entry = json.loads(json.dumps(base))
        entry["sourceOrigin"]["extra"] = "value"
        with self.assertRaises(BuilderError):
            validate_closure_licenses([entry])
        entry = json.loads(json.dumps(base))
        entry["sourceOrigin"]["inputSources"][0]["extra"] = "value"
        with self.assertRaises(BuilderError):
            validate_closure_licenses([entry])

        entry = json.loads(json.dumps(base))
        entry["sourceOrigin"]["inputSources"][0]["sha256"] = "b" * 64
        with self.assertRaises(BuilderError):
            validate_closure_licenses([entry])
        entry = json.loads(json.dumps(base))
        entry["version"] = "1.0"
        with self.assertRaises(BuilderError):
            validate_closure_licenses([entry])
        entry = json.loads(json.dumps(base))
        del entry["sourceOrigin"]
        with self.assertRaises(BuilderError):
            validate_closure_licenses([entry])
        # A name-only or wildcard origin is not enough; the exact key is
        # required and ordinary transitive entries keep their separate policy.
        ordinary = {
            "path": "/nix/store/" + "c" * 32 + "-gnu-config",
            "name": "gnu-config",
            "version": "2024-01-01",
            "license": "GPL-3.0-or-later",
            "unfree": False,
        }
        validated_ordinary = validate_closure_licenses([ordinary])[0]
        self.assertEqual(validated_ordinary["name"], "gnu-config")
        self.assertEqual(validated_ordinary["versionState"], "known")
        # A known identity with no version, or a known identity carrying a
        # source origin, is not an unversioned exception.
        empty_version = {**ordinary, "version": ""}
        with self.assertRaises(BuilderError):
            validate_closure_licenses([empty_version])
        known_with_origin = {**base, "versionState": "known"}
        with self.assertRaises(BuilderError):
            validate_closure_licenses([known_with_origin])
        # The reviewed substrate lookup returns the exact origin only for the
        # exact (pin, deriver, store path) key.
        for (deriver, path), table_entry in cli.SOURCE_LICENSE_ORIGINS[pin].items():
            reviewed = cli._reviewed_substrate_identity(pin, path, deriver)
            self.assertIsNotNone(reviewed)
            self.assertEqual(reviewed["path"], path)
            self.assertEqual(reviewed["sourceOrigin"], table_entry["sourceOrigin"])
            self.assertEqual(reviewed["versionState"], "unversioned")
            self.assertIsNone(cli._reviewed_substrate_identity(pin + "0", path, deriver))
            self.assertIsNone(cli._reviewed_substrate_identity(pin, path + "-other", deriver))
            self.assertIsNone(cli._reviewed_substrate_identity(pin, path, deriver + "x"))

    def test_reviewed_source_license_origins_require_exact_evidence(self) -> None:
        import tempfile

        from environment_builder import policy

        document = json.loads(Path(policy.SOURCE_LICENSE_ORIGINS_FILE).read_text())
        self.assertEqual(
            set(document["evidence"]),
            {
                "compositionAuditCanonicalVerifyLogSha256",
                "compositionAuditSha256Sums",
                "independentReconstructionSha256Sums",
                "licenseEvidenceV2Sha256",
            },
        )
        self.assertTrue(
            all(len(value) == 64 for value in document["evidence"].values())
        )
        mutations = [
            lambda changed: changed["evidence"].__setitem__("extraKey", "a" * 64),
            lambda changed: changed["evidence"].pop(
                "independentReconstructionSha256Sums"
            ),
            lambda changed: changed["evidence"].__setitem__(
                "licenseEvidenceV2Sha256", "not-a-hash"
            ),
            lambda changed: changed["identities"].append(
                json.loads(json.dumps(changed["identities"][0]))
            ),
        ]
        original = policy.SOURCE_LICENSE_ORIGINS_FILE
        try:
            for mutate in mutations:
                changed = json.loads(json.dumps(document))
                mutate(changed)
                with tempfile.NamedTemporaryFile(
                    "w", suffix=".json", delete=False
                ) as handle:
                    json.dump(changed, handle)
                    path = Path(handle.name)
                try:
                    policy.SOURCE_LICENSE_ORIGINS_FILE = path
                    with self.assertRaises(BuilderError) as raised:
                        policy._load_source_license_origins()
                    self.assertEqual(
                        raised.exception.code, "ENVIRONMENT_LICENSE_UNKNOWN"
                    )
                finally:
                    path.unlink()
        finally:
            policy.SOURCE_LICENSE_ORIGINS_FILE = original
        self.assertEqual(len(policy._load_source_license_origins()), 1)

    def test_missing_command_executable_is_rejected(self) -> None:
        plan = {"commands": {"test": {"argv": ["cargo", "test"]}}}
        with mock.patch(
            "environment_builder.cli.check_command_available",
            return_value=(False, "not found"),
        ):
            with self.assertRaises(BuilderError) as raised:
                cli._verify_command_executables(
                    Path("/tmp"),
                    Path("/tmp"),
                    plan,
                    offline=True,
                    resources={"timeoutSecs": 30},
                    timeout=30,
                    proxy=None,
                )
        self.assertEqual(raised.exception.code, "ENVIRONMENT_PLAN_INVALID")
        with mock.patch(
            "environment_builder.cli.check_command_available",
            return_value=(True, "/nix/store/cargo"),
        ):
            cli._verify_command_executables(
                Path("/tmp"),
                Path("/tmp"),
                plan,
                offline=True,
                resources={"timeoutSecs": 30},
                timeout=30,
                proxy=None,
            )

    def test_package_source_must_name_the_exact_validated_attribute(self) -> None:
        validate_package_source(
            {"name": "nodejs", "attr": "nodejs_22", "source": "nixpkgs:nodejs_22"}
        )
        validate_package_source({"name": "ripgrep", "source": "nixpkgs"})
        for package in [
            {"name": "nodejs", "attr": "nodejs_22", "source": "nixpkgs:other"},
            {"name": "nodejs", "attr": "nodejs_22", "source": "cargo"},
            {"name": "nodejs", "attr": "bad attr", "source": "nixpkgs"},
        ]:
            with self.assertRaises(BuilderError):
                validate_package_source(package)

    def test_pinned_fetch_is_allowed(self) -> None:
        validate_nix_constructs(
            [
                env_file(
                    "flake.nix",
                    "inputs.x.url = \"github:NixOS/nixpkgs/" + "a" * 40 + "\";\n"
                    "{ x = builtins.fetchTarball { url = \"https://example.invalid/x\"; sha256 = \"sha256-"
                    + "A" * 44
                    + "\"; }; }",
                )
            ]
        )

    def test_known_bsd4uc_is_accepted_with_other_known_closure_licenses(self) -> None:
        entry = {
            "path": "/nix/store/" + "a" * 32 + "-util-linux-minimal-2.41.1-lib",
            "name": "util-linux-minimal",
            "version": "2.41.1",
            "license": (
                "GPL-2.0-only AND GPL-2.0-or-later AND GPL-3.0-or-later "
                "AND LGPL-2.1-or-later AND BSD-3-Clause "
                "AND BSD-4-Clause-UC AND publicDomain"
            ),
            "unfree": False,
        }
        validated = validate_closure_licenses([entry])
        self.assertEqual(validated[0]["name"], "util-linux-minimal")

    def test_known_python20_is_accepted_in_the_closure_catalogue(self) -> None:
        entries = [
            {
                "path": "/nix/store/" + "a" * 32 + "-python3-3.12.12",
                "name": "python3",
                "version": "3.12.12",
                "license": "Python-2.0",
                "unfree": False,
            },
            {
                "path": "/nix/store/" + "b" * 32 + "-python3.12-typing-extensions-4.13.2",
                "name": "typing-extensions",
                "version": "4.13.2",
                "license": "Python-2.0",
                "unfree": False,
            },
        ]
        validated = validate_closure_licenses(entries)
        self.assertEqual(
            [entry["name"] for entry in validated],
            ["python3", "typing-extensions"],
        )
        # Core selects packages from the selected context, not the closure profile.
        with self.assertRaises(BuilderError) as raised:
            validate_license_expression("Python-2.0")
        self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_UNKNOWN")

    def test_license_catalog_and_profile_are_shared_and_legacy(self) -> None:
        import environment_builder.license_policy as policy_data

        catalog, profile = policy_data.load_default()
        self.assertEqual(catalog.revision, "spdx-catalog-2026-11-16")
        self.assertEqual(len(catalog.entries), 36)
        self.assertEqual(profile.mode, "legacy-current")
        self.assertFalse(policy_data.b_active(profile))
        selected = set(profile.contexts["selected"]["allowedIds"])
        closure = set(profile.contexts["closure"]["allowedIds"])
        self.assertEqual(len(selected), 16)
        self.assertEqual(len(closure), 30)
        for identifier in ("BSD-4-Clause-UC", "Python-2.0"):
            self.assertIn(identifier, closure)
            self.assertNotIn(identifier, selected)
        self.assertIn("publicDomain", closure)
        self.assertNotIn("Public Domain", closure)
        self.assertEqual(catalog.alias_index["Public Domain"], "publicDomain")

    def test_real_33_entry_inventory_is_accepted_by_the_shared_closure_catalog(
        self,
    ) -> None:
        fixture = json.loads(
            (HERE / "fixtures" / "closure-license-inventory-33.json").read_text(
                encoding="utf-8"
            )
        )
        entries = fixture["entries"]
        self.assertEqual(fixture["count"], 33)
        self.assertEqual(len(entries), 33)
        validated = validate_closure_licenses(entries)
        self.assertEqual(len(validated), 33)
        self.assertEqual(
            {entry["name"] for entry in validated},
            {entry["name"] for entry in entries},
        )
        self.assertIn(
            "util-linux-minimal", {entry["name"] for entry in validated}
        )
        self.assertIn("python3", {entry["name"] for entry in validated})
        self.assertIn("typing-extensions", {entry["name"] for entry in validated})

    def test_all_closure_license_violations_are_retained_in_one_pass(self) -> None:
        entries = [
            {
                "path": "/nix/store/" + "a" * 32 + "-python3-3.12.12",
                "name": "python3",
                "version": "3.12.12",
                "license": "LicenseRef-Not-A-Catalogue-Id",
                "unfree": False,
            },
            {
                "path": "/nix/store/" + "b" * 32 + "-demo-1.0",
                "name": "demo",
                "version": "1.0",
                "license": "LicenseRef-Demo",
                "unfree": False,
            },
            {
                "path": "/nix/store/" + "c" * 32 + "-bash-5.2",
                "name": "bash",
                "version": "5.2",
                "license": "GPL-3.0-or-later",
                "unfree": False,
            },
        ]
        with tempfile.TemporaryDirectory() as directory:
            with BuildLog(Path(directory) / "resolve.log") as log:
                with self.assertRaises(BuilderError) as raised:
                    cli._validate_closure_licenses_reporting_all(entries, log)
            self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_UNKNOWN")
            self.assertTrue(
                raised.exception.message.startswith(
                    "2 closure license violations; ids=demo@1.0,python3@3.12.12"
                ),
                raised.exception.message,
            )
            self.assertIn(
                "licenses=LicenseRef-Demo,LicenseRef-Not-A-Catalogue-Id",
                raised.exception.message,
            )
            self.assertIn("expected=3 observed=3", raised.exception.message)
            self.assertIn("capture=complete", raised.exception.message)
            path = Path(directory) / "closure-license-inventory.json"
            payload = json.loads(path.read_text())
            self.assertEqual(payload["expected"], 3)
            self.assertEqual(payload["observed"], 3)
            self.assertEqual(payload["violationCount"], 2)
            self.assertEqual(
                [entry["name"] for entry in payload["entries"]],
                ["python3", "demo", "bash"],
            )
            self.assertEqual(
                [item["name"] for item in payload["violations"]], ["python3", "demo"]
            )
            self.assertTrue(payload["captureComplete"])
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            log_text = (Path(directory) / "resolve.log").read_text()
            self.assertIn("closure-license-inventory:", log_text)
            self.assertIn("closure-license-inventory-entries:", log_text)
            self.assertIn("python3", log_text)

    def test_denied_unknown_and_unfree_are_all_reported_without_hiding_denied(self) -> None:
        entries = [
            {
                "path": "/nix/store/" + "a" * 32 + "-bash-5.2",
                "name": "bash",
                "version": "5.2",
                "license": "GPL-3.0-or-later",
                "unfree": False,
            },
            {
                "path": "/nix/store/" + "b" * 32 + "-denied-1.0",
                "name": "denied",
                "version": "1.0",
                "license": "AGPL-3.0-only",
                "unfree": False,
            },
            {
                "path": "/nix/store/" + "c" * 32 + "-unknown-1.0",
                "name": "unknown",
                "version": "1.0",
                "license": "LicenseRef-Not-A-Catalogue-Id",
                "unfree": False,
            },
            {
                "path": "/nix/store/" + "d" * 32 + "-unfree-1.0",
                "name": "unfree",
                "version": "1.0",
                "license": "MIT",
                "unfree": True,
            },
        ]
        with tempfile.TemporaryDirectory() as directory:
            with BuildLog(Path(directory) / "resolve.log") as log:
                with self.assertRaises(BuilderError) as raised:
                    cli._validate_closure_licenses_reporting_all(entries, log)
            self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_DENIED")
            self.assertIn("ids=denied@1.0,unfree@1.0,unknown@1.0", raised.exception.message)
            self.assertIn("AGPL-3.0-only", raised.exception.message)
            self.assertIn("LicenseRef-Not-A-Catalogue-Id", raised.exception.message)
            self.assertIn("MIT", raised.exception.message)
            payload = json.loads(
                (Path(directory) / "closure-license-inventory.json").read_text()
            )
            self.assertEqual(payload["expected"], 4)
            self.assertEqual(payload["observed"], 4)
            self.assertEqual(payload["violationCount"], 3)
            self.assertEqual(payload["errorCode"], "ENVIRONMENT_LICENSE_DENIED")

    def test_single_closure_violation_still_writes_the_inventory(self) -> None:
        entries = [
            {
                "path": "/nix/store/" + "a" * 32 + "-python3-3.12.12",
                "name": "python3",
                "version": "3.12.12",
                "license": "LicenseRef-Not-A-Catalogue-Id",
                "unfree": False,
            }
        ]
        with tempfile.TemporaryDirectory() as directory:
            with BuildLog(Path(directory) / "resolve.log") as log:
                with self.assertRaises(BuilderError) as raised:
                    cli._validate_closure_licenses_reporting_all(entries, log)
            self.assertTrue(
                raised.exception.message.startswith(
                    "1 closure license violations; ids=python3@3.12.12"
                ),
                raised.exception.message,
            )
            payload = json.loads(
                (Path(directory) / "closure-license-inventory.json").read_text()
            )
            self.assertEqual(payload["violationCount"], 1)
            self.assertEqual(payload["expected"], 1)

    def test_non_object_closure_entry_is_inventoried_as_partial_structure(self) -> None:
        entries = [
            {
                "path": "/nix/store/" + "a" * 32 + "-bash-5.2",
                "name": "bash",
                "version": "5.2",
                "license": "GPL-3.0-or-later",
                "unfree": False,
            },
            "not-an-object",
        ]
        with tempfile.TemporaryDirectory() as directory:
            with BuildLog(Path(directory) / "resolve.log") as log:
                with self.assertRaises(BuilderError) as raised:
                    cli._validate_closure_licenses_reporting_all(entries, log)
            self.assertEqual(raised.exception.code, "ENVIRONMENT_SPEC_INVALID")
            payload = json.loads(
                (Path(directory) / "closure-license-inventory.json").read_text()
            )
            self.assertEqual(payload["expected"], 2)
            self.assertEqual(payload["observed"], 2)
            self.assertEqual(payload["violationCount"], 1)
            self.assertEqual(payload["violations"][0]["entryType"], "non-object")
            self.assertIn("ids=index:1", raised.exception.message)

    def test_inventory_redacts_secret_shaped_values_and_is_private(self) -> None:
        entries = [
            {
                "path": "/nix/store/" + "a" * 32 + "-secret-1.0",
                "name": "token=abcdefghijklmnop",
                "version": "1.0",
                "license": "LicenseRef-Secret",
                "unfree": False,
            }
        ]
        with tempfile.TemporaryDirectory() as directory:
            with BuildLog(Path(directory) / "resolve.log") as log:
                with self.assertRaises(BuilderError) as raised:
                    cli._validate_closure_licenses_reporting_all(entries, log)
            path = Path(directory) / "closure-license-inventory.json"
            log_text = (Path(directory) / "resolve.log").read_text()
            self.assertNotIn("abcdefghijklmnop", raised.exception.message)
            self.assertNotIn("abcdefghijklmnop", path.read_text())
            self.assertNotIn("abcdefghijklmnop", log_text)
            self.assertIn("[REDACTED]", path.read_text())
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)

    def test_large_inventory_is_marked_as_a_partial_broker_capture(self) -> None:
        entries = [
            {
                "path": "/nix/store/" + f"{index:032x}" + f"-package-{index}-1.0",
                "name": f"package-{index}",
                "version": "1.0",
                "license": f"LicenseRef-Many-{index}",
                "unfree": False,
            }
            for index in range(1_000)
        ]
        with tempfile.TemporaryDirectory() as directory:
            with BuildLog(Path(directory) / "resolve.log") as log:
                with self.assertRaises(BuilderError) as raised:
                    cli._validate_closure_licenses_reporting_all(entries, log)
            payload = json.loads(
                (Path(directory) / "closure-license-inventory.json").read_text()
            )
            self.assertEqual(payload["expected"], 1_000)
            self.assertEqual(payload["observed"], 1_000)
            self.assertEqual(payload["violationCount"], 1_000)
            self.assertFalse(payload["captureComplete"])
            self.assertIn("expected=1000 observed=1000", raised.exception.message)
            self.assertIn("capture=partial", raised.exception.message)
            self.assertIn("idsTruncated=true", raised.exception.message)

    def test_unknown_license_is_rejected(self) -> None:
        with self.assertRaises(BuilderError) as raised:
            validate_license_expression("NOASSERTION")
        self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_UNKNOWN")

    def test_denied_license_is_rejected(self) -> None:
        with self.assertRaises(BuilderError) as raised:
            validate_license_expression("AGPL-3.0-only")
        self.assertEqual(raised.exception.code, "ENVIRONMENT_LICENSE_DENIED")

    def test_selected_nested_sets_follow_plan_packages_and_toolchains(self) -> None:
        self.assertEqual(
            cli._selected_package_set_names(
                {"packages": [{"attr": "python312Packages.fastapi"}]}
            ),
            ["python312Packages"],
        )
        self.assertEqual(
            cli._selected_package_set_names(
                {"toolchains": [{"id": "python3", "version": "3.11.9"}]}
            ),
            ["python311Packages"],
        )
        self.assertEqual(
            cli._selected_package_set_names(
                {"toolchains": [{"id": "node", "version": "22.14.0"}]}
            ),
            ["nodePackages"],
        )
        self.assertEqual(cli._selected_package_set_names({}), [])

    def test_unfree_without_override_is_rejected(self) -> None:
        package = {
            "name": "proprietary",
            "version": "1.0",
            "license": "MIT",
            "source": "nixpkgs",
            "unfree": True,
        }
        plan = {
            "packages": [package],
            "licenseInventory": license_inventory([package]),
        }
        with self.assertRaises(BuilderError) as raised:
            validate_license_inventory(spec(), plan)
        self.assertEqual(raised.exception.code, "ENVIRONMENT_UNFREE_REQUIRES_OWNER")

    def test_unfree_with_exact_override_is_allowed(self) -> None:
        package = {
            "name": "proprietary",
            "version": "1.0",
            "license": "MIT",
            "source": "nixpkgs",
            "unfree": True,
        }
        override = {
            "id": "override-1",
            "package": "proprietary",
            "version": "1.0",
            "license": "MIT",
            "planSha256": "c" * 64,
            "reason": "owner approved exact package",
            "decisionId": "decision-1",
            "expiresAt": "2030-01-01T00:00:00Z",
        }
        plan = {
            "packages": [package],
            "licenseInventory": license_inventory([package], [override]),
        }
        validated = validate_license_inventory(spec(), plan)
        self.assertEqual(validated["allowUnfree"], False)

    def test_broker_environment_egress_network_is_accepted_but_arbitrary_names_are_not(self) -> None:
        plan = {
            "network": {
                "build": "NONE",
                "fetch": "BROKER",
                "fetchAllowlist": ["https://cache.nixos.org"],
            }
        }
        request = {
            "fetchNetwork": "factory-env-egress-1",
            "fetchProxy": "http://10.91.1.1:18080",
            "fetchPolicy": {
                "network": "factory-env-egress-1",
                "proxy": "http://10.91.1.1:18080",
                "allowlist": ["https://cache.nixos.org"],
                "enforcedBy": "broker",
            },
        }
        validate_fetch_policy(request, plan, "resolve")
        for invalid in ("host", "container", "factory-env-egress-0", "factory-env-egress-999", "factory-env-egress-"):
            request["fetchNetwork"] = invalid
            with self.assertRaises(BuilderError) as raised:
                validate_fetch_policy(request, plan, "resolve")
            self.assertEqual(raised.exception.code, "ENVIRONMENT_NETWORK_DENIED")

    def test_resolution_file_is_typed_and_hash_bound(self) -> None:
        import tempfile
        from pathlib import Path as FilePath

        with tempfile.TemporaryDirectory() as directory:
            workspace = FilePath(directory)
            content = '{"nodes":{"root":{}},"root":"root","version":7}\n'
            (workspace / "flake.lock").write_text(content, encoding="utf-8")
            file = _resolution_file(workspace, "flake.lock", "PROJECT")
            self.assertEqual(file["path"], "flake.lock")
            self.assertEqual(file["origin"], "PROJECT")
            self.assertEqual(file["sha256"], __import__("hashlib").sha256(content.encode()).hexdigest())
            (workspace / "flake.lock").write_text("not json", encoding="utf-8")
            with self.assertRaises(BuilderError) as raised:
                _resolution_file(workspace, "flake.lock", "PROJECT")
            self.assertEqual(raised.exception.code, "ENVIRONMENT_PIN_MISSING")

    def test_network_build_must_be_none(self) -> None:
        with self.assertRaises(BuilderError) as raised:
            validate_network({"build": "BROKER", "fetch": "BROKER", "fetchAllowlist": []})
        self.assertEqual(raised.exception.code, "ENVIRONMENT_NETWORK_DENIED")

    def test_network_allowlist_rejects_wildcards(self) -> None:
        with self.assertRaises(BuilderError) as raised:
            validate_network({"build": "NONE", "fetch": "BROKER", "fetchAllowlist": ["https://*"]})
        self.assertEqual(raised.exception.code, "ENVIRONMENT_NETWORK_DENIED")

    def test_sandbox_must_be_enabled(self) -> None:
        with self.assertRaises(BuilderError) as raised:
            validate_sandbox(
                {
                    "sandbox": False,
                    "impure": False,
                    "hostMounts": [],
                    "privileged": False,
                    "hostNetwork": False,
                    "hostSockets": [],
                }
            )
        self.assertEqual(raised.exception.code, "ENVIRONMENT_SANDBOX_DENIED")

    def test_resources_are_bounded(self) -> None:
        with self.assertRaises(BuilderError) as raised:
            validate_resources(
                {"cpu": 64, "memoryMiB": 4096, "diskMiB": 10240, "pids": 512, "timeoutSecs": 1800}
            )
        self.assertEqual(raised.exception.code, "ENVIRONMENT_RESOURCE_LIMIT")

    def test_check_argv_is_typed(self) -> None:
        with self.assertRaises(BuilderError):
            validate_check(
                {
                    "checkId": "c1",
                    "description": "run the tests",
                    "argv": "npm test",
                    "cwd": ".",
                    "timeoutSecs": 60,
                }
            )
        parsed = validate_check(
            {
                "checkId": "c1",
                "description": "run the tests",
                "argv": ["npm", "test"],
                "cwd": ".",
                "timeoutSecs": 60,
                "expectExit": 0,
            }
        )
        self.assertEqual(parsed["argv"], ["npm", "test"])
        self.assertEqual(parsed["description"], "run the tests")
        with self.assertRaises(BuilderError):
            validate_check(
                {
                    "checkId": "c1",
                    "description": "x" * 501,
                    "argv": ["npm", "test"],
                    "cwd": ".",
                    "timeoutSecs": 60,
                }
            )
        with self.assertRaises(BuilderError):
            validate_check(
                {
                    "checkId": "c1",
                    "description": "   ",
                    "argv": ["npm", "test"],
                    "cwd": ".",
                    "timeoutSecs": 60,
                }
            )


    def test_fetch_policy_rejects_host_and_unenforced_proxy(self) -> None:
        plan = {"network": {"fetchAllowlist": ["https://cache.nixos.org"]}}
        with self.assertRaises(BuilderError) as raised:
            validate_fetch_policy({"fetchNetwork": "host"}, plan, "fetch")
        self.assertEqual(raised.exception.code, "ENVIRONMENT_NETWORK_DENIED")
        with self.assertRaises(BuilderError):
            validate_fetch_policy(
                {"fetchNetwork": "factory-egress-internal"},
                plan,
                "fetch",
            )
        with self.assertRaises(BuilderError):
            validate_fetch_policy(
                {
                    "fetchNetwork": "factory-egress-internal",
                    "fetchProxy": "http://proxy:18080",
                    "fetchPolicy": {"enforcedBy": "broker", "allowlist": ["https://other.invalid"]},
                },
                plan,
                "fetch",
            )
        validate_fetch_policy(
            {
                "fetchNetwork": "factory-egress-internal",
                "fetchProxy": "http://proxy:18080",
                "fetchPolicy": {"enforcedBy": "broker", "allowlist": ["https://cache.nixos.org"]},
            },
            plan,
            "fetch",
        )
        with self.assertRaises(BuilderError):
            validate_fetch_policy(
                {"fetchNetwork": "factory-egress-internal"},
                plan,
                "check",
            )


class NixEvaluationTests(unittest.TestCase):
    def setUp(self) -> None:
        self.root = Path(tempfile.mkdtemp())
        self.log = BuildLog(self.root / "resolve.log")

    def tearDown(self) -> None:
        self.log.close()

    def test_successful_evaluation_with_warnings_and_truncated_stderr_is_data(self) -> None:
        with mock.patch(
            "environment_builder.nix._run_bounded_capture",
            return_value=(
                0,
                b'[{"name":"bash"}]',
                b"evaluation warning: renamed package\n",
                False,
                True,
            ),
        ):
            self.assertEqual(
                nix_eval_json("expr", env={}, timeout=30, log=self.log),
                [{"name": "bash"}],
            )

    def test_failed_evaluation_reports_exit_and_error_not_the_warnings(self) -> None:
        with mock.patch(
            "environment_builder.nix._run_bounded_capture",
            return_value=(
                1,
                b"",
                b"evaluation warning: androidndk renamed\n"
                b"evaluation warning: CUDA is old\n"
                b"error: infinite recursion encountered\n",
                False,
                False,
            ),
        ):
            with self.assertRaises(BuilderError) as raised:
                nix_eval_json("expr", env={}, timeout=30, log=self.log)
        self.assertEqual(raised.exception.code, "ENVIRONMENT_PIN_MISSING")
        self.assertIn("exited 1", raised.exception.message)
        self.assertIn("error: infinite recursion encountered", raised.exception.message)
        self.assertNotIn("androidndk", raised.exception.message)

    def test_failed_evaluation_without_an_error_line_does_not_blame_warnings(self) -> None:
        with mock.patch(
            "environment_builder.nix._run_bounded_capture",
            return_value=(
                1,
                b"",
                b"evaluation warning: only a warning\n",
                False,
                False,
            ),
        ):
            with self.assertRaises(BuilderError) as raised:
                nix_eval_json("expr", env={}, timeout=30, log=self.log)
        self.assertIn("exited 1", raised.exception.message)
        self.assertIn("no diagnostic", raised.exception.message)
        self.assertNotIn("only a warning", raised.exception.message)

    def test_invalid_json_is_still_rejected_after_warnings(self) -> None:
        with mock.patch(
            "environment_builder.nix._run_bounded_capture",
            return_value=(0, b"not json", b"evaluation warning: renamed\n", False, False),
        ):
            with self.assertRaises(BuilderError) as raised:
                nix_eval_json("expr", env={}, timeout=30, log=self.log)
        self.assertIn("invalid JSON", raised.exception.message)

    def test_warning_body_with_a_fake_error_does_not_replace_the_real_cause(self) -> None:
        with mock.patch(
            "environment_builder.nix._run_bounded_capture",
            return_value=(
                1,
                b"",
                b"evaluation warning: deprecated alias\n"
                b"  error: FAKE-CAUSE\n"
                b"error: REAL-CAUSE\n",
                False,
                False,
            ),
        ):
            with self.assertRaises(BuilderError) as raised:
                nix_eval_json("expr", env={}, timeout=30, log=self.log)
        self.assertIn("REAL-CAUSE", raised.exception.message)
        self.assertNotIn("FAKE-CAUSE", raised.exception.message)

    def test_payload_less_error_uses_the_detail_line_after_it(self) -> None:
        with mock.patch(
            "environment_builder.nix._run_bounded_capture",
            return_value=(1, b"", b"error:\n  real detail line\n", False, False),
        ):
            with self.assertRaises(BuilderError) as raised:
                nix_eval_json("expr", env={}, timeout=30, log=self.log)
        self.assertIn("real detail line", raised.exception.message)
        self.assertTrue(raised.exception.message.endswith("real detail line"))

    def test_indented_error_inside_a_warning_never_becomes_the_cause(self) -> None:
        diagnostics = (
            b"warning: you don't have Internet access; disabling some network-dependent features\n"
            b"evaluation warning: renamed package\n"
            b"                      error: FAKE-WARNING-CAUSE\n"
            b"                    rest\n"
            b"error:\n"
            b"       ... while calling the 'warn' builtin\n"
            b"       ... while calling the 'throw' builtin\n"
            b"       error:\n"
        )
        with mock.patch(
            "environment_builder.nix._run_bounded_capture",
            return_value=(1, b"", diagnostics, False, False),
        ):
            with self.assertRaises(BuilderError) as raised:
                nix_eval_json("expr", env={}, timeout=30, log=self.log)
        self.assertEqual(raised.exception.code, "ENVIRONMENT_PIN_MISSING")
        self.assertNotIn("FAKE-WARNING-CAUSE", raised.exception.message)
        self.assertIn("while calling the 'warn' builtin", raised.exception.message)

    def test_real_payload_inside_the_error_block_still_wins(self) -> None:
        diagnostics = (
            b"evaluation warning: renamed\n"
            b"                      error: FAKE-WARNING-CAUSE\n"
            b"error:\n"
            b"       context\n"
            b"       error: REAL-INDENTED-CAUSE\n"
        )
        with mock.patch(
            "environment_builder.nix._run_bounded_capture",
            return_value=(1, b"", diagnostics, False, False),
        ):
            with self.assertRaises(BuilderError) as raised:
                nix_eval_json("expr", env={}, timeout=30, log=self.log)
        self.assertIn("REAL-INDENTED-CAUSE", raised.exception.message)
        self.assertNotIn("FAKE-WARNING-CAUSE", raised.exception.message)

    def test_direct_block_separation_matches_the_reviewer_edge_case(self) -> None:
        self.assertEqual(
            nix_module._primary_failure_reason(
                "evaluation warning: renamed\n"
                "  error: FAKE-WARNING-CAUSE\n"
                "rest\n"
                "error:\n"
            ),
            "error:",
        )
        self.assertEqual(
            nix_module._primary_failure_reason(
                "evaluation warning: renamed\n"
                "  error: FAKE-WARNING-CAUSE\n"
                "rest\n"
                "error: REAL-CAUSE\n"
            ),
            "error: REAL-CAUSE",
        )

    def test_generic_warning_prefix_is_not_the_primary_cause(self) -> None:
        with mock.patch(
            "environment_builder.nix._run_bounded_capture",
            return_value=(
                1,
                b"",
                b"warning: you don't have Internet access\n"
                b"error: the real cause\n",
                False,
                False,
            ),
        ):
            with self.assertRaises(BuilderError) as raised:
                nix_eval_json("expr", env={}, timeout=30, log=self.log)
        self.assertIn("error: the real cause", raised.exception.message)
        self.assertNotIn("Internet access", raised.exception.message)

    def test_signal_termination_is_a_resource_failure_only_with_cgroup_oom_evidence(self) -> None:
        with (
            mock.patch(
                "environment_builder.nix._read_cgroup_oom_kills",
                side_effect=[0, 1],
            ),
            mock.patch(
                "environment_builder.nix._run_bounded_capture",
                return_value=(-9, b"", b"", False, False),
            ),
        ):
            with self.assertRaises(BuilderError) as raised:
                nix_eval_json(
                    "expr",
                    env={},
                    timeout=30,
                    log=self.log,
                    failure_code="ENVIRONMENT_LICENSE_UNKNOWN",
                )
        self.assertEqual(raised.exception.code, "ENVIRONMENT_RESOURCE_LIMIT")
        self.assertIn("SIGKILL", raised.exception.message)
        self.assertIn("cgroup oom_kill", raised.exception.message)
        self.assertNotIn("unknown license", raised.exception.message)

    def test_signal_termination_with_partial_diagnostic_keeps_signal_primary(self) -> None:
        with (
            mock.patch(
                "environment_builder.nix._read_cgroup_oom_kills",
                side_effect=[0, 1],
            ),
            mock.patch(
                "environment_builder.nix._run_bounded_capture",
                return_value=(-9, b"", b"error: partial cause\n", False, False),
            ),
        ):
            with self.assertRaises(BuilderError) as raised:
                nix_eval_json(
                    "expr",
                    env={},
                    timeout=30,
                    log=self.log,
                    failure_code="ENVIRONMENT_LICENSE_UNKNOWN",
                )
        self.assertEqual(raised.exception.code, "ENVIRONMENT_RESOURCE_LIMIT")
        self.assertIn("SIGKILL", raised.exception.message)
        self.assertIn("partial cause", raised.exception.message)

    def test_sigkill_without_cgroup_oom_is_build_failure(self) -> None:
        with (
            mock.patch(
                "environment_builder.nix._read_cgroup_oom_kills",
                side_effect=[3, 3],
            ),
            mock.patch(
                "environment_builder.nix._run_bounded_capture",
                return_value=(-9, b"", b"", False, False),
            ),
        ):
            with self.assertRaises(BuilderError) as raised:
                nix_eval_json(
                    "expr",
                    env={},
                    timeout=30,
                    log=self.log,
                    failure_code="ENVIRONMENT_LICENSE_UNKNOWN",
                )
        self.assertEqual(raised.exception.code, "ENVIRONMENT_BUILD_FAILED")
        self.assertIn("SIGKILL", raised.exception.message)
        self.assertIn("without OOM evidence", raised.exception.message)
        self.assertNotIn("RESOURCE_LIMIT", raised.exception.message)

    def test_sigterm_sigsegv_sigabrt_and_unknown_signal_are_not_resource_limits(self) -> None:
        for signal_number, signal_name in (
            (15, "SIGTERM"),
            (11, "SIGSEGV"),
            (6, "SIGABRT"),
            (44, "signal 44"),
        ):
            with self.subTest(signal_number=signal_number):
                with (
                    mock.patch(
                        "environment_builder.nix._read_cgroup_oom_kills",
                        side_effect=[0, 0],
                    ),
                    mock.patch(
                        "environment_builder.nix._run_bounded_capture",
                        return_value=(-signal_number, b"", b"", False, False),
                    ),
                ):
                    with self.assertRaises(BuilderError) as raised:
                        nix_eval_json(
                            "expr",
                            env={},
                            timeout=30,
                            log=self.log,
                            failure_code="ENVIRONMENT_LICENSE_UNKNOWN",
                        )
                self.assertEqual(
                    raised.exception.code, "ENVIRONMENT_BUILD_FAILED"
                )
                self.assertIn(signal_name, raised.exception.message)
                self.assertNotIn("cgroup oom_kill", raised.exception.message)

    def test_truncated_stdout_rejects_a_valid_json_prefix(self) -> None:
        with mock.patch(
            "environment_builder.nix._run_bounded_capture",
            return_value=(0, b'[{"name":"bash"}]', b"", True, False),
        ):
            with self.assertRaises(BuilderError) as raised:
                nix_eval_json("expr", env={}, timeout=30, log=self.log)
        self.assertEqual(raised.exception.code, "ENVIRONMENT_PIN_MISSING")
        self.assertIn("exceeds its bound", raised.exception.message)

    def test_bounded_reader_keeps_head_only_for_data_and_flags_truncation(self) -> None:
        returncode, stdout, stderr, stdout_truncated, stderr_truncated = (
            nix_module._run_bounded_capture(
                ["sh", "-c", "printf '[]'; head -c 64 /dev/zero"],
                timeout=30,
                env=dict(os.environ),
                failure_code="ENVIRONMENT_BUILD_FAILED",
                stdout_limit=2,
                stderr_limit=64,
            )
        )
        self.assertEqual(returncode, 0)
        self.assertEqual(stdout, b"[]")
        self.assertTrue(stdout_truncated)
        self.assertEqual(stderr, b"")
        self.assertFalse(stderr_truncated)

    def test_bounded_reader_keeps_stderr_head_and_tail_with_a_marker(self) -> None:
        returncode, _stdout, stderr, _stdout_truncated, stderr_truncated = (
            nix_module._run_bounded_capture(
                [
                    "sh",
                    "-c",
                    "head -c 512 /dev/zero | tr '\\0' 'w' >&2; "
                    "printf '\\nerror: REAL-CAUSE\\n' >&2",
                ],
                timeout=30,
                env=dict(os.environ),
                failure_code="ENVIRONMENT_BUILD_FAILED",
                stdout_limit=16,
                stderr_limit=256,
            )
        )
        self.assertEqual(returncode, 0)
        self.assertTrue(stderr_truncated)
        self.assertIn(b"error: REAL-CAUSE", stderr)
        self.assertIn(b"stderr truncated", stderr)

    @unittest.skipUnless(shutil.which("nix"), "nix is not installed")
    def test_real_noisy_stderr_keeps_the_trailing_error_in_message_and_log(self) -> None:
        expression = """
let
  total = 4000;
  warn = i:
    builtins.warn
      ("renamed package number " + toString i + " for the diagnostics probe")
      i;
in builtins.deepSeq (builtins.genList warn total) (throw "REAL-CAUSE-R1")
"""
        with self.assertRaises(BuilderError) as raised:
            nix_eval_json(expression, env=dict(os.environ), timeout=120, log=self.log)
        self.assertEqual(raised.exception.code, "ENVIRONMENT_PIN_MISSING")
        self.assertIn("exited 1", raised.exception.message)
        self.assertIn("REAL-CAUSE-R1", raised.exception.message)
        self.assertNotIn("evaluation warning", raised.exception.message)
        self.assertLessEqual(len(raised.exception.message), 1_000)
        self.assertIn("REAL-CAUSE-R1", self.log.diagnostic)
        self.log.close()
        log_text = self.log.path.read_text(encoding="utf-8")
        self.assertIn("REAL-CAUSE-R1", log_text)
        self.assertIn("stderr truncated", log_text)

    def test_closure_expression_includes_nested_python_package_sets(self) -> None:
        expression = cli._closure_metadata_expression(
            "github:NixOS/nixpkgs/" + "a" * 40,
            ["/nix/store/" + "b" * 32 + "-python3.12-typing-inspection-0.4.0"],
        )
        self.assertIn("python312Packages", expression)
        self.assertIn("builtins.attrNames set", expression)
        self.assertIn("python3.12-typing-inspection-0.4.0", expression)


@unittest.skipUnless(shutil.which("nix"), "nix is not installed")
class ClosureExpressionNixTests(unittest.TestCase):
    """Evaluate the real matching body against synthetic attrsets.

    The synthetic set includes a throwing ``python311Packages`` value: the
    builder must skip an unevaluable optional set instead of aborting metadata
    for every environment. It also covers nested-only resolution, same-name
    rejection, non-default outputs and compound licences.
    """

    def setUp(self) -> None:
        self.home = tempfile.mkdtemp()

    def tearDown(self) -> None:
        shutil.rmtree(self.home, ignore_errors=True)

    @staticmethod
    def _store_paths() -> dict[str, str]:
        return {
            "nested": "/nix/store/" + "a" * 32 + "-nested-only-2.0",
            "dup_nested": "/nix/store/" + "b" * 32 + "-dup-nested-1.0",
            "dup_top": "/nix/store/" + "c" * 32 + "-dup-top-1.0",
            "multi_lib": "/nix/store/" + "d" * 32 + "-multi-3.0-lib",
            "multi_out": "/nix/store/" + "e" * 32 + "-multi-3.0",
            "top": "/nix/store/" + "f" * 32 + "-top-1.0",
        }

    @staticmethod
    def _synthetic_pkgs(paths: dict[str, str]) -> str:
        return f"""
{{
  top = {{
    outPath = "{paths['top']}";
    pname = "top";
    version = "1.0";
    meta.license = [ {{ spdxId = "MIT"; free = true; }} ];
  }};
  dup = {{
    outPath = "{paths['dup_top']}";
    pname = "dup";
    version = "1.0";
    meta.license = {{ spdxId = "MIT"; free = true; }};
  }};
  multi = {{
    outPath = "{paths['multi_out']}";
    pname = "multi";
    version = "3.0";
    outputs = [ "out" "lib" ];
    out = {{ outPath = "{paths['multi_out']}"; }};
    lib = {{ outPath = "{paths['multi_lib']}"; }};
    meta.license = [
      {{ spdxId = "MIT"; free = true; }}
      {{ spdxId = "Apache-2.0"; free = true; }}
    ];
  }};
  python312Packages = {{
    nestedOnly = {{
      outPath = "{paths['nested']}";
      pname = "nested-only";
      version = "2.0";
      meta.license = {{ spdxId = "BSD-3-Clause"; free = true; }};
    }};
    dup = {{
      outPath = "{paths['dup_nested']}";
      pname = "dup";
      version = "1.0";
      meta.license = {{ spdxId = "MIT"; free = true; }};
    }};
  }};
  python311Packages = throw "python311 is end of life";
  nodePackages = {{ }};
}}
"""

    def _evaluate(
        self,
        closure_paths: list[str],
        *,
        names: list[str] | None = None,
        package_sets: list[str] | None = None,
    ) -> list[dict[str, object]]:
        paths = self._store_paths()
        expression = (
            "let\n  pkgs = "
            + self._synthetic_pkgs(paths)
            + ";\n"
            + cli._closure_metadata_body(
                closure_paths, names=names, package_sets=package_sets
            )
        )
        result = subprocess.run(
            [
                "nix",
                "eval",
                "--json",
                "--extra-experimental-features",
                "nix-command flakes",
                "--expr",
                expression,
            ],
            capture_output=True,
            text=True,
            check=False,
            env={"PATH": os.environ.get("PATH", ""), "HOME": self.home},
        )
        self.assertEqual(result.returncode, 0, result.stderr[-4_000:])
        return json.loads(result.stdout)

    def test_nested_only_package_resolves_and_throwing_set_is_skipped(self) -> None:
        paths = self._store_paths()
        entries = self._evaluate([paths["nested"]])
        self.assertEqual([entry["path"] for entry in entries], [paths["nested"]])
        self.assertEqual(entries[0]["name"], "nested-only")
        self.assertEqual(entries[0]["license"], "BSD-3-Clause")

    def test_same_name_top_level_attribute_does_not_alias_the_nested_path(self) -> None:
        paths = self._store_paths()
        entries = self._evaluate([paths["dup_nested"]])
        self.assertEqual([entry["path"] for entry in entries], [paths["dup_nested"]])
        self.assertNotIn(paths["dup_top"], [entry["path"] for entry in entries])

    def test_non_default_output_resolves_against_the_parent_package(self) -> None:
        paths = self._store_paths()
        entries = self._evaluate([paths["multi_lib"]])
        self.assertEqual(len(entries), 1)
        self.assertEqual(entries[0]["path"], paths["multi_out"])
        self.assertIn(paths["multi_lib"], entries[0]["outputPaths"])
        self.assertEqual(entries[0]["license"], "MIT AND Apache-2.0")
        self.assertFalse(entries[0]["unfree"])

    def test_scoped_top_level_batch_resolves_only_that_batch(self) -> None:
        paths = self._store_paths()
        entries = self._evaluate(
            [paths["top"], paths["nested"]], names=["top"], package_sets=[]
        )
        self.assertEqual([entry["path"] for entry in entries], [paths["top"]])

    def test_scoped_package_set_resolves_the_nested_path(self) -> None:
        paths = self._store_paths()
        entries = self._evaluate(
            [paths["nested"]], names=[], package_sets=["python312Packages"]
        )
        self.assertEqual([entry["path"] for entry in entries], [paths["nested"]])


class ReceiptTests(unittest.TestCase):
    def test_receipt_binds_the_exact_spec_and_sandbox(self) -> None:
        receipt = build_receipt(
            spec=spec(),
            status="SUCCEEDED",
            store_path="/nix/store/" + "a" * 32 + "-devenv-shell-env",
            output_sha256="3" * 64,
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
        )
        self.assertEqual(receipt["specSha256"], SHA)
        self.assertEqual(receipt["builderPolicyRevision"], BUILDER_POLICY_REVISION)
        self.assertEqual(receipt["status"], "SUCCEEDED")
        self.assertTrue(receipt["sandboxAttestation"]["sandbox"])
        self.assertFalse(receipt["sandboxAttestation"]["impure"])
        self.assertEqual(len(receipt["outputSha256"]), 64)

    def test_cgroup_limits_must_not_exceed_plan(self) -> None:
        resources = {"cpu": 2, "memoryMiB": 4096, "pids": 512}
        self.assertTrue(
            limits_within_plan(
                cpu_quota=200_000,
                cpu_period=100_000,
                memory_limit=4096 * 1024 * 1024,
                pids_limit=512,
                resources=resources,
            )
        )
        self.assertFalse(
            limits_within_plan(
                cpu_quota=800_000,
                cpu_period=100_000,
                memory_limit=4096 * 1024 * 1024,
                pids_limit=512,
                resources=resources,
            )
        )
        self.assertFalse(
            limits_within_plan(
                cpu_quota=200_000,
                cpu_period=100_000,
                memory_limit=4097 * 1024 * 1024,
                pids_limit=512,
                resources=resources,
            )
        )
        self.assertFalse(
            limits_within_plan(
                cpu_quota=200_000,
                cpu_period=100_000,
                memory_limit=4096 * 1024 * 1024,
                pids_limit=513,
                resources=resources,
            )
        )

    def test_failed_receipt_carries_a_typed_blocker(self) -> None:
        receipt = build_receipt(
            spec=spec(),
            status="FAILED",
            store_path="",
            output_sha256="",
            log_ref="build.log",
            attestation={},
            blockers=[{"code": "ENVIRONMENT_NETWORK_DENIED", "message": "offline miss"}],
            duration_ms=1,
        )
        self.assertEqual(receipt["blockers"][0]["code"], "ENVIRONMENT_NETWORK_DENIED")
        self.assertEqual(receipt["outputSha256"], "")


class SbomTests(unittest.TestCase):
    def test_sbom_is_deterministic_and_marks_transitive_entries(self) -> None:
        plan = {
            "packages": [{"name": "nodejs", "version": "22.20.0", "license": "MIT", "source": "nixpkgs"}],
            "browsers": [{"name": "chromium", "version": "1.64.1", "source": "playwright-driver"}],
            "licenseInventory": license_inventory(
                [
                    {"name": "nodejs", "version": "22.20.0", "license": "MIT", "source": "nixpkgs"},
                    {"name": "chromium", "version": "1.64.1", "license": "Apache-2.0", "source": "nixpkgs"},
                ]
            ),
        }
        manifest = [
            {"path": "/nix/store/" + "a" * 32 + "-glibc-2.39", "narHash": "sha256-x", "narSize": 1}
        ]
        first = build_sbom(spec=spec(), plan=plan, manifest=manifest, nix_version="2.28.3", devenv_version="1.11.2")
        second = build_sbom(spec=spec(), plan=plan, manifest=manifest, nix_version="2.28.3", devenv_version="1.11.2")
        self.assertEqual(first, second)
        transitive = [component for component in first["components"] if component["name"] == "glibc"]
        self.assertEqual(transitive[0]["scope"], "excluded")
        self.assertEqual(transitive[0]["licenses"], [])
        selected = [component for component in first["components"] if component["name"] == "nodejs"]
        self.assertEqual(selected[0]["licenses"][0]["license"]["id"], "MIT")
        refs = [component["bom-ref"] for component in first["components"]]
        self.assertEqual(len(refs), len(set(refs)), "CycloneDX 1.5 requires unique bom-ref values")

    def test_bom_refs_avoid_natural_suffix_collisions(self) -> None:
        components = [
            {
                "name": "a",
                "version": "1",
                "scope": "required",
                "bom-ref": "pkg:a@1",
                "properties": [{"name": "factory:source", "value": "nixpkgs"}],
            },
            {
                "name": "a",
                "version": "1",
                "scope": "required",
                "bom-ref": "pkg:a@1",
                "properties": [{"name": "factory:source", "value": "playwright-driver"}],
            },
            {
                "name": "a",
                "version": "1#2",
                "scope": "required",
                "bom-ref": "pkg:a@1#2",
                "properties": [{"name": "factory:source", "value": "nixpkgs"}],
            },
        ]
        _disambiguate_bom_refs(components)
        self.assertEqual(
            [component["bom-ref"] for component in components],
            ["pkg:a@1", "pkg:a@1#3", "pkg:a@1#2"],
        )

    def test_sbom_bom_refs_are_unique_across_roles_and_store_paths(self) -> None:
        plan = {
            "packages": [
                {"name": "nodejs", "version": "22.20.0", "license": "MIT", "source": "nixpkgs"},
                {"name": "chromium", "version": "1.64.1", "license": "Apache-2.0", "source": "nixpkgs"},
            ],
            "browsers": [
                {"name": "chromium", "version": "1.64.1", "license": "Apache-2.0", "source": "playwright-driver"},
            ],
            "licenseInventory": license_inventory(
                [
                    {"name": "nodejs", "version": "22.20.0", "license": "MIT", "source": "nixpkgs"},
                    {"name": "chromium", "version": "1.64.1", "license": "Apache-2.0", "source": "nixpkgs"},
                ]
            ),
        }
        manifest = [
            {"path": "/nix/store/" + "a" * 32 + "-nodejs-22.20.0", "narHash": "sha256-x", "narSize": 1},
            {"path": "/nix/store/" + "b" * 32 + "-file-5.45", "narHash": "sha256-y", "narSize": 1},
            {"path": "/nix/store/" + "c" * 32 + "-file-5.45", "narHash": "sha256-z", "narSize": 1},
        ]
        document = build_sbom(
            spec=spec(), plan=plan, manifest=manifest, nix_version="2.28.3", devenv_version="1.11.2"
        )
        components = document["components"]
        refs = [component["bom-ref"] for component in components]
        self.assertEqual(len(refs), len(set(refs)), "CycloneDX 1.5 requires unique bom-ref values")
        by_role = {
            (component["name"], component["scope"], component["properties"][1]["value"]): component[
                "bom-ref"
            ]
            for component in components
        }
        self.assertEqual(by_role[("nodejs", "required", "nixpkgs")], "pkg:nodejs@22.20.0")
        self.assertEqual(
            by_role[("nodejs", "excluded", "")], "pkg:nodejs@22.20.0#excluded"
        )
        chromium_refs = {
            component["properties"][1]["value"]: component["bom-ref"]
            for component in components
            if component["name"] == "chromium"
        }
        self.assertEqual(chromium_refs["nixpkgs"], "pkg:chromium@1.64.1")
        self.assertEqual(chromium_refs["playwright-driver"], "pkg:chromium@1.64.1#2")
        self.assertEqual(
            sorted(
                component["bom-ref"] for component in components if component["name"] == "file"
            ),
            ["pkg:file@5.45#excluded", "pkg:file@5.45#excluded-2"],
        )

    def test_sbom_uses_the_observed_exact_version_and_records_the_constraint(
        self,
    ) -> None:
        plan = {
            "packages": [
                {
                    "name": "nodejs",
                    "attr": "nodejs_22",
                    "version": "22",
                    "license": "MIT",
                    "source": "nixpkgs",
                }
            ],
            "licenseInventory": license_inventory(
                [
                    {
                        "name": "nodejs",
                        "version": "22",
                        "license": "MIT",
                        "source": "nixpkgs",
                    }
                ]
            ),
        }
        observed = [
            {
                "name": "nodejs",
                "attr": "nodejs_22",
                "storePath": "/nix/store/" + "a" * 32 + "-nodejs-22.20.0",
                "version": "22.20.0",
                "versionConstraint": "22",
                "license": "MIT",
                "unfree": False,
            }
        ]
        sbom = build_sbom(
            spec=spec(),
            plan=plan,
            manifest=[],
            packages=observed,
            nix_version="2.28.3",
            devenv_version="1.11.2",
        )
        selected = [
            component for component in sbom["components"] if component["name"] == "nodejs"
        ]
        self.assertEqual(selected[0]["version"], "22.20.0")
        self.assertIn(
            {"name": "factory:version-constraint", "value": "22"},
            selected[0]["properties"],
        )

    def test_sbom_binding_requires_core_entry_hash(self) -> None:
        plan = {"licenseInventory": license_inventory([])}
        expected = core_entries_sha256(plan["licenseInventory"]["entries"])
        frozen = dict(spec())
        frozen["sbomSha256"] = expected
        plan["licenseInventory"]["sbomSha256"] = expected
        self.assertEqual(validate_sbom_binding(frozen, plan), expected)
        frozen["sbomSha256"] = "0" * 64
        with self.assertRaises(BuilderError) as raised:
            validate_sbom_binding(frozen, plan)
        self.assertEqual(raised.exception.code, "ENVIRONMENT_HASH_MISMATCH")

    def test_closure_manifest_hash_is_not_the_environment_digest(self) -> None:
        manifest = [{"path": "/nix/store/" + "a" * 32 + "-x", "narHash": "sha256-x", "narSize": 1}]
        value = closure_manifest_sha256(manifest)
        self.assertEqual(len(value), 64)
        self.assertEqual(value, closure_manifest_sha256(manifest))
        self.assertNotEqual(value, "194a9ca32c4006d453e46828512f87678f9310d2750a4903335a5367592cbf69")

    def test_inventory_copy_keeps_the_core_shape(self) -> None:
        plan = {"licenseInventory": license_inventory([])}
        copied = license_inventory_copy(plan)
        self.assertEqual(
            set(copied),
            {
                "schemaVersion",
                "policyRevision",
                "catalogSha256",
                "profileSha256",
                "allowUnfree",
                "entries",
                "overrides",
                "blockers",
                "inventorySha256",
                "sbomSha256",
            },
        )

    def test_inventory_copy_preserves_the_policy_hashes(self) -> None:
        plan = {"licenseInventory": license_inventory([])}
        copied = license_inventory_copy(plan)
        self.assertEqual(copied["catalogSha256"], _CATALOG_SHA)
        self.assertEqual(copied["profileSha256"], _PROFILE_SHA)
        broken = {"licenseInventory": dict(plan["licenseInventory"])}
        broken["licenseInventory"].pop("profileSha256")
        with self.assertRaises(ValueError):
            license_inventory_copy(broken)


class AttestationTests(unittest.TestCase):
    VOLUME = "/var/lib/containers/storage/volumes/factory-env-test/_data"

    @staticmethod
    def mount(
        source: str,
        target: str,
        fstype: str = "ext4",
        root: str = "",
        mount_id: int = 100,
        parent_id: int = 1,
    ) -> dict[str, int | str]:
        return {
            "mount_id": mount_id,
            "parent_id": parent_id,
            "root": root,
            "source": source,
            "mount_point": target,
            "fstype": fstype,
        }

    @staticmethod
    def nested_engine_root() -> str:
        return (
            "/@home/dev/.local/share/containers/storage/volumes/engine/_data"
            "/storage/"
        )

    def test_expected_volume_source_is_authorized_at_each_target(self) -> None:
        for target in ("/inputs/workspace", "/cache", "/nix"):
            self.assertTrue(
                _mounts_authorized([self.mount(self.VOLUME, target)]), target
            )

    def test_safe_root_and_system_sources_are_authorized(self) -> None:
        mounts = [
            self.mount("overlay", "/", "overlay"),
            self.mount("proc", "/proc", "proc"),
            self.mount("sysfs", "/sys", "sysfs"),
            self.mount("cgroup2", "/sys/fs/cgroup", "cgroup2"),
            self.mount("devtmpfs", "/dev", "devtmpfs"),
            self.mount("devpts", "/dev/pts", "devpts"),
            self.mount("shm", "/dev/shm", "tmpfs"),
            self.mount("mqueue", "/dev/mqueue", "mqueue"),
            self.mount("tmpfs", "/run", "tmpfs"),
            self.mount("tmpfs", "/tmp", "tmpfs"),
            self.mount("tmpfs", "/home/factory", "tmpfs"),
            self.mount(
                "/var/lib/containers/storage/overlay-containers/abc/userdata/hosts",
                "/etc/hosts",
                "ext4",
            ),
            self.mount(
                "/var/lib/containers/storage/overlay-containers/abc/userdata/hostname",
                "/etc/hostname",
                "ext4",
            ),
            self.mount(
                "/var/lib/containers/storage/overlay-containers/abc/userdata/resolv.conf",
                "/etc/resolv.conf",
                "ext4",
            ),
        ]
        self.assertTrue(_mounts_authorized(mounts))
        self.assertTrue(_mount_attestation(mounts, True))

    def test_container_runtime_file_source_must_match_target(self) -> None:
        prefix = "/var/lib/containers/storage/overlay-containers/abc/userdata"
        self.assertFalse(
            _mounts_authorized([self.mount(f"{prefix}/config.json", "/etc/hosts")])
        )
        self.assertFalse(
            _mounts_authorized([self.mount(f"{prefix}/hostname", "/etc/hosts")])
        )
        self.assertFalse(
            _mounts_authorized([self.mount("/etc/hosts", "/etc/hosts", "ext4")])
        )

    def test_container_runtime_file_source_traversal_is_rejected(self) -> None:
        traversal = (
            "/var/lib/containers/storage/overlay-containers/"
            "../../../../../root/userdata/hosts"
        )
        self.assertFalse(
            _mounts_authorized([self.mount(traversal, "/etc/hosts")])
        )
        self.assertFalse(
            _mounts_authorized(
                [
                    self.mount(
                        "/var/lib/containers/storage/overlay-containers/abc/../userdata/hosts",
                        "/etc/hosts",
                    )
                ]
            )
        )

    def nested_mounts(self, *extra: dict[str, int | str]) -> list[dict[str, int | str]]:
        engine = self.nested_engine_root()
        root = self.mount(
            "/dev/nvme0n1p2", "/", "btrfs", f"{engine}vfs/dir/abc123",
            mount_id=2145, parent_id=2100,
        )
        return [root, *extra]

    def test_nested_vfs_named_volume_root_is_authorized(self) -> None:
        engine = self.nested_engine_root()
        root = f"{engine}volumes/factory-env-test/_data"
        for target in ("/inputs/workspace", "/cache", "/nix"):
            self.assertTrue(
                _mounts_authorized(
                    self.nested_mounts(
                        self.mount(
                            "/dev/nvme0n1p2", target, "btrfs", root,
                            mount_id=2002, parent_id=2145,
                        )
                    )
                ),
                target,
            )
        self.assertFalse(
            _mounts_authorized(
                self.nested_mounts(
                    self.mount(
                        "/dev/nvme0n1p2", "/cache", "btrfs",
                        f"{engine}volumes/../root/_data",
                        mount_id=2002, parent_id=2145,
                    )
                )
            )
        )
        self.assertFalse(
            _mounts_authorized(
                self.nested_mounts(
                    self.mount(
                        "/dev/nvme0n1p2", "/cache", "btrfs", root,
                        mount_id=2002, parent_id=9999,
                    )
                )
            )
        )
        self.assertFalse(
            _mounts_authorized(
                self.nested_mounts(
                    self.mount(
                        "/tmp/factory-cache", "/cache", "btrfs", root,
                        mount_id=2002, parent_id=2145,
                    )
                )
            )
        )

    def test_shaped_host_binds_are_rejected(self) -> None:
        # A host directory that merely looks like a nested volume root is not
        # tied to the observed engine storage prefix and parent root mount.
        shaped_volume = "/host/export/storage/volumes/attacker/_data"
        self.assertFalse(
            _mounts_authorized(
                [self.mount("/dev/hostdisk", "/cache", "btrfs", shaped_volume)]
            )
        )
        shaped_root = "/host/export/storage/vfs/unrelated"
        self.assertFalse(
            _mounts_authorized(
                [self.mount("/dev/hostdisk", "/", "btrfs", shaped_root)]
            )
        )
        # A valid root mount does not authorize a volume outside its storage
        # prefix or a runtime file with an extra host prefix.
        self.assertFalse(
            _mounts_authorized(
                self.nested_mounts(
                    self.mount(
                        "/dev/hostdisk", "/cache", "btrfs", shaped_volume,
                        mount_id=2002, parent_id=2145,
                    )
                )
            )
        )
        self.assertFalse(
            _mounts_authorized(
                self.nested_mounts(
                    self.mount(
                        "tmpfs", "/etc/hosts", "tmpfs",
                        "/host/containers/storage/vfs-containers/abc/userdata/hosts",
                        mount_id=2084, parent_id=2145,
                    )
                )
            )
        )

    def test_nested_vfs_runtime_file_root_is_authorized(self) -> None:
        for target, name in (
            ("/etc/hosts", "hosts"),
            ("/etc/hostname", "hostname"),
            ("/etc/resolv.conf", "resolv.conf"),
        ):
            root = f"/containers/storage/vfs-containers/abc123/userdata/{name}"
            self.assertTrue(
                _mounts_authorized(
                    self.nested_mounts(
                        self.mount(
                            "tmpfs", target, "tmpfs", root,
                            mount_id=2084, parent_id=2145,
                        )
                    )
                ),
                target,
            )
            self.assertFalse(
                _mounts_authorized(
                    self.nested_mounts(
                        self.mount(
                            "tmpfs", target, "tmpfs",
                            "/containers/storage/vfs-containers/abc123/userdata/config.json",
                            mount_id=2084, parent_id=2145,
                        )
                    )
                ),
                target,
            )
            self.assertFalse(
                _mounts_authorized(
                    self.nested_mounts(
                        self.mount(
                            "/tmp/hosts", target, "tmpfs", root,
                            mount_id=2084, parent_id=2145,
                        )
                    )
                ),
                target,
            )

    def test_nested_vfs_root_filesystem_is_authorized(self) -> None:
        engine = self.nested_engine_root()
        root = f"{engine}vfs/dir/abc123"
        self.assertTrue(
            _mounts_authorized(
                self.nested_mounts()
            )
        )
        self.assertFalse(
            _mounts_authorized(
                [self.mount("/tmp/root", "/", "btrfs", root)]
            )
        )
        self.assertFalse(
            _mounts_authorized(
                [self.mount("/dev/nvme0n1p2", "/", "btrfs", "/")]
            )
        )

    def test_missing_or_incomplete_mountinfo_is_not_attested(self) -> None:
        self.assertFalse(_mount_attestation([], False))
        self.assertFalse(_mount_attestation([], True))
        self.assertFalse(
            _mount_attestation([self.mount("overlay", "/", "overlay")], False)
        )

    def test_overlay_at_proc_is_rejected(self) -> None:
        self.assertFalse(
            _mounts_authorized([self.mount("overlay", "/proc", "overlay")])
        )
        self.assertFalse(
            _mounts_authorized([self.mount("overlay", "/proc/sys", "overlay")])
        )

    def test_forbidden_root_source_at_each_allowed_target_is_rejected(self) -> None:
        for target in ("/inputs/workspace", "/cache", "/nix"):
            self.assertFalse(_mounts_authorized([self.mount("/root", target)]), target)

    def test_forbidden_root_source_at_root_and_system_targets_is_rejected(self) -> None:
        for target, fstype in (
            ("/", "ext4"),
            ("/proc", "proc"),
            ("/sys", "sysfs"),
            ("/dev", "devtmpfs"),
            ("/run", "tmpfs"),
            ("/tmp", "tmpfs"),
            ("/home/factory", "tmpfs"),
        ):
            self.assertFalse(
                _mounts_authorized([self.mount("/root", target, fstype)]), target
            )

    def test_host_bind_at_an_allowed_target_is_rejected(self) -> None:
        for target in ("/inputs/workspace", "/cache", "/nix"):
            self.assertFalse(
                _mounts_authorized([self.mount("/tmp/factory-cache", target)]), target
            )
        self.assertFalse(_mounts_authorized([self.mount("/tmp/factory", "/", "ext4")]))
        self.assertFalse(
            _mounts_authorized([self.mount("/tmp/factory", "/proc", "proc")])
        )

    def test_path_traversal_volume_source_is_rejected(self) -> None:
        self.assertFalse(
            _mounts_authorized(
                [
                    self.mount(
                        "/var/lib/containers/storage/volumes/../root/_data",
                        "/cache",
                    )
                ]
            )
        )

    def test_named_volume_at_root_or_system_target_is_rejected(self) -> None:
        self.assertFalse(_mounts_authorized([self.mount(self.VOLUME, "/")]))
        self.assertFalse(_mounts_authorized([self.mount(self.VOLUME, "/proc", "proc")]))


class CheckExecutionTests(unittest.TestCase):
    class _Process:
        returncode = 101
        pid = 4242

        def __init__(self) -> None:
            self.stdout = io.BytesIO(b"compile failed\n")
            self.stderr = io.BytesIO(b"compiler error\n")

        def wait(self, timeout: int | None = None) -> int:
            return self.returncode

        def poll(self) -> int:
            return self.returncode

    def test_failed_check_preserves_exit_code_and_streams(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            workspace = root / "workspace"
            cache = root / "cache"
            workspace.mkdir()
            cache.mkdir()
            log = BuildLog(cache / "check.log")
            try:
                with (
                    mock.patch(
                        "environment_builder.nix._environment_command",
                        return_value=["false"],
                    ),
                    mock.patch(
                        "environment_builder.nix.subprocess.Popen",
                        return_value=self._Process(),
                    ),
                ):
                    code, stdout, stderr, stdout_truncated, stderr_truncated = run_check(
                        workspace,
                        cache,
                        workspace,
                        ["false"],
                        timeout=30,
                        resources={
                            "cpu": 2,
                            "memoryMiB": 4096,
                            "diskMiB": 10240,
                            "pids": 512,
                            "timeoutSecs": 1800,
                        },
                        log=log,
                        expect_exit=0,
                    )
            finally:
                log.close()
        self.assertEqual(code, 101)
        self.assertEqual(stdout, "compile failed\n")
        self.assertEqual(stderr, "compiler error\n")
        self.assertFalse(stdout_truncated)
        self.assertFalse(stderr_truncated)

    def test_check_runs_in_the_requested_working_directory(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            workspace = root / "workspace"
            subdir = workspace / "projects" / "node"
            cache = root / "cache"
            subdir.mkdir(parents=True)
            cache.mkdir()
            seen: dict[str, list[str]] = {}
            log = BuildLog(cache / "check.log")
            try:
                def fake_command(
                    _workspace: Path, argv: list[str], *, offline: bool
                ) -> list[str]:
                    self.assertTrue(offline)
                    seen["argv"] = argv
                    return ["true"]

                with (
                    mock.patch(
                        "environment_builder.nix._environment_command",
                        side_effect=fake_command,
                    ),
                    mock.patch(
                        "environment_builder.nix.subprocess.Popen",
                        return_value=self._Process(),
                    ),
                ):
                    run_check(
                        workspace,
                        cache,
                        subdir,
                        ["npm", "test"],
                        timeout=30,
                        resources={
                            "cpu": 2,
                            "memoryMiB": 4096,
                            "diskMiB": 10240,
                            "pids": 512,
                            "timeoutSecs": 1800,
                        },
                        log=log,
                        expect_exit=0,
                    )
            finally:
                log.close()
            self.assertEqual(
                seen["argv"], ["env", "-C", str(subdir), "npm", "test"]
            )

    def test_check_timeout_is_a_typed_builder_error(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            workspace = root / "workspace"
            cache = root / "cache"
            workspace.mkdir()
            cache.mkdir()
            log = BuildLog(cache / "check.log")
            try:
                process = self._Process()

                def timeout(*_args: object, **_kwargs: object) -> int:
                    raise subprocess.TimeoutExpired("npm", 1)

                process.wait = timeout  # type: ignore[method-assign]
                with (
                    mock.patch(
                        "environment_builder.nix._environment_command",
                        return_value=["npm", "test"],
                    ),
                    mock.patch(
                        "environment_builder.nix.subprocess.Popen",
                        return_value=process,
                    ),
                    mock.patch("environment_builder.nix._terminate_process"),
                ):
                    with self.assertRaises(BuilderError) as raised:
                        run_check(
                            workspace,
                            cache,
                            workspace,
                            ["npm", "test"],
                            timeout=30,
                            resources={
                                "cpu": 2,
                                "memoryMiB": 4096,
                                "diskMiB": 10240,
                                "pids": 512,
                                "timeoutSecs": 1800,
                            },
                            log=log,
                            expect_exit=0,
                        )
            finally:
                log.close()
            self.assertEqual(raised.exception.code, "ENVIRONMENT_BUILD_TIMEOUT")

    def test_offline_check_sets_the_npm_offline_cache(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            workspace = root / "workspace"
            cache = root / "cache"
            workspace.mkdir()
            cache.mkdir()
            resources = {
                "cpu": 2,
                "memoryMiB": 4096,
                "diskMiB": 10240,
                "pids": 512,
                "timeoutSecs": 1800,
            }
            offline = child_environment(
                workspace, cache, offline=True, resources=resources
            )
            self.assertEqual(offline["npm_config_offline"], "true")
            self.assertEqual(offline["npm_config_cache"], str(cache / "npm"))
            self.assertEqual(offline["HOME"], str(cache / "home"))
            self.assertIn("substituters =\n", offline["NIX_CONFIG"])
            online = child_environment(
                workspace, cache, offline=False, resources=resources
            )
            self.assertEqual(online["npm_config_offline"], "false")

    def test_check_stderr_tail_is_one_bounded_redacted_line(self) -> None:
        self.assertEqual(
            last_nonempty_line("first\n\n  final line  \n"), "final line"
        )
        self.assertEqual(last_nonempty_line(""), "")
        self.assertEqual(last_nonempty_line("x" * 4_000), "x" * 512)
        redacted = last_nonempty_line("token = abcdefghijklmnop")
        self.assertNotIn("abcdefghijklmnop", redacted)

    def test_check_uses_the_candidate_workspace_not_the_build_cache(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            candidate = root / "candidate"
            candidate.mkdir()
            (candidate / "changed.txt").write_text("candidate\n", encoding="utf-8")
            run = root / "run"
            build_workspace = run / "workspace"
            (build_workspace / ".devenv").mkdir(parents=True)
            (build_workspace / "stale.txt").write_text("build\n", encoding="utf-8")
            output = root / "output"
            output.mkdir()
            nix_store = root / "nix"
            nix_store.mkdir()
            digest = "sha256:" + "1" * 64
            spec = {
                "specSha256": SHA,
                "platform": "x86_64-linux",
                "builderImage": "localhost/builder:dev",
                "builderImageDigest": digest,
                "sbomSha256": SHA,
            }
            plan = {"network": {"fetchAllowlist": []}, "files": []}
            receipt = {
                "status": "SUCCEEDED",
                "specSha256": SHA,
                "platform": "x86_64-linux",
                "builderImage": "localhost/builder:dev",
                "builderImageDigest": digest,
                "sandboxAttestation": {
                    "nonRoot": True,
                    "noSecrets": True,
                    "noHostNetwork": True,
                    "noHostSocket": True,
                    "noHostMount": True,
                    "sandbox": True,
                    "impure": False,
                    "boundedResources": True,
                },
                "outputSha256": "5" * 64,
            }
            resources = {
                "cpu": 2,
                "memoryMiB": 4096,
                "diskMiB": 10240,
                "pids": 512,
                "timeoutSecs": 1800,
            }
            check = {
                "checkId": "candidate-visible",
                "description": "the check sees the candidate workspace",
                "argv": ["true"],
                "cwd": ".",
                "timeoutSecs": 30,
                "expectExit": 0,
            }
            request = {
                "spec": spec,
                "plan": plan,
                "receipt": receipt,
                "check": check,
                "runDir": str(output),
            }
            seen: dict[str, Path] = {}

            def fake_realize(workspace: Path, *_args: object, **_kwargs: object) -> str:
                seen["realize"] = workspace
                return "/nix/store/frozen-environment"

            def fake_run_check(
                workspace: Path,
                _cache: Path,
                _cwd: Path,
                _argv: list[str],
                **_kwargs: object,
            ) -> tuple[int, str, str, bool, bool]:
                seen["workspace"] = workspace
                self.assertEqual(
                    (workspace / "changed.txt").read_text(encoding="utf-8"),
                    "candidate\n",
                )
                self.assertFalse((workspace / "stale.txt").exists())
                return 0, "ok\n", "", False, False

            args = types.SimpleNamespace(
                request=str(root / "request.json"),
                workspace=str(candidate),
                output=str(output),
                check_id=None,
            )
            with (
                mock.patch.object(cli, "_load_request", return_value=request),
                mock.patch.object(
                    cli,
                    "_validate_request",
                    return_value=(spec, plan, [], resources, "2.28.3", "digest", SHA),
                ),
                mock.patch.object(
                    cli,
                    "realize_environment",
                    side_effect=fake_realize,
                ),
                mock.patch.object(cli, "closure_manifest", return_value=[]),
                mock.patch.object(
                    cli,
                    "environment_digest",
                    return_value=receipt["outputSha256"],
                ),
                mock.patch.object(cli, "run_check", side_effect=fake_run_check),
                mock.patch.dict(
                    os.environ,
                    {
                        "FACTORY_ENVIRONMENT_BUILDER_SHARED_STORE": "1",
                        "FACTORY_ENVIRONMENT_NIX_STORE": str(nix_store),
                    },
                ),
            ):
                self.assertEqual(cli.check(args), 0)

            self.assertEqual(seen["workspace"], output / "check-workspace")
            self.assertEqual(seen["realize"], output / "check-workspace")
            self.assertTrue((build_workspace / "stale.txt").exists())
            result = json.loads(
                (output / "check-result.json").read_text(encoding="utf-8")
            )
            self.assertEqual(result["status"], "PASSED")
            self.assertEqual(
                result["description"], "the check sees the candidate workspace"
            )
            self.assertEqual(result["stderrTail"], "")


class ApprovedHelperIdentityTests(unittest.TestCase):
    """Offline proof for the exact approved deriver-less helper catalog."""

    FIXTURE = HERE / "fixtures" / "deriverless-closure-inventory.json"

    @classmethod
    def setUpClass(cls) -> None:
        cls.inventory = json.loads(cls.FIXTURE.read_text(encoding="utf-8"))
        cls.pin = cls.inventory["identity"]["nixpkgsPin"]
        cls.deriverless = [
            entry for entry in cls.inventory["entries"] if entry.get("deriverLess")
        ]
        cls.all_paths = {entry["path"] for entry in cls.deriverless}
        cls.legacy = set(cls.inventory["allowedToday"])
        cls.new_paths = cls.all_paths - cls.legacy

    def _manifest(self) -> list[dict]:
        entries = self.inventory["entries"]
        references: dict[str, list[str]] = {entry["path"]: [] for entry in entries}
        for entry in entries:
            for referrer in entry.get("referrers") or []:
                if referrer in references:
                    references[referrer].append(entry["path"])
        return [
            {
                "path": entry["path"],
                "narHash": entry["narHash"],
                "narSize": entry["narSize"],
                "deriver": entry["deriver"],
                "references": references[entry["path"]],
            }
            for entry in entries
        ]

    @staticmethod
    def _regular(_path: str) -> bool:
        return True

    def test_catalog_is_exact_and_pin_scoped(self) -> None:
        identities = cli.APPROVED_HELPER_IDENTITIES[self.pin]
        self.assertEqual(len(identities), 14)
        self.assertEqual(len(self.new_paths), 12)
        self.assertEqual(set(identities), self.all_paths)
        for path, identity in identities.items():
            self.assertTrue(path.startswith("/nix/store/"))
            self.assertTrue(path.endswith(".sh"))
            self.assertTrue(identity["narHash"].startswith("sha256-"))
            self.assertEqual(len(identity["referrerSetSha256"]), 64)
            self.assertIsInstance(identity["legacy"], bool)

    def test_entire_exact_closure_is_approved_offline(self) -> None:
        manifest = self._manifest()
        self.assertEqual(len(manifest), 73)
        approved, rejected = cli._classify_deriverless_helpers(
            self.pin, manifest, is_regular_file=self._regular
        )
        self.assertEqual(rejected, [])
        self.assertEqual(set(approved), self.all_paths)
        self.assertEqual(len(approved), 14)
        self.assertEqual(len(set(approved) & self.new_paths), 12)

    def test_unknown_deriverless_helper_is_rejected(self) -> None:
        manifest = self._manifest()
        manifest.append(
            {
                "path": "/nix/store/" + "a" * 32 + "-evil.sh",
                "narHash": "sha256-" + "A" * 43 + "=",
                "narSize": 10,
                "deriver": "",
                "references": ["/nix/store/lfwfj17y9fpjb73nsj2m35rmkh587a0x-stdenv-linux"],
            }
        )
        approved, rejected = cli._classify_deriverless_helpers(
            self.pin, manifest, is_regular_file=self._regular
        )
        self.assertEqual(len(approved), 14)
        self.assertEqual([row["storePath"] for row in rejected], ["/nix/store/" + "a" * 32 + "-evil.sh"])

    def test_nar_hash_mismatch_is_rejected(self) -> None:
        manifest = self._manifest()
        target = next(entry for entry in manifest if entry["path"] in self.new_paths)
        target["narHash"] = "sha256-" + "B" * 43 + "="
        approved, rejected = cli._classify_deriverless_helpers(
            self.pin, manifest, is_regular_file=self._regular
        )
        self.assertEqual(len(approved), 13)
        self.assertEqual([row["storePath"] for row in rejected], [target["path"]])

    def test_referrer_set_mismatch_is_rejected(self) -> None:
        manifest = self._manifest()
        target = next(entry for entry in manifest if entry["path"] in self.new_paths)
        for entry in manifest:
            entry["references"] = [
                reference for reference in entry.get("references", []) if reference != target["path"]
            ]
        approved, rejected = cli._classify_deriverless_helpers(
            self.pin, manifest, is_regular_file=self._regular
        )
        self.assertEqual(len(approved), 13)
        self.assertEqual([row["storePath"] for row in rejected], [target["path"]])

    def test_non_regular_store_entry_is_rejected(self) -> None:
        manifest = self._manifest()
        approved, rejected = cli._classify_deriverless_helpers(
            self.pin, manifest, is_regular_file=lambda _path: False
        )
        self.assertEqual(set(approved), self.legacy)
        self.assertEqual(len(rejected), 12)
        self.assertEqual({row["storePath"] for row in rejected}, self.new_paths)

    def test_symlink_store_entry_is_rejected(self) -> None:
        manifest = self._manifest()
        with mock.patch("environment_builder.cli.os.path.islink", return_value=True):
            approved, rejected = cli._classify_deriverless_helpers(
                self.pin, manifest, is_regular_file=self._regular
            )
        self.assertEqual(set(approved), self.legacy)
        self.assertEqual(len(rejected), 12)

    def test_pin_change_keeps_only_legacy_paths(self) -> None:
        manifest = self._manifest()
        approved, rejected = cli._classify_deriverless_helpers(
            "github:NixOS/nixpkgs/" + "0" * 40,
            manifest,
            is_regular_file=self._regular,
        )
        self.assertEqual(set(approved), self.legacy)
        self.assertEqual(len(rejected), 12)

    def test_approved_identity_with_deriver_fails_before_package_evaluation(self) -> None:
        manifest = self._manifest()
        target = next(entry for entry in manifest if entry["path"] in self.new_paths)
        target["deriver"] = "/nix/store/" + "c" * 32 + "-fake.drv"
        workspace = Path(tempfile.mkdtemp())
        log = BuildLog(workspace / "resolve.log")
        try:
            with mock.patch("environment_builder.cli.nix_eval_json") as evaluate:
                with self.assertRaises(BuilderError) as raised:
                    cli._closure_license_entries(
                        {"nix": {"nixpkgs": self.pin}},
                        manifest,
                        {},
                        30,
                        log,
                    )
            self.assertEqual(
                raised.exception.code,
                "ENVIRONMENT_LICENSE_UNKNOWN",
            )
            self.assertIn("non-empty deriver", raised.exception.message)
            evaluate.assert_not_called()
        finally:
            log.close()

    def test_suffix_or_pattern_is_never_accepted(self) -> None:
        manifest = self._manifest()
        target = next(entry for entry in manifest if entry["path"] in self.new_paths)
        manifest.append(
            {
                **target,
                "path": target["path"] + ".bak",
            }
        )
        approved, rejected = cli._classify_deriverless_helpers(
            self.pin, manifest, is_regular_file=self._regular
        )
        self.assertEqual(len(approved), 14)
        self.assertEqual([row["storePath"] for row in rejected], [target["path"] + ".bak"])


if __name__ == "__main__":
    unittest.main()
