# Environment builder Rust migration — Action and first slice

**Status:** cutover applied 2026-11-25. The Rust `factory-environment-builder`
is the builder image entrypoint; the Python `entrypoint.py` and
`environment_builder/` package were removed from the tracked tree. Sections 1–7
preserve the first-slice record and are historical where they say Python remains
authoritative. This is implementer evidence, not acceptance, independent
verification or Quality Gate approval.
**Owner authorization:** the Product Owner directed the port and, on
2026-11-25, authorized the image entrypoint cutover, real wrapper/image parity
and removal of the legacy Python implementation.
**Candidate:** the exact code SHA is delivered in the handoff prompt. Review
must bind to that exact SHA (independent reviewer assigned by Root, not the
author); this document cannot embed its own commit identity.
**Security:** `TRUSTED_LOCAL`. The builder is not isolation certification.

## 0. Cutover applied (2026-11-25)

Changes in the cutover delivery:

- `deploy/environment-builder/Containerfile` builds
  `factory-native --bin factory-environment-builder` with the pinned Rust 1.90.0
  toolchain in a discarded `rust-build` stage and installs the binary at
  `/usr/local/bin/factory-environment-builder`; that path is the image
  `ENTRYPOINT`.
- The policy JSON assets moved from
  `deploy/environment-builder/environment_builder/` to
  `deploy/environment-builder/policy/`; all `include_str!` users, `deploy/Containerfile`
  and `deploy/Containerfile.core` follow the new path.
- `deploy/environment-builder/entrypoint.py`, the Python
  `environment_builder/` package and the Python builder tests were deleted.
  `native/fixtures/environment-builder/generate.py` was deleted; the generated
  fixtures are frozen golden files. The host-script tests `test_paths.py`,
  `test_wrapper.py` and `test_disk.py` remain.
- `scripts/environment-builder-real-*-smoke.sh` now invoke the Rust binary
  instead of the deleted Python entrypoint and run rootless without
  `--privileged`/`label=disable` (historical privileged probe results are not
  rootless evidence; a host that needs privilege flags is `BLOCKED`). The
  `scripts/environment-check-reproduce.sh` harness is retained as
  `ACTIVE-MANUAL`: it exercises the legacy Python functions when a
  `FACTORY_ENVIRONMENT_BUILDER_PYTHON_REF` is supplied and otherwise reproduces
  the same copy-and-run contract against the current image. The Rust staging
  test is not its substitute.
- The runtime broker's environment-builder `podman import` entrypoint now
  points at `/usr/local/bin/factory-environment-builder`.
- The Core image build was revalidated because it compiles the same moved policy
  assets: `.containerignore` now re-includes `deploy/evidence` (needed by
  `native/src/bin/core.rs`) and `deploy/Containerfile.core` copies it.

Author-run evidence:

| Check | Result |
|---|---|
| `descriptor` Rust vs former Python reference, same environment | byte-identical JSON, `READY` |
| `self-test` Rust vs former Python reference, same environment | byte-identical JSON, `nixVersion=2.28.3`, `devenvVersion=1.11.2` |
| `scripts/environment-builder.sh descriptor` with the new image | PASS |
| Rust `environment_builder::` tests | 78 passed (includes check exit/streams, cwd, timeout, offline and workspace-copy doubles) |
| Affected planning suites (`license_policy`, `license_decision`, `identity_facts`) | 47 passed |
| `native/tests/environment_builder_parity.rs` | 10 passed |
| Remaining host-script tests | 11 passed |
| Image inspect / negative import | binary entrypoint present; no `/opt/factory-environment-builder` and no importable Python package |

Image: `localhost/software-factory-environment-builder:cutover-95e6e173`
(final product tag; byte-identical to the integration-built `c0b9e3f5` image
because the delta is docs-only), image ID
`sha256:2d0144c9858d34298e9da7de37ab63843785c4787b6dc97b278b9ae92488b9a9`.

Limits:

- Real Nix/devenv `resolve`, `build`, `fetch` and `check` in the new image were
  **NOT_TESTED**; the last real Nix build/check evidence used the Python
  entrypoint.
- The Compose builder-bundle export, broker `podman import` and a full
  environment run were **NOT_TESTED**; the entrypoint change is compile-checked
  only.
