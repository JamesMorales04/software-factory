# Containerized Nix/devenv environment builder

**Status:** Rust entrypoint cutover — 2026-11-25. Implements the builder side of
[ADR-0041](../architecture/decisions/ADR-0041-agnostic-environment-compiler.md)
and the [environment plan contract](../contracts/environment-plan.md). The image
now executes the Rust `factory-environment-builder` binary; the retired Python
`entrypoint.py` and `environment_builder/` package are not in the tracked tree.
Author-run image parity covers `descriptor` and `self-test` against the former
Python reference and the host wrapper `descriptor`. This is not independent
acceptance, Quality Gate approval or a completed real Nix `resolve`/`build`
certification; see the limits in §7 and the
[cutover record](../evidence/environment-builder-rust-cutover-2026-11-25/README.md).

**Core interface:** `native/src/planning/environment.rs` at WP1-A commit
`e9be02c` (`EnvironmentBuilder`, `EnvironmentBuildReceipt`,
`EnvironmentBuilderDescriptor`, `CheckExecutionTarget`).
**Security:** `TRUSTED_LOCAL`. The builder is not isolation certification.

## 1. One generic builder

`deploy/environment-builder/Containerfile` builds one image for every project.
It contains:

- pinned Nix `2.28.3` from `docker.io/nixos/nix:2.28.3@sha256:d078d715…`;
- pinned `nixpkgs` `ac62194c…` (nixos-25.05) for the image toolchain;
- devenv `1.11.2`, Node 22, npm, Rust, Python 3, Git, GCC, Make, pkg-config,
  coreutils, sbomnix and common system tools;
- Chromium from the same pinned `playwright-driver.browsers` as the browser
  runner;
- the fixed Factory `playwright-core` 1.64.1 runner;
- the Rust `factory-environment-builder` binary, built at image build time with
  the pinned Rust 1.90.0 toolchain and installed at
  `/usr/local/bin/factory-environment-builder`.

There is no per-language catalog and no language-image selection. A project
environment is whatever its frozen `devenv.nix`/`flake.nix` and lock files
declare. The image tools are a warm cache and the path for the builder entrypoint,
not a default toolchain. Generated environments are flake-only (`flake.nix` plus
`flake.lock`); Core does not emit a `devenv.nix` without a matching pinned
devenv input. A repository that already carries a coherent
`devenv.nix`/`devenv.yaml`/`devenv.lock` remains a supported project-committed
environment. After the builder returns a resolution, Core merges the resolved
lock files and rebinds `resolution.planSha256` to the final plan hash; the
binding field is excluded from the plan content hash to avoid a circular hash,
while the resolved file hashes and builder identity remain covered.

Selected package versions may be an exact version (`22.20.0`) or a numeric
dotted prefix constraint (`22`, `22.20`). The builder resolves the constraint
against the plan's exact pinned nixpkgs attribute and records both facts in
`resolution.json`: the exact observed `version` and the original
`versionConstraint`. The observed version must equal the constraint or extend
it at a dot boundary; ranges (`^22`, `~22.20`, `>=22`), wildcards (`22.x`) and
empty/malformed versions fail `ENVIRONMENT_PIN_MISSING`. There is no fallback
to a different package, attribute or toolchain. The exact observed version is
authoritative in the SBOM, which also records `factory:version-constraint`; the
frozen plan's version value is a constraint, not an exact patch pin.

`deploy/factory-browser/Containerfile` builds a separate Chromium/Playwright
runner. It contains the `factory-browser` binary, Node, `playwright-core` and
Chromium, but not a project toolchain. Project Node/Playwright dependencies come
from the frozen `EnvironmentPlan`; the browser image is for the Factory-owned
browser check.

## 2. Interface

The image entrypoint is `/usr/local/bin/factory-environment-builder`:

