#!/usr/bin/env python3
"""Negative tests for the static Compose security policy."""
import copy
import json
import os
import runpy
import subprocess
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
CHECKER = HERE / "check-compose-policy.py"


def base_config():
    path = os.environ.get("COMPOSE_CONFIG_JSON", "/tmp/compose.json")
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)


class ComposePolicyTests(unittest.TestCase):
    def assert_rejected(self, mutate, expected_fragment):
        config = copy.deepcopy(base_config())
        mutate(config)
        with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as handle:
            json.dump(config, handle)
            path = handle.name
        try:
            result = subprocess.run(
                ["python3", str(CHECKER), path],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
        finally:
            os.unlink(path)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(expected_fragment, result.stderr)

    def test_base_configuration_passes(self):
        config = copy.deepcopy(base_config())
        with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as handle:
            json.dump(config, handle)
            path = handle.name
        try:
            result = subprocess.run(
                ["python3", str(CHECKER), path],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
        finally:
            os.unlink(path)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_rejects_ambiguous_core_service_control_url(self):
        self.assert_rejected(
            lambda c: c["services"]["worker"]["environment"].__setitem__(
                "FACTORY_CORE_URL", "http://core:8765"
            ),
            "must use the canonical core-control control host",
        )

    def test_rejects_noncanonical_core_control_url(self):
        self.assert_rejected(
            lambda c: c["services"]["worker"]["environment"].__setitem__(
                "FACTORY_CORE_URL", "http://core-control:8765/"
            ),
            "FACTORY_CORE_URL must be http://core-control:8765 on the control network",
        )

    def test_rejects_control_url_without_the_control_network(self):
        def drop_control_network(config):
            networks = config["services"]["worker"]["networks"]
            if isinstance(networks, dict):
                networks.pop("factory-control", None)
            else:
                networks.remove("factory-control")

        self.assert_rejected(
            drop_control_network,
            "FACTORY_CORE_URL requires the factory-control network",
        )

    def test_rejects_openspec_validation_on_the_ambiguous_core_name(self):
        if "openspec-validate" not in base_config()["services"]:
            self.skipTest("OpenSpec validation profile is not active in this config")
        self.assert_rejected(
            lambda c: c["services"]["openspec-validate"]["environment"].__setitem__(
                "FACTORY_CORE_URL", "http://core:8765"
            ),
            "must use the canonical core-control control host",
        )

    def test_rejects_worker_extra_capability(self):
        self.assert_rejected(
            lambda c: c["services"]["worker"].__setitem__("cap_add", ["SYS_ADMIN"]),
            "permanent services must not add capabilities",
        )

    def test_rejects_worker_writable_root(self):
        self.assert_rejected(
            lambda c: c["services"]["worker"].__setitem__("read_only", False),
            "read-only root filesystem",
        )

    def test_rejects_worker_project_mount(self):
        self.assert_rejected(
            lambda c: c["services"]["worker"]["volumes"].append(
                {
                    "type": "volume",
                    "source": "factory-projects",
                    "target": "/projects",
                    "read_only": True,
                }
            ),
            "worker: must not mount factory-projects or /projects",
        )

    def test_rejects_worker_admin_supervisor_token(self):
        self.assert_rejected(
            lambda c: c["services"]["worker"]["environment"].__setitem__(
                "FACTORY_SUPERVISOR_TOKEN_FILE", "/config/supervisor.token"
            ),
            "worker: must not receive the admin supervisor token",
        )

    def test_rejects_worker_wrong_or_missing_worker_token_file(self):
        def missing(config):
            config["services"]["worker"]["environment"].pop(
                "FACTORY_SUPERVISOR_WORKER_TOKEN_FILE", None
            )

        self.assert_rejected(
            missing,
            "worker: must read the dedicated supervisor-worker token file",
        )
        self.assert_rejected(
            lambda c: c["services"]["worker"]["environment"].__setitem__(
                "FACTORY_SUPERVISOR_WORKER_TOKEN_FILE", "/config/supervisor.token"
            ),
            "worker: must read the dedicated supervisor-worker token file",
        )

    def test_rejects_worker_plaintext_secret(self):
        self.assert_rejected(
            lambda c: c["services"]["worker"]["environment"].__setitem__(
                "FACTORY_SUPERVISOR_WORKER_TOKEN", "leaked-token"
            ),
            "worker: secrets must be file-backed",
        )

    def test_rejects_supervisor_missing_or_swapped_token_files(self):
        def missing_worker(config):
            config["services"]["supervisor"]["environment"].pop(
                "FACTORY_SUPERVISOR_WORKER_TOKEN_FILE", None
            )

        self.assert_rejected(
            missing_worker,
            "supervisor: must read the dedicated worker token file",
        )
        self.assert_rejected(
            lambda c: c["services"]["supervisor"]["environment"].__setitem__(
                "FACTORY_SUPERVISOR_WORKER_TOKEN_FILE", "/config/supervisor.token"
            ),
            "supervisor: must read the dedicated worker token file",
        )
        self.assert_rejected(
            lambda c: c["services"]["supervisor"]["environment"].__setitem__(
                "FACTORY_SUPERVISOR_TOKEN_FILE", "/config/supervisor-worker.token"
            ),
            "supervisor: must read its own admin/operator token file",
        )
        self.assert_rejected(
            lambda c: c["services"]["supervisor"]["environment"].__setitem__(
                "FACTORY_SUPERVISOR_TOKEN", "plaintext-admin-token"
            ),
            "supervisor: secrets must be file-backed",
        )

    def test_rejects_init_bridge_network(self):
        self.assert_rejected(
            lambda c: c["services"]["init"].__setitem__("network_mode", "bridge"),
            "network_mode none",
        )

    def test_rejects_writable_or_privileged_one_shot_services(self):
        self.assert_rejected(
            lambda c: c["services"]["init"].__setitem__("read_only", False),
            "init: read-only root filesystem is required",
        )
        self.assert_rejected(
            lambda c: c["services"]["provider-bundle"].__setitem__(
                "cap_add", ["SYS_ADMIN"]
            ),
            "provider-bundle: unsupported one-shot capabilities",
        )
        self.assert_rejected(
            lambda c: c["services"]["init"].__setitem__(
                "cap_add", ["CHOWN", "DAC_OVERRIDE", "SYS_ADMIN"]
            ),
            "init: unsupported one-shot capabilities",
        )

    def test_rejects_host_namespaces_and_shared_mount_sources(self):
        self.assert_rejected(
            lambda c: c["services"]["worker"].__setitem__("pid", "host"),
            "pid namespace override is forbidden",
        )
        self.assert_rejected(
            lambda c: c["services"]["worker"].__setitem__("ipc", "host"),
            "ipc namespace override is forbidden",
        )
        self.assert_rejected(
            lambda c: c["services"]["worker"].__setitem__(
                "volumes_from", ["core"]
            ),
            "volumes_from is forbidden",
        )
        self.assert_rejected(
            lambda c: c["services"]["worker"].__setitem__(
                "device_cgroup_rules", ["c 1:3 rwm"]
            ),
            "device_cgroup_rules are forbidden",
        )

    def test_rejects_unsafe_openspec_validation_job(self):
        if "openspec-validate" not in base_config()["services"]:
            self.skipTest("OpenSpec validation profile is not active in this config")
        self.assert_rejected(
            lambda c: c["services"]["openspec-validate"].__setitem__(
                "profiles", ["default"]
            ),
            "openspec-validate: only the openspec-validation profile is allowed",
        )
        self.assert_rejected(
            lambda c: c["services"]["openspec-validate"].__setitem__("read_only", False),
            "openspec-validate: read-only root filesystem is required",
        )
        self.assert_rejected(
            lambda c: c["services"]["openspec-validate"].__setitem__(
                "cap_add", ["SYS_ADMIN"]
            ),
            "openspec-validate: the validation job must not add capabilities",
        )
        self.assert_rejected(
            lambda c: c["services"]["openspec-validate"].__setitem__(
                "networks", ["factory-control", "factory-egress"]
            ),
            "openspec-validate: must use only the private control network",
        )
        self.assert_rejected(
            lambda c: c["services"]["openspec-validate"]["environment"].__setitem__(
                "FACTORY_OPERATOR_TOKEN", "secret-value"
            ),
            "openspec-validate: secrets must not be passed in the environment",
        )

    def test_rejects_openspec_validation_cross_role_volume_or_writable_config(self):
        if "openspec-validate" not in base_config()["services"]:
            self.skipTest("OpenSpec validation profile is not active in this config")

        def cross_role(config):
            for volume in config["services"]["openspec-validate"]["volumes"]:
                if volume.get("source") == "factory-config-openspec":
                    volume["source"] = "factory-config-core"

        self.assert_rejected(
            cross_role,
            "openspec-validate: exactly one volume factory-config-openspec is allowed",
        )

        def writable(config):
            for volume in config["services"]["openspec-validate"]["volumes"]:
                if volume.get("source") == "factory-config-openspec":
                    volume["read_only"] = False

        self.assert_rejected(
            writable,
            "openspec-validate: its config volume must be read-only at /config",
        )

    def test_rejects_openspec_validation_project_and_data_mounts(self):
        if "openspec-validate" not in base_config()["services"]:
            self.skipTest("OpenSpec validation profile is not active in this config")

        for source in ("factory-projects", "factory-data"):
            with self.subTest(source=source):
                def mount_extra_volume(config, source=source):
                    config["services"]["openspec-validate"]["volumes"].append(
                        {
                            "type": "volume",
                            "source": source,
                            "target": f"/{source}",
                            "read_only": True,
                        }
                    )

                self.assert_rejected(
                    mount_extra_volume,
                    "openspec-validate: exactly one volume factory-config-openspec is allowed",
                )

    def test_rejects_unsafe_security_options(self):
        self.assert_rejected(
            lambda c: c["services"]["worker"].__setitem__(
                "security_opt", ["no-new-privileges:true", "seccomp=unconfined"]
            ),
            "unsupported security_opt",
        )

    def test_rejects_cross_role_config_volume(self):
        def mutate(config):
            volumes = config["services"]["verifier"]["volumes"]
            for volume in volumes:
                if volume.get("source") == "factory-config-verifier":
                    volume["source"] = "factory-config-core"

        self.assert_rejected(mutate, "must mount only factory-config-verifier")

    def test_rejects_extra_published_port(self):
        self.assert_rejected(
            lambda c: c["services"]["worker"].__setitem__(
                "ports", [{"host_ip": "127.0.0.1", "published": "9999", "target": 9999}]
            ),
            "published ports must match mode",
        )

    def test_rejects_privileged_runtime(self):
        self.assert_rejected(
            lambda c: c["services"]["runtime"].__setitem__("privileged", True),
            "privileged mode is forbidden",
        )

    def test_rejects_runtime_unexpected_capability(self):
        def mutate(config):
            config["services"]["runtime"].setdefault("cap_add", []).append("SYS_PTRACE")

        self.assert_rejected(mutate, "unexpected capabilities")

    def test_rejects_runtime_lost_no_new_privileges(self):
        self.assert_rejected(
            lambda c: c["services"]["runtime"].__setitem__("security_opt", []),
            "runtime: no-new-privileges is required",
        )

    def test_rejects_named_volume_driver_bind(self):
        self.assert_rejected(
            lambda c: c["volumes"]["factory-engine"].__setitem__(
                "driver_opts",
                {"type": "none", "device": "/var/lib/factory-host-engine", "o": "bind"},
            ),
            "driver_opts are forbidden",
        )

    def test_rejects_host_bind(self):
        def mutate(config):
            config["services"]["core"]["volumes"].append(
                {"type": "bind", "source": "/tmp", "target": "/tmp"}
            )

        self.assert_rejected(mutate, "host bind")

    def test_rejects_office_socket_volume_on_unapproved_services(self):
        for name in ("supervisor", "worker", "verifier", "reviewer", "runtime"):
            with self.subTest(service=name):
                def mount_protected_volume(config):
                    config["volumes"]["factory-office-socket"] = {}
                    config["services"][name]["volumes"].append(
                        {
                            "type": "volume",
                            "source": "factory-office-socket",
                            "target": "/office-socket",
                            "read_only": True,
                        }
                    )

                self.assert_rejected(
                    mount_protected_volume,
                    "Office socket volume is restricted to init, core, and tailscale",
                )

    def test_rejects_named_alias_to_office_socket_volume(self):
        def mount_named_alias(config):
            config["volumes"]["shared-bits"] = {
                "name": "software-factory_factory-office-socket"
            }
            config["services"]["worker"]["volumes"].append(
                {
                    "type": "volume",
                    "source": "shared-bits",
                    "target": "/office-socket",
                    "read_only": True,
                }
            )

        self.assert_rejected(
            mount_named_alias,
            "Office socket volume is restricted to init, core, and tailscale",
        )

    def test_rejects_external_named_alias_to_office_socket_volume(self):
        def mount_external_alias(config):
            config["volumes"]["external-office"] = {
                "external": True,
                "name": "software-factory_factory-office-socket",
            }
            config["services"]["worker"]["volumes"].append(
                {
                    "type": "volume",
                    "source": "external-office",
                    "target": "/office-socket",
                    "read_only": True,
                }
            )

        self.assert_rejected(
            mount_external_alias,
            "Office socket volume is restricted to init, core, and tailscale",
        )

    def test_rejects_implicit_external_office_socket_volume_on_worker(self):
        for source_name in (
            "factory-office-socket",
            "software-factory_factory-office-socket",
        ):
            with self.subTest(source=source_name):
                def mount_implicit_external_socket(config):
                    config["volumes"][source_name] = {"external": True}
                    config["services"]["worker"]["volumes"].append(
                        {
                            "type": "volume",
                            "source": source_name,
                            "target": "/office-socket",
                            "read_only": True,
                        }
                    )

                self.assert_rejected(
                    mount_implicit_external_socket,
                    "Office socket volume is restricted to init, core, and tailscale",
                )


    def test_rejects_missing_or_networked_dependency_bundle(self):
        self.assert_rejected(
            lambda c: c["services"].pop("dependency-bundle"),
            "missing services: ['dependency-bundle']",
        )
        self.assert_rejected(
            lambda c: c["services"]["dependency-bundle"].__setitem__(
                "network_mode", "bridge"
            ),
            "dependency-bundle: one-shot initialization must use network_mode none",
        )
        self.assert_rejected(
            lambda c: c["services"]["dependency-bundle"]["volumes"].append(
                {
                    "type": "volume",
                    "source": "factory-projects",
                    "target": "/projects",
                    "read_only": True,
                }
            ),
            "dependency-bundle: exactly one image bundle mount is allowed",
        )

    def test_rejects_missing_or_networked_environment_builder_bundle(self):
        self.assert_rejected(
            lambda c: c["services"].pop("environment-builder-bundle"),
            "missing services: ['environment-builder-bundle']",
        )
        self.assert_rejected(
            lambda c: c["services"]["environment-builder-bundle"].__setitem__(
                "network_mode", "bridge"
            ),
            "environment-builder-bundle: one-shot initialization must use network_mode none",
        )
        self.assert_rejected(
            lambda c: c["services"]["environment-builder-bundle"]["volumes"].append(
                {
                    "type": "volume",
                    "source": "factory-projects",
                    "target": "/projects",
                    "read_only": True,
                }
            ),
            "environment-builder-bundle: exactly one image bundle mount is allowed",
        )

    def test_rejects_reviewer_identity_or_cross_role_state(self):
        def wrong_principal(config):
            config["services"]["reviewer"]["environment"][
                "FACTORY_REVIEWER_PRINCIPAL"
            ] = "reviewer-specialization-process"

        self.assert_rejected(
            wrong_principal,
            "reviewer: must use its own reviewer principal",
        )

        def wrong_token_file(config):
            config["services"]["reviewer"]["environment"][
                "FACTORY_REVIEWER_TOKEN_FILE"
            ] = "/config/other-reviewer.token"

        self.assert_rejected(
            wrong_token_file,
            "reviewer: must read its own reviewer token file",
        )

        def cross_state(config):
            for volume in config["services"]["reviewer"]["volumes"]:
                if volume.get("source") == "factory-reviewer-state":
                    volume["source"] = "factory-verifier-state"

        self.assert_rejected(
            cross_state,
            "reviewer: must mount only its own reviewer state volume",
        )

    def test_rejects_reviewer_cross_role_config_volume(self):
        def mutate(config):
            for volume in config["services"]["reviewer"]["volumes"]:
                if volume.get("source") == "factory-config-reviewer":
                    volume["source"] = "factory-config-verifier"

        self.assert_rejected(
            mutate,
            "reviewer: must mount only factory-config-reviewer",
        )

    def test_rejects_runtime_dependency_policy_drift(self):
        self.assert_rejected(
            lambda c: c["services"]["runtime"]["environment"].__setitem__(
                "FACTORY_RUNTIME_DEPENDENCY_IMAGE", "docker.io/evil:latest"
            ),
            "runtime: the pinned dependency image is required",
        )
        self.assert_rejected(
            lambda c: c["services"]["runtime"]["environment"].__setitem__(
                "FACTORY_RUNTIME_DEPENDENCY_EGRESS_NETWORK", "host"
            ),
            "runtime: dependency acquisition must use its dedicated internal network",
        )
        self.assert_rejected(
            lambda c: c["services"]["runtime"]["environment"].__setitem__(
                "FACTORY_RUNTIME_BROKER_TOKEN", "supervisor-token-value"
            ),
            "runtime: broker secrets must be file-backed",
        )

    def test_tailscale_serve_config_is_private_https_only(self):
        if "tailscale" not in base_config()["services"]:
            self.skipTest("optional Tailscale overlay is not present in this config")
        serve_path = HERE.parents[1] / "deploy" / "tailscale" / "serve.json"
        with serve_path.open(encoding="utf-8") as handle:
            serve = json.load(handle)
        self.assertEqual(serve["TCP"], {"443": {"HTTPS": True}})
        self.assertEqual(
            serve["Web"]["${TS_CERT_DOMAIN}:443"]["Handlers"]["/"],
            {"Proxy": "unix:/office-socket/office.sock"},
        )
        self.assertEqual(serve["AllowFunnel"], {"${TS_CERT_DOMAIN}:443": False})
        self.assertNotIn("Funnel", serve)
        checker = runpy.run_path(str(CHECKER))
        with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as handle:
            serve["Funnel"] = {"443": True}
            json.dump(serve, handle)
            serve_path = Path(handle.name)
        try:
            errors = checker["tailscale_serve_config_errors"](serve_path)
        finally:
            serve_path.unlink()
        self.assertIn("tailscale: Funnel must be explicitly disabled", errors)

    def test_rejects_non_loopback_office_publication_in_tailscale_mode(self):
        if "tailscale" not in base_config()["services"]:
            self.skipTest("optional Tailscale overlay is not present in this config")
        self.assert_rejected(
            lambda c: c["services"]["core"]["ports"][0].__setitem__("host_ip", "0.0.0.0"),
            "published ports must bind 127.0.0.1",
        )

    def test_rejects_unsafe_optional_tailscale_configuration(self):
        if "tailscale" not in base_config()["services"]:
            self.skipTest("optional Tailscale overlay is not present in this config")
        self.assert_rejected(
            lambda c: c["services"]["tailscale"].__setitem__("cap_add", ["NET_ADMIN"]),
            "all capabilities must be dropped",
        )
        self.assert_rejected(
            lambda c: c["services"]["tailscale"]["environment"].__setitem__("TS_USERSPACE", "false"),
            "userspace networking is required",
        )
        self.assert_rejected(
            lambda c: c["services"]["tailscale"]["environment"].__setitem__("TS_AUTHKEY", "unexpected"),
            "unsupported environment variable(s)",
        )
        self.assert_rejected(
            lambda c: c["services"]["tailscale"]["environment"].__setitem__("TS_EXTRA_ARGS", "--ssh"),
            "unsupported environment variable(s)",
        )
        self.assert_rejected(
            lambda c: c["services"]["tailscale"]["environment"].__setitem__("TS_STATE_DIR", "/tmp/state"),
            "persistent node state path is required",
        )
        self.assert_rejected(
            lambda c: c["services"]["tailscale"]["environment"].__setitem__(
                "TS_ENABLE_HEALTH_CHECK", "false"
            ),
            "sanitized health endpoint is required",
        )
        self.assert_rejected(
            lambda c: c["services"]["tailscale"]["environment"].__setitem__(
                "TS_LOCAL_ADDR_PORT", "127.0.0.1:9003"
            ),
            "health endpoint must use the private container port",
        )
        def move_state_volume(config):
            state_volume = next(
                volume
                for volume in config["services"]["tailscale"]["volumes"]
                if volume.get("source") == "factory-tailscale-state"
            )
            state_volume["target"] = "/tmp/state"

        self.assert_rejected(
            move_state_volume,
            "node state must use its persistent writable volume",
        )
        self.assert_rejected(
            lambda c: c["services"]["tailscale"].__setitem__(
                "ports",
                [{"host_ip": "0.0.0.0", "published": "443", "target": 443}],
            ),
            "device and published-port grants are forbidden",
        )
        self.assert_rejected(
            lambda c: c["services"]["tailscale"].__setitem__("networks", {"factory-control": {}}),
            "must not share any Core network",
        )

    def test_rejects_tailscale_before_unix_backend_security_fixes(self):
        if "tailscale" not in base_config()["services"]:
            return
        self.assert_rejected(
            lambda c: c["services"]["tailscale"].__setitem__(
                "image",
                "docker.io/tailscale/tailscale@sha256:"
                "2667499ed87ae29218f292556ba062918402dd5e92e93637af14867e4df12dd3",
            ),
            "official image must remain pinned to the reviewed digest",
        )
        self.assert_rejected(
            lambda c: c["services"]["tailscale"]["volumes"].append(
                {
                    "type": "volume",
                    "source": "factory-config-core",
                    "target": "/stolen-core-config",
                    "read_only": True,
                }
            ),
            "mounts must be limited to persistent state, the read-only Office socket and Serve config",
        )
        self.assert_rejected(
            lambda c: c["services"]["core"]["environment"].__setitem__("FACTORY_TRUSTED_ORIGINS", "https://*.ts.net"),
            "one exact HTTPS MagicDNS origin",
        )
        self.assert_rejected(
            lambda c: c["services"]["core"]["environment"].__setitem__(
                "FACTORY_TAILSCALE_ORIGIN", "https://other-host.tail4a7adf.ts.net"
            ),
            "trusted and status origins must match",
        )
        self.assert_rejected(
            lambda c: c["services"]["core"]["environment"].__setitem__(
                "FACTORY_OFFICE_ACCESS_BIND", "0.0.0.0:8765"
            ),
            "must not bind a TCP port",
        )
        self.assert_rejected(
            lambda c: c["services"]["core"]["environment"].__setitem__(
                "FACTORY_OFFICE_ACCESS_SOCKET", "/tmp/office.sock"
            ),
            "Office socket listener path is required",
        )
        self.assert_rejected(
            lambda c: c["services"]["tailscale"]["networks"].__setitem__(
                "factory-control", {}
            ),
            "must not share any Core network",
        )
        self.assert_rejected(
            lambda c: c["services"]["tailscale"]["networks"].__setitem__(
                "unexpected-network", {}
            ),
            "must use only the dedicated uplink network",
        )

    def test_rejects_wildcard_or_misplaced_full_control_listener(self):
        self.assert_rejected(
            lambda c: c["services"]["core"]["environment"].__setitem__(
                "FACTORY_BIND", "0.0.0.0:8765"
            ),
            "full control listener must bind",
        )
        self.assert_rejected(
            lambda c: c["services"]["core"]["environment"].__setitem__(
                "FACTORY_BIND", "core-control:8765"
            ),
            "full control listener must bind",
        )

    def test_rejects_office_tcp_listener(self):
        self.assert_rejected(
            lambda c: c["services"]["core"]["environment"].__setitem__(
                "FACTORY_OFFICE_ACCESS_BIND", "0.0.0.0:8768"
            ),
            "must not bind a TCP port",
        )
        if "tailscale" not in base_config()["services"]:
            return
        self.assert_rejected(
            lambda c: [
                volume.__setitem__("read_only", False)
                for volume in c["services"]["tailscale"]["volumes"]
                if volume.get("source") == "factory-office-socket"
            ],
            "read-only Office socket",
        )

    def test_rejects_core_network_address_overrides(self):
        self.assert_rejected(
            lambda c: c["services"]["core"]["networks"]["factory-control"].__setitem__(
                "ipv4_address", "10.213.5.10"
            ),
            "address overrides are forbidden",
        )

    def test_rejects_unisolated_or_egress_capable_control_network(self):
        self.assert_rejected(
            lambda c: c["networks"]["factory-control"].__setitem__("internal", True),
            "not bridge-isolated by Netavark",
        )
        self.assert_rejected(
            lambda c: c["networks"]["factory-control"]["driver_opts"].pop(
                "no_default_route", None
            ),
            "no_default_route=true is required",
        )

    def test_rejects_missing_or_weakened_network_isolation(self):
        self.assert_rejected(
            lambda c: c["networks"]["factory-control"].pop("driver_opts", None),
            "isolate must be 'true'",
        )
        self.assert_rejected(
            lambda c: c["networks"]["factory-egress"]["driver_opts"].__setitem__(
                "isolate", "false"
            ),
            "isolate must be 'true'",
        )
        if "tailscale" in base_config()["services"]:
            self.assert_rejected(
                lambda c: c["networks"]["factory-tailscale-uplink"].pop(
                    "driver_opts", None
                ),
                "isolate must be 'true'",
            )

    def test_rejects_tailscale_route_proxy_and_feature_environment(self):
        if "tailscale" not in base_config()["services"]:
            self.skipTest("optional Tailscale overlay is not present in this config")
        for name, value in (
            ("TS_ROUTES", "192.168.0.0/16"),
            ("TS_DEST_IP", "172.20.0.10"),
            ("TS_EXPERIMENTAL_DEST_DNS_NAME", "core"),
            ("TS_SOCKS5_SERVER", ":1055"),
            ("TS_OUTBOUND_HTTP_PROXY_LISTEN", ":8080"),
            ("TS_KUBE_SECRET", "factory"),
        ):
            with self.subTest(environment_key=name):
                self.assert_rejected(
                    lambda c, key=name, item=value: c["services"]["tailscale"][
                        "environment"
                    ].__setitem__(key, item),
                    "unsupported environment variable(s)",
                )

    def test_rejects_tailscale_command_dns_and_network_overrides(self):
        if "tailscale" not in base_config()["services"]:
            self.skipTest("optional Tailscale overlay is not present in this config")
        for name, value in (
            ("command", ["tailscale", "funnel", "443"]),
            ("entrypoint", ["/bin/sh", "-c"]),
            ("extra_hosts", ["core:203.0.113.9"]),
            ("dns", ["203.0.113.53"]),
            ("dns_search", ["attacker.invalid"]),
            ("links", ["core:office"]),
            ("network_mode", "service:core"),
        ):
            with self.subTest(override=name):
                self.assert_rejected(
                    lambda c, key=name, item=value: c["services"]["tailscale"].__setitem__(
                        key, item
                    ),
                    f"{name} overrides are forbidden",
                )
        self.assert_rejected(
            lambda c: c["services"]["tailscale"]["networks"].__setitem__(
                "factory-tailscale-uplink", {"aliases": ["core"]}
            ),
            "tailscale: network aliases are forbidden",
        )


if __name__ == "__main__":
    unittest.main()