- The continuous in-process disk sampler is not ported. The Rust builder checks
  disk after each bounded command and at phase boundaries; a single long
  command can exceed the bound between samples.
- No independent review, Quality Gate, PR, merge or deployment is claimed.

## 1. Scope and non-negotiable boundaries (historical first slice)

This action ports the existing Python environment builder to Rust **without
reinterpreting behavior**. The source of truth for behavior is, in order:

1. (Historical reference, now retired) `deploy/environment-builder/environment_builder/*.py`
   and its tests;
2. `scripts/environment-builder*.sh`/`*.py`;
3. `docs/contracts/environment-plan.md` and the typed
   `native/src/planning/environment.rs` values;
4. `docs/engineering/environment-builder.md`.

Rules:

- Port existing validation, codes, bounds, canonical hashing and guard
  semantics exactly. Do not redesign licence, HMAC, canonical-hash or guard
  decisions in Rust.
- Core remains the authority for `EnvironmentPlan`, `EnvironmentSpec`,
  authorization, licences, budgets and acceptance. The builder never grants
  authority.
- (Historical first-slice constraint, superseded by the Owner-authorized
  2026-11-25 cutover.) Do not delete the Python implementation, change the image
  entrypoint or change Compose until Rust behavior parity is proven and
  independently reviewed. The Rust binary is isolated; it is not a second
  permanent runtime.
- Do not touch `core.rs`, the database/environment persistence code, the
  existing worktree 98 branch, the contract versions or the frozen spec.
- No host-only runtime dependency, host socket, host network, privileged
  container or real product image build in this slice.
- A new policy boundary that cannot be resolved from the existing rules is a
  STOP for that part only; independent work may continue.

## 2. Command and protocol inventory

The former Python CLI was
`deploy/environment-builder/environment_builder/cli.py` with `entrypoint.py`;
both are retired. The current image entrypoint is
`/usr/local/bin/factory-environment-builder`; the host wrapper remains
`scripts/environment-builder.sh`.

| Command | Python behavior | Rust first-slice status | Notes |
|---|---|---|---|
| `descriptor` | Read image/digest/platform/policy env; `READY` only with image and digest | **IMPLEMENTED** | Exact wire shape preserved; unit + Python golden fixture |
| `self-test` | Descriptor + `nix --version` + `devenv --version` | **IMPLEMENTED** | Deterministic shape; real tool probe requires the builder image (`NOT_TESTED` here) |
| `resolve` | Lock and realize a generated environment | **IMPLEMENTED (source)** | Real Nix lock/realize execution is `NOT_TESTED` outside the builder image |
| `build` / `fetch` | Validate, fetch/build, emit receipt/SBOM/closure | **IMPLEMENTED (source)** | Rust is the image entrypoint since the 2026-11-25 cutover |
| `check` | Re-realize and execute one `SpecCheck` | **IMPLEMENTED (source)** | Real execution is `NOT_TESTED` outside the builder image |
| Wrapper `descriptor/build/fetch/check` | Rootless Podman wrapper, path/network/disk policy | **NOT_PORTED in Rust** | Shell wrapper remains unchanged |
| Request envelope | Read JSON, schema version, workspace/run directory | **IMPLEMENTED** | `spec`/`plan` remain JSON until the validation slice |
| Path policy | `environment-builder-path-policy.py` | **IMPLEMENTED helper** | Cache base/cache/child/workspace parity tests |
| Disk accounting | `disk.py` `du -skc` parse/budget | **IMPLEMENTED helper** | Incomplete scan fails closed; runtime sampler deferred |
| Disk cleanup | `environment-builder-disk-policy.py` | **IMPLEMENTED helper** | Purge success artifacts and write typed failure |
| Receipt/attestation | `receipt.py` | **IMPLEMENTED** | Mount/cgroup/route observation and typed receipt |
| Policy validation | `policy.py` | **IMPLEMENTED (source)** | Unit/parity covered; Core/frozen rules remain authoritative |
| Nix execution | `nix.py` | **IMPLEMENTED (source)** | Bounded runner; real Nix execution `NOT_TESTED` |
| SBOM | `sbom.py` | **IMPLEMENTED (source)** | Unique `bom-ref` contract; parity fixtures generated from Python |
| Licence decision/policy | `license_decision.py`, `license_policy.py` | **IMPLEMENTED (source)** | Factory policy remains the only authority |