```text
factory-environment-builder descriptor
factory-environment-builder self-test
factory-environment-builder build --request - --phase fetch|build \
  --workspace /inputs/workspace --output /cache
factory-environment-builder check --request - \
  --workspace /inputs/workspace --output /cache
```

The request is:

```json
{
  "schemaVersion": 1,
  "spec": { "EnvironmentSpec": "…" },
  "plan": { "EnvironmentPlan": "…" },
  "check": { "checkId": "…", "argv": ["…"], "cwd": ".", "timeoutSecs": 300, "expectExit": 0 },
  "fetchProxy": "http://proxy.internal:18080"
}
```

`spec` and `plan` use the Core camelCase shape. The builder binds the
authoritative `spec.specSha256` verbatim, revalidates the plan/spec identity,
files, pins, licenses, sandbox, network, resources and secrets, and writes:

| File | Content |
|---|---|
| `result.json` | `EnvironmentBuildReceipt` (`SUCCEEDED`/`FAILED`) |
| `builder-evidence.json` | builder-local input digest, closure count, SBOM hash, attestation |
| `build.log` | bounded, redacted fetch/build log |
| `sbom.cdx.json` | deterministic CycloneDX 1.5 SBOM |
| `license-inventory.json` | Core-shaped `LicenseInventory` |
| `closure.json` | exact Nix closure paths, NAR hashes and sizes |
| `fetch-result.json` | fetch-phase store path, environment digest and closure manifest hash |
| `check-result.json` | one check result |

`descriptor` reads `FACTORY_ENVIRONMENT_BUILDER_IMAGE`,
`FACTORY_ENVIRONMENT_BUILDER_DIGEST`, `FACTORY_ENVIRONMENT_BUILDER_PLATFORM`,
`FACTORY_ENVIRONMENT_BUILDER_POLICY_REVISION` and the optional
`FACTORY_ENVIRONMENT_NIX_VERSION`/`FACTORY_ENVIRONMENT_DEVENV_VERSION`. An
absent image or digest is `UNAVAILABLE`, matching Core; it is never replaced by
a language image.

**Integration note:** Core's `DEFAULT_ENVIRONMENT_DEVENV_VERSION` at `e9be02c`
is `1.10.0`, while this image pins devenv `1.11.2`. Core must set
`FACTORY_ENVIRONMENT_NIX_VERSION=2.28.3` and
`FACTORY_ENVIRONMENT_DEVENV_VERSION=1.11.2` when freezing, or the image must be
rebuilt against the exact frozen versions. The builder fails
`ENVIRONMENT_HASH_MISMATCH` rather than lying about its version. Nix `2.28.3`
matches Core's default.

## 3. Cache and offline strategy

`scripts/environment-builder.sh` runs two phases:

1. **fetch** — network only through `FACTORY_ENVIRONMENT_BUILDER_FETCH_PROXY`
   (credential-free HTTP(S) CONNECT proxy) on an explicitly selected broker
   network. Only `none`, `factory-egress-internal`, `factory-deps-egress` and
   their internal Compose-prefixed forms are accepted. The wrapper verifies
   with `podman network inspect` that the selected network is
   `internal=true`; `host`, `container`, `slirp4netns`, `pasta`, `bridge`,
   non-internal `factory-egress` and arbitrary networks are rejected. A
   non-`none` network requires the proxy; the exact plan allowlist is passed
   as `fetchPolicy` and the builder refuses a fetch whose broker policy is
   missing or differs from the plan. The fetch phase realises the environment
   and populates the verified persistent Nix store cache.
2. **build** — `--network none`, `subprocess` timeout, Nix
   `sandbox = true`, `sandbox-fallback = false`, `substituters =` empty and
   `--offline`. A missing prefetched path is `ENVIRONMENT_NETWORK_DENIED`, not a
   reason to enable network.