## 3. Path, module and fixture matrix

| Concern | Former Python source (retired) | Rust path | Status |
|---|---|---|---|
| Module root | `environment_builder/__init__.py` | `native/src/environment_builder/mod.rs` | Implemented |
| CLI commands | `cli.py` | `native/src/environment_builder/cli.rs`, `request.rs` | Implemented: `descriptor`, `self-test`, `resolve`, `build`, `fetch`, `check`; real Nix execution `NOT_TESTED` |
| Binary | `entrypoint.py` (retired) | `native/src/bin/environment_builder.rs` | Installed as image entrypoint `/usr/local/bin/factory-environment-builder` since 2026-11-25 |
| Request parsing | `cli.py` | `environment_builder/request.rs` | Implemented |
| Deterministic helpers | `util.py` | `environment_builder/util.rs` | Implemented |
| Path policy | `scripts/environment-builder-path-policy.py` | `environment_builder/path.rs` | Implemented |
| Disk policy | `disk.py`, `scripts/environment-builder-disk-policy.py` | `environment_builder/disk.rs` | Implemented accounting/cleanup; monitor deferred |
| Receipt/attestation | `receipt.py` | `environment_builder/receipt.rs` | Implemented |
| Process capture | `nix.py` bounded readers | `environment_builder/process.rs` | Implemented helper |
| Policy validation | `policy.py` | `environment_builder/policy.rs` | Implemented (source port) |
| Nix/devenv runner | `nix.py` | `environment_builder/nix.rs` | Implemented (source port; real execution `NOT_TESTED`) |
| SBOM | `sbom.py` | `environment_builder/sbom.rs` | Implemented (source port; unique `bom-ref` contract) |
| Licence policy/decisions | `license_*.py` | `environment_builder/policy.rs` (delegates to Core policy) | Implemented (source port) |
| Golden fixtures | — | `native/fixtures/environment-builder/` | Frozen Python-generated golden files; `generate.py` removed |
| Parity tests | Former Python builder tests (retired) | `native/tests/environment_builder_parity.rs` + module tests | Development evidence, not independent acceptance |

## 4. Crate evaluation (SBOM and licence slices)

The first slice adds **no new crate**. Existing workspace crates already cover
SHA-256, canonical JSON, regex, time, UUIDs and libc.

The SBOM/licence slice must evaluate, against current fixtures and contracts:

| Candidate | Version observed | Intended use | Decision gate |
|---|---|---|---|
| `cyclonedx-bom` | `0.9.0` | Build/serialize deterministic CycloneDX 1.5 documents | Must reproduce the current `sbom.cdx.json` shape, dependency graph, hashes and sorted output; otherwise keep the existing deterministic serializer |
| `spdx` | `0.13.6` | Parse/validate SPDX licence expressions | Must match `validate_license_expression` and the closure catalogue exactly; it may not replace the reviewed licence policy |
| `serde-spdx` | `0.10.0` | Optional SPDX document model | Only if an SPDX document is actually required; not selected now |

Not selected: `cargo-license`, `feluda` and similar tools. They inspect Cargo
dependencies, not the Nix/devenv closure, and are build-time utilities rather
than builder runtime dependencies.

**Hard rule:** no crate may decide allow/deny, unfree, owner override, unknown
licence, attribution or blocker precedence. Those remain Factory code and Core
policy. The Nix closure catalogue, identity facts and source-origin evidence are
not a universal SPDX parser input. A crate is adopted only when Python fixture
parity and the current contract are both reproduced.

### `cyclonedx-bom` 0.9.0 concrete incompatibilities (evaluated 2026-11-24)

The crate was inspected at `cyclonedx-bom 0.9.0` (published 2026-11-06). It is
not adopted for the frozen SBOM. The specific gaps are:

- `Bom` fields are `version: u32`, `serial_number: Option<UrnUuid>`,
  `metadata: Option<Metadata>`, `components: Option<Components>` and
  `spec_version: SpecVersion`. `Bom::default()` creates a **random** serial;
  the frozen contract uses the deterministic UUIDv5
  `uuid5(NAMESPACE_URL, "software-factory:environment:<specSha256>")`. An
  adapter would have to construct `UrnUuid` from that exact UUID.
- `Component` fields relevant to this contract are `component_type:
  Classification`, `name: NormalizedString`, `version:
  Option<NormalizedString>`, `scope: Option<Scope>`, `hashes: Option<Hashes>`,
  `licenses: Option<Licenses>`, `properties: Option<Properties>` and
  `bom_ref: Option<String>`.
- The frozen contract represents `NOASSERTION` as `"licenses": []` plus
  `factory:license-status=NOASSERTION`. The crate type is
  `Option<Licenses>` with its own validation; whether `Some(empty)` is accepted
  and serializes as `[]` is not proven. A generic `LicenseChoice` default would
  emit a different value.
- Substrate versions contain spaces (`"pinned by builder receipt"`). The crate
  stores them in `NormalizedString`; byte-preserving normalization must be
  proven before adoption.
- `Metadata`/`Tools` use the crate's own type shape, which must be checked
  against the frozen `metadata.tools: {"components": [...]}` object. The crate
  also owns timestamp formatting.
- `Bom::output_as_json` controls key order and indentation. The frozen contract
  is Python `json.dumps(..., indent=2, sort_keys=True) + "\n"`; an adapter would
  have to build the crate value, convert it back to `serde_json::Value` and
  re-serialize through the existing sorted writer. That adapter is not
  implemented because the `Licenses`/`NormalizedString`/`Tools` gaps are not
  proven byte-preserving.

`spdx 0.13.6` is not used as a second policy parser. Core's
`planning::license_policy` is the existing reviewed evaluator; a second SPDX
parser could disagree with its legacy policy precedence. The deterministic
serializer is retained with this concrete incompatibility evidence, not merely
because "the shape changes". A byte-diff trial adapter is still required before
this rejection is durable: it must set `UrnUuid` from the exact UUIDv5, prove
`Licenses`/`NOASSERTION` and `NormalizedString` preserve bytes, reproduce the
`Metadata/Tools` shape and re-serialize through the sorted writer. That trial is
`NOT_TESTED`.

### Inherited SBOM `bom-ref` duplicate (contract decision required)

The Python builder and the Rust parity port emit the selected package and its
transitive closure entry with the same `bom-ref`:

```text
components[?].bom-ref == "pkg:nodejs@22.20.0"   # required and excluded
```

CycloneDX 1.5 requires `bom-ref` to be unique. This was an inherited defect, not
something parity made valid. The original narrow proposal was to keep the
selected component `pkg:<name>@<version>` and give the transitive closure
component a scope-qualified ref `pkg:<name>@<version>#excluded`. Independent
review showed that this only fixed the selected/closure pair, so the applied
contract below generalises it. Current reproduction of the fixed contract:
`native/tests/environment_builder_parity.rs::sbom_golden_has_unique_bom_refs`,
`sbom::tests::bom_refs_are_disambiguated_deterministically`,
`sbom::tests::bom_refs_avoid_natural_suffix_collisions`,
`sbom::tests::build_sbom_disambiguates_required_and_closure_collisions`, and
`sbom::duplicate_bom_refs`.

**Applied 2026-11-25 (coordinator round, pending independent review):** the
contract above is now implemented in both builders with a total, deterministic
identity instead of a narrow suffix:

- The base ref is `pkg:<name>@<version>` for `required` components and
  `pkg:<name>@<version>#excluded` for `excluded` ones.
- After all components are built, `_disambiguate_bom_refs` / `disambiguate_bom_refs`
  group them by base ref. Every natural base is reserved before any suffix is
  assigned, so a component whose natural base already looks like a generated
  suffix (`pkg:a@1#2`) cannot collide with one. When a base repeats, the first
  member in canonical order (canonical JSON without `bom-ref`) keeps it and
  later members receive the first free fragment suffix: `#2`, `#3`, … for
  required bases, `#excluded-2`, `#excluded-3`, … for excluded bases. This
  covers the selected/closure pair, one package declared both as package and
  browser, two or more store paths with the same name/version, and makes
  identical objects differ by `bom-ref`.
- No `purl` is emitted by either builder for these components: the Python
  `_component(purl=...)` parameter is never passed by `build_sbom`, and Rust has
  no such field. `bom-ref` is therefore opaque, not a purl; consumers that
  parsed it as a purl were already outside the contract.