The wrapper mounts only the read-only project at `/inputs/workspace`, a
writable run cache at `/cache`, and a persistent Nix store cache at `/nix`.
Run directories and the store cache must canonicalize inside an explicit
cache base (`FACTORY_ENVIRONMENT_BUILDER_CACHE_BASE`, default
`$HOME/.cache/software-factory`). `$HOME/.ssh`, `$HOME/.gnupg`,
`$HOME/.config`, container engine paths, `.git` segments, `..`/symlink escapes,
repository-root descendants and protected host paths are rejected for cache,
store, run and workspace paths. The store cache is seeded

from the verified image once and lets the offline build/check reuse the exact
fetched derivations, sources and `devenv-tasks` inputs. Nix signature
verification stays enabled with the pinned `cache.nixos.org` and
`devenv.cachix.org` keys; the builder does not set global
`require-sigs=false` and does not import unsigned local closures.

Disk is enforced against the frozen `diskMiB` in two layers. The Rust builder
reads the frozen `diskMiB`, measures `/cache`, `/nix` and the workspace with
`du -skc` after each bounded command and at phase boundaries, and retries an
incomplete scan up to three times with a short backoff before failing closed
with `ENVIRONMENT_RESOURCE_LIMIT`. A `du` error, timeout, excessive stdout,
missing aggregate `total` or expected path row, malformed output or missing path
is an incomplete scan and also fails closed: the builder cannot prove the bound
and never treats a lower bound as success. `du` stderr is drained through a
bounded buffer while exit status remains authoritative. The host/CI wrapper
also checks before and after the run and removes success artifacts. An
over-budget run fails `ENVIRONMENT_RESOURCE_LIMIT`, writes a typed
`disk-failure.json` plus `disk-usage.json`, and the broker removes the per-spec
cache volume or quarantines it if removal cannot be confirmed. This is
`disk.exact=false`, not an exact filesystem quota; the evidence records the
observed usage and never claims exact disk attestation.

The builder root filesystem is read-only; only `/cache` and `/nix` are
writable mounts, with bounded tmpfs for `/tmp`, `/run` and the writable home
subdirectories. There is no writable container layer for build state.


Non-root execution uses `--userns=keep-id:uid=10001,gid=10001`,
`--user 10001:10001`, `--cap-drop ALL --cap-add SYS_ADMIN --cap-add
SYS_CHROOT` (Nix sandbox and chroot), `--security-opt unmask=ALL` (Nix's
`/proc` remount test), `no-new-privileges`, bounded
`--cpus/--memory/--pids-limit` and a wall-clock timeout exactly equal to the
frozen plan. There is no host socket, HOME, Podman socket, provider secret or
GitHub credential. Mount attestation validates the source for every accepted
target, including `/` and system mounts: `/cache`, `/nix` and
`/inputs/workspace` must be Podman-managed named-volume sources, while `/`,
`/proc`, `/sys`, cgroup, devpts, mqueue, tmpfs and container-runtime host-file
mounts must use known-safe pseudo/rootfs sources. The runtime host-file source
must normalize to exactly
`overlay-containers/<container-id>/userdata/<hosts|hostname|resolv.conf>`;
`..`/`.` components, other filenames and bare host paths are rejected. A
forbidden host path at any allowed target cannot produce `noHostMount=true`.
The builder's in-container observation is defense-in-depth, not provenance:
the untrusted Nix build inherits `CAP_SYS_ADMIN`. On the product path the
broker keeps the build container until Podman's own `inspect` confirms exactly
the three expected named volumes (name, target and read/write mode) and the
runtime host files of that exact container id; only then does the broker
replace `noHostMount` with its authoritative attestation. Fetch containers are
removed before the build container starts, and the build container is removed
after inspection.
Generated and project-committed environment files may pin the open-source
`github:cachix/devenv` and `github:cachix/git-hooks.nix` inputs and may name
the public `devenv.cachix.org` cache as an optional performance input.
`cachix login`, `cachix authtoken`, `CACHIX_AUTH_TOKEN` and Devenv Cloud remain
`ENVIRONMENT_SANDBOX_DENIED`; no Cachix account or paid cache is required.

## 4. Typed failures

Errors use the stable `EnvironmentBlockerCode` values. The builder emits a
failed receipt/check result rather than a partial success:

| Condition | Code |
|---|---|
| missing/invalid spec or plan fields | `ENVIRONMENT_SPEC_INVALID` |
| spec not `FROZEN` | `ENVIRONMENT_NOT_FROZEN` |
| image/digest/version/file hash mismatch | `ENVIRONMENT_HASH_MISMATCH` |
| absent image/digest/closure | `ENVIRONMENT_BUILDER_UNAVAILABLE` |
| no exact Nix input/lock pin | `ENVIRONMENT_PIN_MISSING` |
| `builtins.exec`, impure eval, host path/socket | `ENVIRONMENT_SANDBOX_DENIED` |
| secret-shaped file/env value | `ENVIRONMENT_SECRET_DETECTED` |
| build network not `NONE` or offline miss | `ENVIRONMENT_NETWORK_DENIED` |
| CPU/memory/PID/time outside policy | `ENVIRONMENT_RESOURCE_LIMIT` |
| Nix/devenv build failure | `ENVIRONMENT_BUILD_FAILED` |
| wall-clock exceeded | `ENVIRONMENT_BUILD_TIMEOUT` |
| denied/unknown/unfree license | `ENVIRONMENT_LICENSE_DENIED` / `ENVIRONMENT_LICENSE_UNKNOWN` / `ENVIRONMENT_UNFREE_REQUIRES_OWNER` |
| repaired environment differs from receipt | `ENVIRONMENT_HASH_MISMATCH` |

## 5. Check execution

`check` requires a successful receipt bound to the exact spec hash. It reuses
the persistent store cache, re-realises the environment offline, computes the
closure digest and refuses execution if it differs from
`receipt.outputSha256`. The output digest includes the frozen SBOM hash, so a
different license inventory cannot silently run. A check is refused without a
plan/spec/receipt binding; there is no implicit Rust or generic verifier image.
Every check prepares a fresh `check-workspace` from the broker-supplied
candidate workspace and never reuses the build-phase `workspace` directory in
the per-spec cache; only the Nix store and other cache state persist. The
caller (Supervisor or Verifier) must materialize the exact candidate into that
volume before the check; an empty or stale volume is otherwise indistinguishable
from a valid project and surfaces only as the command's own failure. Check
stdout/stderr are streamed concurrently into fixed-size buffers (256 KiB per
stream) while the rest is drained and discarded, so noisy output cannot grow
process memory without bound; truncation is recorded in the typed result. The
typed result also carries the frozen `SpecCheck` description and one redacted,
bounded stderr line, so a check that exits non-zero without output is still
diagnosable.

The sandbox attestation compares the observed cgroup memory/PID limits and
`cpu.max` quota/period directly against the frozen plan: there is no multiplier
or tolerance. The wrapper also refuses a request whose plan resources do not
equal the spec resource policy.

The wrapper host side is a development/CI harness. WP1-C places the same image
behind the runtime broker (`/v1/environments/resolve` and
`/v1/environments/build`) with the broker's exact image/digest allowlist, bounded
staging, internal fetch egress and no-secret/no-network limits. WP1-D adds the
typed `/v1/environments/check` route and wires Supervisor, Worker and Verifier
checks to `builder check`; see the
[environment runtime broker integration](../implementation/environment-runtime-broker.md).
A failed check now returns its real exit code, stdout, stderr and truncation to
the broker instead of collapsing into a builder error; the CLI decides PASSED or
FAILED from the frozen expected exit. The direct Podman verifier backend has no
builder-check route and refuses environment-bound checks. Core authorization,
risk, Gate and candidate acceptance are unchanged by this slice. A real Compose
environment-check remains **NOT_TESTED** and is not claimed.