- `spec.sbomSha256` is the canonical hash of `licenseInventory.entries`, not of
  the CycloneDX document, so the frozen binding is unchanged. The informational
  `cycloneDxDocumentSha256` in `sbom-digest.json`/`builder-evidence.json` does
  change, as expected; it is recorded but not compared.

Evidence: `native/fixtures/environment-builder/sbom.succeeded.json` was
regenerated (at the time) by `native/fixtures/environment-builder/generate.py`
and changed exactly one line for the documented pair; the generator is now
removed and the fixture is frozen. The Rust `environment_builder::sbom` and
parity suites pass with an isolated target; the retired Python suite is not a
current oracle. Known limits: the
`duplicate_bom_refs` helper only inspects top-level `components` (CycloneDX
uniqueness is document-wide), and byte-exact document binding to the receipt is
not implemented. This is a source decision with unit/parity evidence, not
Quality Gate approval.

## 5. First-slice implementation (historical, superseded by §0)

The list below is the 2026-11-24 first-slice record. All six commands are now
implemented in Rust and the cutover is applied; real Nix execution remains
`NOT_TESTED`.

Implemented and unit-tested:

- `descriptor` and `self-test` CLI with the exact Python wire shape.
- Request envelope parsing (object check, `schemaVersion = 1`, absolute
  workspace/run directory, directory creation).
- Python-compatible compact and pretty JSON, redaction, SHA-256 predicates,
  child-environment allowlist and UUID/RFC3339 helpers.
- Path policy: cache base, cache, child and workspace checks after
  realpath-style resolution; `..`, protected components and symlink escapes
  rejected.
- Disk: `du -skc` complete-document parsing, normalized path set, pre/post
  budget check, typed failure record and success-artifact purge.
- Receipt: exact spec binding, SBOM fallback, sandbox attestation from
  `/proc/self/mountinfo`, cgroup bounds, default-route and host-socket
  observation, named-volume and nested-VFS source checks.
- Bounded child-process capture with head/tail stderr retention and process-group
  termination.

Deliberately not implemented in that first slice (now superseded):

- `resolve`, `build`, `fetch`, `check` — all are implemented in Rust; only real
  Nix/devenv execution is `NOT_TESTED`.
- `policy.py` validation, Nix/devenv execution, SBOM generation and licence
  decisions — ported to Rust with deterministic tests; real Nix observation is
  `NOT_TESTED`.
- The background disk monitor used by the Nix runner.
- (Historical first slice) The host wrapper in Rust and any Compose/image
  entrypoint change. The 2026-11-25 cutover changed the image entrypoint with
  Owner authorization; the host wrapper remains shell.

## 6. Exact risks

| Risk | Effect | Mitigation in this slice |
|---|---|---|
| `spec`/`plan` remain JSON at the builder boundary | A malformed request could reach execution | Rust policy validation runs before execution and fails closed; real Nix build/check remains `NOT_TESTED` after the Owner-authorized cutover |
| Realpath parity for exotic non-existent symlink tails | A path could be classified differently | Existing-symlink and `..` negative tests; Compose parity remains required |
| Continuous disk monitor not ported | A long child could exceed the bound between samples | Cutover applied with pre/post and after-command checks; the continuous sampler remains unported and is a documented limit |
| `du` output parsing | Incomplete scan could be treated as success | Any malformed/missing/extra/negative row returns incomplete and fails closed |
| Mount attestation is local observation | Not provenance | Broker inspection remains authoritative; no claim is upgraded |
| SBOM/licence crate divergence | Contract drift or a policy bypass | Crate adoption gated on fixture parity; policy stays in Factory code |
| Python/Rust behavior drift | Two builders disagree during migration | Golden fixtures from Python; the Owner-authorized cutover is applied and real parity covers descriptor/self-test; independent review remains pending |
| Host compiler run is not evidence | False acceptance | The host run below is labelled development-only; Compose and reviewer evidence are still required |
| Accidental second runtime | Compose ambiguity | First slice kept the Python entrypoint; the 2026-11-25 cutover makes the Rust binary the single image entrypoint |

## 7. Verification status (historical first slice)

| Check | Result | Evidence |
|---|---|---|
| `cargo check` (host) | **HOST_DEVELOPMENT_ONLY: passed** | `cargo check -p factory-native --bin factory-environment-builder` after the code was written; not Compose evidence |
| Unit/parity tests (host, first run) | **43 passed, 3 failed assertions** | Failures were test-expectation mistakes (du column order, stderr limit, disk limit); fixed after the run |
| Unit/parity tests after fixes | **SUPERSEDED BY §0** | Historical first-slice entry; the Rust suites now pass (see §0) |
| Compose dev build/test | **NOT_TESTED** | Heavy window occupied by suite 98 at the time of this slice |
| Real Nix/devenv build | **NOT_TESTED** | Out of the first slice and not re-run in the 2026-11-25 cutover |
| RO89 review findings | **CODE_FIXED, NOT_TESTED** | Recursive sorted JSON with exact-byte descriptor/receipt/hash tests; bounded reader shutdown with a child-holds-pipe test; Core constants used as the single source |
| Independent review | **PENDING exact SHA** | Root-assigned reviewer; author PASS is not review |
| Cutover / Python removal | **APPLIED 2026-11-25** | Rust binary is the image entrypoint; Python package, its tests and generator removed. Implementer evidence; independent review pending. |

## 8. Test-expectation corrections (no oracle weakening)

The first host test run had three failures. All three were incorrect test
expectations; production behavior was not changed to satisfy them.

| Test | Original expectation | Correction | Why this does not weaken the oracle |
|---|---|---|---|
| `disk::parse_du_requires_total_and_every_expected_path` | Fed `PATH<TAB>SIZE` rows | Feed `SIZE<TAB>PATH`, the real `du -skc` shape | The parser still requires a total, every expected path, no extra path, no negative count and no malformed row. Only the fixture data was wrong. |
| `disk::failure_record_matches_the_python_shape` | 2048 bytes against a 1 MiB bound expected `exceeded=true` | Use 2 MiB against the same 1 MiB bound | The assertion still requires `exceeded=true`; the corrected input actually exceeds the bound. The predicate was not relaxed. |
| `process::stderr_tail_is_kept_with_the_marker` | 8 bytes against a 32-byte limit expected truncation | Use >128 bytes against a 128-byte limit | The assertion still requires `stderr_truncated` and a retained `TAIL`; the corrected input actually crosses the limit. |

No assertion was removed, inverted or made permissive. The three fixes are in
the code commit delivered for review; the Compose rerun below is still required
before claiming they pass. RO89 independently confirmed they do not weaken the
oracle.

## 9. Prepared Compose dev focused check (NOT EXECUTED)

Do not run this until Root releases the reserved window. It is deliberately
narrow: format, strict Clippy for the new library/binary/parity test, the
`environment_builder` unit tests and the parity integration test only. It does
not run the full workspace, Office, Nix, Compose product services or the builder
image. It never builds the development image; the existing image is a
precondition.

**Identity binding:** the run executes the current HEAD and records its SHA
before and inside the container. It does not hardcode a SHA, so a later
docs-only commit cannot make the assertion stale, and it never relabels one
commit as another. The RO89-reviewed first slice `b3022a73` must be an ancestor;
the new HEAD contains the review fixes and is the candidate the reviewer must
bind to.