## 6. Evidence boundary

**Rootless smoke boundary (2026-12-24):** the three
`scripts/environment-builder-real-*-smoke.sh` harnesses run rootless without
`--privileged` or `label=disable`. They are development diagnostics, not
acceptance evidence. If the host cannot run the nested Nix sandbox without
privilege flags, the result is `BLOCKED`; do not add privilege flags or
represent it as PASS.

The retired Python builder suite was removed with the implementation. The
remaining host-script tests are `test_wrapper.py`, `test_paths.py` and
`test_disk.py` (11 tests) against `scripts/environment-builder.sh` and its path
and disk helpers; they do not import the builder package. Rust coverage is
explicit, not a blanket claim:

- `nix::check_preserves_exit_code_and_streams` covers a non-zero check exit and
  preserved stdout/stderr.
- `nix::check_runs_in_the_requested_working_directory` covers the `env -C`
  working-directory binding.
- `nix::check_timeout_is_a_typed_builder_error` covers the typed
  `ENVIRONMENT_BUILD_TIMEOUT`.
- `nix::offline_check_sets_the_npm_offline_cache` and
  `nix::offline_check_maps_a_fetch_failure_to_network_denied` cover the offline
  npm cache/network contract.
- `nix::prepare_workspace_copies_the_candidate_and_drops_build_state` covers the
  candidate-workspace copy, `.git`/local-file exclusion and stale build-state
  removal (the build-cache-vs-candidate separation).
- The metadata/closure unit tests cover deterministic selection, version
  constraints and reviewed closure identities using fixtures. Real Nix metadata
  and closure observation with a live store remains **NOT_TESTED**.
- `native/tests/environment_builder_parity.rs` covers exact descriptor,
  self-test, receipt, disk, JSON and SBOM wire shapes against frozen golden
  files.

The 2026-11-25 cutover run passed 78 `environment_builder::` tests, the three
affected planning suites (47 tests) and 10 parity tests; the host-script tests
passed 11/11. Those results are author-run development evidence, not independent
acceptance. The remaining host-script tests and the manual
`environment-check-reproduce.sh` harness are not part of
`scripts/ci/quality-harness.sh`; adding them to an existing lane is a separate,
concrete CI change and is not claimed here.

Diagnostics keep the failure cause visible: `stderr` is retained as a bounded
head **and** tail separated by an explicit truncation marker, and the typed
failure names the last `error:` line with a payload (never a warning that merely
contains the word). `stdout` remains the data channel; a truncated document is
rejected even when its retained prefix is valid JSON. This does not copy raw
`stdout`, secrets, prompts or source bodies into telemetry, and it adds no new
endpoint, log artifact or durability promise.

A signal is not automatically a resource limit. `SIGKILL` is
`ENVIRONMENT_RESOURCE_LIMIT` only with a cgroup `oom_kill` increment;
`SIGKILL` without that evidence, `SIGTERM`, `SIGSEGV`, `SIGABRT` and unknown
signals are `ENVIRONMENT_BUILD_FAILED` with the signal and never a licence
conclusion. The persistent cache is purged only for a storage/cache
over-budget or a proven cache/filesystem failure, not for a memory OOM, crash
or cancellation.

The closure licence audit does not evaluate the whole nixpkgs attribute set in
one Nix process. It evaluates the nested sets implied by the selected plan
packages first, then traverses top-level attributes in bounded 1,000-name
batches. The measured full traversal exhausted 4 GiB and even 8 GiB and was
OOM-killed; the batched path resolved a real `util-linux-minimal` closure under
the 4 GiB budget with `oom_kill=0`. The plan's `timeoutSecs` remains a
per-operation timeout; the broker and Core do not turn it into an aggregate
request/run deadline. An unresolved path remains a fail-closed licence blocker.