```bash
set -euo pipefail
BASE_SHA=b3022a7338110e3274f9fa9d201e9e0a34aba74e
HEAD_SHA=$(git rev-parse HEAD)
PROJECT="sf-builder-${HEAD_SHA:0:12}"
ART="/tmp/opencode/builder-rust-${HEAD_SHA:0:12}"
IMAGE=software-factory-dev:local
mkdir -p "$ART"

# 0. Existing image only. Never build here.
podman image exists "$IMAGE"
podman image inspect --format '{{.Id}}' "$IMAGE" | tee "$ART/image-id.txt"
git status --porcelain=v1 | tee "$ART/git-status.txt"
test ! -s "$ART/git-status.txt"

# 1. Record the exact candidate and its ancestry. No source relabelling.
git merge-base --is-ancestor "$BASE_SHA" "$HEAD_SHA"
printf '%s\n' "$BASE_SHA" > "$ART/base-sha.txt"
printf '%s\n' "$HEAD_SHA" > "$ART/head-sha.txt"
git log -1 --format='%H %s' "$HEAD_SHA" | tee "$ART/head-subject.txt"
git diff --stat "$BASE_SHA..$HEAD_SHA" | tee "$ART/diff-stat.txt"
NATIVE_TREE=$(git rev-parse "$HEAD_SHA:native")
printf '%s\n' "$NATIVE_TREE" | tee "$ART/native-tree.txt"
sha256sum native/fixtures/environment-builder/*.json | tee "$ART/fixtures.sha256"

# 2. Bounded, uncommitted resource override.
cat > "$ART/compose.resources.yaml" <<'YAML'
services:
  dev:
    cpus: 4
    mem_limit: 8g
    pids_limit: 2048
YAML

# 3. Exact focused checks in the existing dev image.
set +e
PODMAN_COMPOSE_PROVIDER=/usr/bin/podman-compose \
podman compose -p "$PROJECT" \
  -f compose.yaml -f compose.dev.yaml -f "$ART/compose.resources.yaml" \
  run --rm --no-deps dev sh -c "
    set -eu
    test \"\$(git -c safe.directory=/workspaces/software-factory rev-parse HEAD)\" = \"$HEAD_SHA\"
    test \"\$(git -c safe.directory=/workspaces/software-factory rev-parse HEAD:native)\" = \"$NATIVE_TREE\"
    cargo fmt --all -- --check
    cargo clippy --locked -p factory-native --lib --bin factory-environment-builder \
      --test environment_builder_parity -- -D warnings
    cargo test --locked -p factory-native --lib environment_builder::
    cargo test --locked -p factory-native --test environment_builder_parity
  " 2>&1 | tee "$ART/compose-focused.log"
STATUS=${PIPESTATUS[0]}
set -e
printf '%s\n' "$STATUS" > "$ART/compose-focused.exit"
exit "$STATUS"
```

Prepared properties:

- Unique Compose project: `sf-builder-<first 12 of the actual HEAD>` (separate
  from suite 98 and other worktrees).
- Bounded resources in an uncommitted `/tmp/opencode` override: 4 CPUs, 8 GiB
  memory, 2048 PIDs. If the local `podman-compose` rejects any key, stop and ask
  Root; do not silently drop the limit.
- Existing `software-factory-dev:local` only; no `build`, no product image.
- Expected cold target volume because the project name is unique. This is a
  dependency compile, not a full-workspace test; report the duration.
- Artifact directory: `/tmp/opencode/builder-rust-<first 12 of the actual
  HEAD>/` with `base-sha.txt`, `head-sha.txt`, `head-subject.txt`,
  `native-tree.txt`, `diff-stat.txt`, `fixtures.sha256`, `image-id.txt`,
  `git-status.txt`, `compose-focused.log` and `compose-focused.exit`.
- The container asserts its own `HEAD` equals the computed `HEAD_SHA` and its
  `HEAD:native` tree hash equals the recorded value. The recorded `HEAD_SHA` is
  the candidate to review; it is not relabelled as `b3022a73`.
- If the `.git` metadata is unavailable inside the container, stop. Use a
  `git archive` tree of the exact commit plus an external SHA-256 manifest
  instead; do not assert or invent a HEAD.
- No host `cargo`, no `cargo xtask check-container`, no `cargo build --workspace`,
  no product Compose stack and no Nix/devenv build.

## 10. Handoff

**Historical first-slice handoff:** the paragraphs below describe the state
before the 2026-11-25 cutover. Current status is §0.

**Ported commands:** `descriptor`, `self-test` (Rust CLI), plus request/path/
disk/receipt helpers.

**Pending at that time:** `resolve`, `build`, `fetch`, `check`; the shell wrapper;
policy validation; Nix/devenv execution; SBOM; licence decision/policy;
resolution; background disk monitor; wrapper cleanup parity.

**Recommended next slice order (historical):**

1. `policy.py` request/spec/plan validation and exact blocker parity.
2. `nix.py` bounded execution, environment and workspace preparation.
3. `build`/`fetch`/`check` receipts and artifact writing.
4. SBOM/licence crates after fixture evaluation; keep Factory policy.
5. Wrapper port and full Compose parity.
6. Only then propose image entrypoint cutover; delete Python only after
   independently reviewed equivalence.

**Review note:** deliver the exact candidate SHA and this document to the
Root-assigned independent reviewer. The Owner authorized the 2026-11-25
cutover; independent review, the Quality Gate, merge and deployment remain
separate and are not claimed.