Unversioned substrate identities (`stdenv-linux`, the
`update-autotools-gnu-config-scripts-hook`) are not matched by name or suffix.
Their factual origin comes from the reviewed data asset
`deploy/environment-builder/policy/source_license_origins.json`, which the builder loads and
Core compiles in; the builder is transport/capture, Core remains the authority.
The asset binds the exact derivation, store path, NAR hash, pinned source,
`COPYING` bytes, per-input source pairs and reconstructed output NAR (which must
equal the output NAR itself), and its entries are admitted only when they equal
a signed identity-facts fact of the same environment under the same signed
challenge pin. See
[environment-plan §7.5](../contracts/environment-plan.md). It is evidence
binding, never an allowlist or a licence grant; transitive components keep their
separate inventory entries.

The
final `deploy/environment-builder/Containerfile` image was built and exercised
under the unique WP1-B evidence tag
`localhost/software-factory-environment-builder:wp1b-340fa54-r3`
(`sha256:8f7693fc…`): descriptor/self-test, typed failures, a real
Node+Playwright build/check, a real Rust build/check, a warm repeat with the
same output digest and a real-closure SBOM. That run used the former Python
entrypoint; the 2026-11-25 Rust image was separately validated for
`descriptor`/`self-test` parity and wrapper `descriptor` only. The receipt is
bound to the exact image digest. The shared `:dev` tag is owned by the WP1-C Compose bundle; the
final Compose rebuild of the same Containerfile must be validated under its own
digest. The separate
`deploy/factory-browser/Containerfile` Chromium launch, registry publication,
Compose/runtime-broker invocation and independent acceptance remain
**NOT_TESTED**. See the evidence record for exact hashes and durations.

## 7. Rust cutover status and limits

The Rust builder is the image entrypoint since 2026-11-25. The migration record
is [environment builder Rust action](../implementation/environment-builder-rust-action.md).
The Rust CLI implements `descriptor`, `self-test`, `resolve`, `build`, `fetch`
and `check`; the image is built from the same `factory-native` crate and the
retired Python package is not part of the image or the tracked tree.

Author-run cutover evidence:

- image `localhost/software-factory-environment-builder:cutover-95e6e173`
  (final product tag; byte-identical to the integration-built `c0b9e3f5` image
  because the delta is docs-only), image ID
  `sha256:2d0144c9858d34298e9da7de37ab63843785c4787b6dc97b278b9ae92488b9a9`;
- `descriptor` and `self-test` returned byte-identical JSON from the Rust
  entrypoint and the former Python reference under the same
  `FACTORY_ENVIRONMENT_BUILDER_*` environment;
- `scripts/environment-builder.sh descriptor` with the new image and its image
  ID as the digest returned the same ready descriptor;
- the image contains `/usr/local/bin/factory-environment-builder`, no
  `/opt/factory-environment-builder` package and no importable
  `environment_builder` module;
- the Rust `environment_builder::` tests (78), the affected planning suites
  (47) and the parity suite (10) passed in the container-native dev image; the
  remaining host-script tests passed 11/11.

Limits, not acceptance claims:

- Real Nix/devenv `resolve`, `build`, `fetch` and `check` with the new image
  were **NOT_TESTED** in this cutover. The last real Nix build/check evidence
  belongs to the former Python entrypoint.
- The Compose builder-bundle export and broker `podman import` path was updated
  to the new entrypoint and compile-checked, but a full Compose export/import
  and environment run was **NOT_TESTED** in this cutover.
- The Python builder sampled disk during a child process and killed it after
  three consecutive over-budget or incomplete samples. The Rust builder
  measures after each bounded command and at phase boundaries; it does not yet
  run the continuous background sampler. A single long command can therefore
  exceed the bound between samples. The wrapper's pre/post checks still fail
  the phase closed.
- The parity reference lived only in `/tmp/opencode` for this run. It is not
  tracked and is not a second runtime.
- These results are implementer evidence. Independent verification, the
  Quality Gate, PR/merge and deployment remain separate and are not claimed.
