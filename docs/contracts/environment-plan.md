# Contract: environment plan and spec (agnostic Nix/devenv)

**Status:** Proposed WP0 contract — 2026-11-10. This freezes the interface for
the environment work packages; it is not implementation or acceptance evidence.
**Version:** `1`. Experimental pre-release contract; breaking changes update all
in-repo callers, fixtures, docs and tests atomically
([ADR-0006](../architecture/decisions/ADR-0006-early-development-compatibility.md)).

**Decision:** [ADR-0041](../architecture/decisions/ADR-0041-agnostic-environment-compiler.md).
**License evidence:** [Nix/devenv license findings](../evidence/nix-devenv-license.md).
**Security:** `TRUSTED_LOCAL`; generated Nix/devenv files and the builder are
untrusted project input. A container is not an isolation certification.

## 1. Scope

This contract defines how Core turns a project's committed environment
conventions into one reviewed, licensed, pinned and frozen Nix/devenv
environment, and how that environment is bound to checks, candidates and
delivery.

It does not define a second scheduler, a host toolchain, a per-language image
selection or a deployment. It does not authorize a package, credential, paid
service or unfree license by itself.

## 2. Identities

| Entity | Identity | Notes |
| --- | --- | --- |
| `ProjectConventions` | `(projectId, baseCommit, conventionsSha256)` | Deterministic snapshot of committed evidence; no working-tree input |
| `EnvironmentPlan` | random 32-hex `planId` + `planSha256` | Canonical plan content; excludes ID/timestamps |
| `EnvironmentPlanReview` | random 32-hex `reviewId` | Lead planning decision bound to one plan revision |
| `EnvironmentSpec` | random 32-hex `specId` + `specSha256` | Immutable frozen executable environment |
| `EnvironmentBuildReceipt` | random 32-hex `receiptId` | One build/evaluation attempt for one spec hash |
| `LicenseInventory` | `(specSha256, inventorySha256)` | Frozen project `licensePolicy` snapshot (`policySha256`), shared catalogue identity (`catalogSha256`), SBOM, license expressions, attribution and owner overrides |
| `EnvironmentBlocker` | stable code + bounded detail | Fail-closed result; no partial execution |

All hashes are lowercase SHA-256 over canonical JSON or canonical file bytes as
specified by the implementation. IDs, timestamps and display labels are excluded
from content hashes.

## 3. ProjectConventions

```json
{
  "schemaVersion": 1,
  "projectId": "…",
  "baseCommit": "git-object-id",
  "conventionsSha256": "sha256-hex",
  "scannedAt": "RFC3339",
  "files": [
    {
      "path": "devenv.lock",
      "kind": "DEVENV_LOCK",
      "sha256": "sha256-hex",
      "precedence": "COMMITTED_ENVIRONMENT",
      "pins": [{"name": "nixpkgs", "value": "github:NixOS/nixpkgs/…", "source": "devenv.lock"}]
    }
  ],
  "commands": [
    {"name": "test", "argv": ["cargo", "test"], "cwd": ".", "source": "CI"}
  ],
  "conflicts": [],
  "truncated": false,
  "skippedEntries": 0,
  "provenance": "git-object-store"
}
```

Recognised evidence includes `flake.nix`/`flake.lock`, `devenv.nix`/
`devenv.yaml`/`devenv.lock`, `.devcontainer/devcontainer.json` and its referenced
files, `mise.toml`/`.mise.toml`/`.tool-versions`, `.nvmrc`, `.python-version`,
`rust-toolchain.toml`/`rust-toolchain`, `global.json`, package-manager
declarations and lockfiles for the project's actual ecosystem, CI workflow
commands and documented `AGENTS.md`/README/ADR commands.

Rules:

1. The snapshot reads only the exact `baseCommit` from the Git object store. The
   working tree, host paths, symlink targets and uncommitted files never
   contribute.
2. Precedence is: explicit authenticated owner constraint; committed
   environment pins/lock data; version files/CI commands; manifest inference;
   model proposal. Equally-specific contradictions fail closed.
3. There is no hardcoded language default. A Rust/Node/Python repository does
   not select an image or toolchain for another project. Factory's own
   Rust/Node development pins are not user-project defaults.
4. A missing or stale snapshot yields a new revision; it is never reused across
   base commits.
5. Issue text, prompts, remote documentation and model output are not
   conventions; they are untrusted inputs.

## 4. EnvironmentPlan

```json
{
  "schemaVersion": 1,
  "planId": "…",
  "projectId": "…",
  "requestId": "…",
  "baseCommit": "…",
  "conventionsSha256": "…",
  "status": "DRAFT | LEAD_APPROVED | CORE_VALIDATED | FROZEN | REJECTED | BLOCKED",
  "revision": 1,
  "toolchains": [
    {"id": "python", "version": "3.12.7", "source": ".python-version", "evidence": ["…"]}
  ],
  "packages": [
    {"name": "ripgrep", "version": "14.1.1", "license": "MIT", "source": "nixpkgs", "sha256": "…", "unfree": false, "ownerOverrideId": null}
  ],
  "services": [
    {"name": "postgresql", "version": "17", "ephemeral": true, "network": "LOOPBACK"}
  ],
  "commands": {
    "build": {"argv": ["…"], "cwd": ".", "timeoutSecs": 600},
    "test": {"argv": ["…"], "cwd": ".", "timeoutSecs": 600},
    "lint": {"argv": ["…"], "cwd": ".", "timeoutSecs": 300},
    "format": {"argv": ["…"], "cwd": ".", "timeoutSecs": 300},
    "typecheck": {"argv": ["…"], "cwd": ".", "timeoutSecs": 300},
    "run": {"argv": ["…"], "cwd": ".", "timeoutSecs": 300}
  },
  "files": {
    "flakeNix": {"path": "flake.nix", "sha256": "…"},
    "flakeLock": {"path": "flake.lock", "sha256": "…"},
    "devenvNix": {"path": "devenv.nix", "sha256": "…"},
    "devenvYaml": {"path": "devenv.yaml", "sha256": "…"},
    "devenvLock": {"path": "devenv.lock", "sha256": "…"}
  },
  "nix": {
    "allowUnfree": false,
    "sandbox": true,
    "impure": false,
    "substituters": ["optional-public-cache-id"]
  },
  "resources": {"cpu": 2, "memoryMiB": 4096, "diskMiB": 10240, "pids": 512, "timeoutSecs": 1800},
  "network": {"build": "NONE", "fetch": "BROKER", "fetchAllowlist": ["…"]},
  "licenseInventoryRef": "…",
  "sbomRef": "…",
  "attributionRef": "…",
  "blockers": [],
  "createdAt": "RFC3339"
}
```

Rules:

- Every executable command is an argv vector, not a shell string. The contract
  bounds argv count/length, working directory to the project root, timeout and
  allowed exit status. Shell interpolation of untrusted values is forbidden.
- `commands` may be empty only when the related check kind is not required; the
  plan must state why. Build/test/functional/negative checks still follow the
  Quality Profile.
- Environment variable entries are names and provenance only. Secret values are
  never placed in the plan, generated files, logs or evidence; they are injected
  by the authorized runtime at execution.
- Services are ephemeral and loopback-only unless an owner-approved plan says
  otherwise. No host port, host path or host socket is implicit.
- `nix.allowUnfree` is `false`; `nix.sandbox` is `true`; `nix.impure` is `false`.
  A request to change any of these is a blocker/owner decision, not a plan edit.
- The plan may propose files, but Core writes them only into an ephemeral staging
  area; the untrusted content is not executed during planning.
- For a greenfield request the Lead planning model may carry a bounded,
  untrusted `EnvironmentProposal` (exact nixpkgs pin or omitted builder default,
  toolchains, nixpkgs packages with SPDX licences and argv commands). A
  greenfield stack selection must include a concrete proposal; a missing or
  empty one is `STACK_ENVIRONMENT_REQUIRED`. The proposal must cover the
  selected language and concrete framework with exact normalized alias tokens:
  toolchain ids, package names/exact attr segments, and `argv[0]` only for
  commands. Prefixes such as `python-tools` and later arguments such as
  `echo npm` do not match. A mismatch is `STACK_ENVIRONMENT_MISMATCH`; a
  generic/empty framework requires language coverage only. It fills
  only missing fields after explicit request constraints and committed
  conventions; it never enables `allowUnfree`, chooses a language by default,
  grants capabilities or bypasses Core validation and the Lead review.
- A model proposal may not supply Nix/devenv files. Core generates the
  environment files from validated toolchains, packages and commands. A
  non-empty proposal `files` map is `ENVIRONMENT_SANDBOX_DENIED`.
- A selected package `source` is exactly `nixpkgs` or
  `nixpkgs:<the exact validated dotted attr>`; any other suffix is
  `ENVIRONMENT_PIN_MISSING`.
- A selected package `version` is either an exact version or a numeric dotted
  prefix constraint (`22`, `22.20`). Ranges (`^22`, `~22.20`, `>=22`),
  wildcards (`22.x`) and empty/malformed values are `ENVIRONMENT_PIN_MISSING`.
- Before freeze, the builder independently evaluates every selected package's
  exact pinned nixpkgs attribute and returns the exact observed version, the
  original `versionConstraint`, SPDX licence and unfree metadata. The observed
  version must equal the constraint or extend it at a dot boundary. Core
  requires exact coverage and rejects missing or mismatched claims; a package
  plan without verified metadata cannot freeze. The exact observed version is
  authoritative for the closure audit and SBOM; the frozen plan's version value
  remains a constraint, not a claim about the exact patch version.
- Resolution realises the exact environment and independently verifies the
  **actual closure**, including transitive packages. Any unfree, denied or
  unknown closure licence fails closed. The builder also verifies each planned
  command executable exists in the realised devShell.
- When semantic triage and deterministic detection leave the stack empty, one
  bounded Lead-route model call selects an exact deterministic stack option;
  Core validates the option and its required project capability and records a
  `MODEL` stack decision. Unknown, empty or unauthorized selections fail closed
  with a typed `STACK_SELECTION_*` planning failure. The selected stack profile
  drives the architecture, skill and Definition of Done artifacts.
- An authenticated operator may explicitly recompile the plan
  (`POST /agentic/requests/{id}/plan/recompile`) or the environment
  (`POST /agentic/requests/{id}/environment/recompile`) with an 8–2000
  character rationale. Recompile is refused with a typed conflict when a
  Campaign, run, attempt or authored specification is bound, or when the latest
  plan review is `REJECTED`/`CHANGES_REQUESTED`; it is allowed for a
  `BLOCKED`/`CORE_VALIDATED`/`FROZEN` environment only while execution is
  unbound, including replacing an empty frozen environment before execution.
  It creates a new immutable revision and never mutates the previous plan,
  environment or spec rows. The audit event records the actor, rationale,
  previous status/revision/spec hash and new revision/status. The new
  environment requires Lead review again; no previous approval is carried
  forward, and a still-blocked recompile returns the new blocked plan instead
  of a 500. Any planning conflict value (`STACK_SELECTION_*`,
  `STACK_ENVIRONMENT_*`, `SKILL_PACK_*`, `PLAN_ARTIFACTS_REQUIRED`) is returned
  as a typed conflict without claiming a new revision. A recompiled stack that
  changes its selected option or required capabilities returns
  `PLAN_RECOMPILE_STACK_CHANGE_REQUIRES_OWNER`; it is not auto-approved, and
  dependency-plan attachment is deferred until after the comparison so a
  refused change cannot mutate the ActionSpec. Office treats only an authored
  AgenticSpec or Campaign as execution-bound; a retryable frozen environment
  spec does not hide the recompile action.

### Target Nix platforms

Target Nix system configuration is validated data, not a fixed
`x86_64-linux`-only policy: `runtime.environmentBuilder.defaultPlatform` /
`platforms[]` and project `platforms[]` accept bounded `<arch>-<os>` Nix system
tokens (default `x86_64-linux`). Core selects the project's first platform
supported by the builder descriptor and binds the selected platform through
`plan.builder.platform`, `spec.platform`, build receipt metadata and check
execution metadata; the builder evaluates Nix metadata and generates flake
files for that exact system. A project platform unsupported by the configured
builder blocks planning with `ENVIRONMENT_UNSUPPORTED` instead of silently
falling back. This is target Nix platform configuration, not Windows host
support (tracked separately in W9).

## 5. Lead approval and Core freeze

```json
{
  "reviewId": "…",
  "requestId": "…",
  "planSha256": "…",
  "planRevision": 1,
  "reviewerRole": "LEAD",
  "principalId": "lead:<session>",
  "decision": "APPROVED | CHANGES_REQUESTED | REJECTED",
  "rationale": "bounded text",
  "decidedAt": "RFC3339"
}
```

- The Lead is a bounded model role. It approves the plan by recording an
  `APPROVED` planning decision bound to the exact plan hash and revision. The
  Owner is not the routine approver; the Owner decides only a reserved matter.
- Lead approval grants **no** package, tool, credential, network, license,
  execution or delivery authority.
- Core requires `APPROVED` before freezing, but Core validation is
  authoritative. A Lead approval cannot override a failed schema, pin, license,
  sandbox or secret check.
- Owner approval is required only for reserved matters: an unfree override, a
  new paid service/credential, a stack change above the frozen autonomy budget,
  a public-contract change, an irreversible action or a policy exception.
- Freezing creates one immutable `EnvironmentSpec`; it does not run the build.

## 6. EnvironmentSpec

```json
{
  "schemaVersion": 1,
  "specId": "…",
  "specSha256": "…",
  "projectId": "…",
  "requestId": "…",
  "baseCommit": "…",
  "planSha256": "…",
  "conventionsSha256": "…",
  "reviewId": "…",
  "platform": "x86_64-linux",
  "nixVersion": "pinned",
  "devenvVersion": "pinned",
  "flakeLockSha256": "…",
  "devenvLockSha256": "…",
  "licenseInventorySha256": "…",
  "licensePolicy": {"allowed": ["MIT", "Apache-2.0", "BSD-3-Clause"], "denied": [], "allowUnfree": false},
  "licensePolicySha256": "…",
  "licenseCatalogSha256": "…",
  "sbomSha256": "…",
  "resourcePolicy": {"…": "…"},
  "networkPolicy": {"build": "NONE", "fetch": "BROKER"},
  "status": "FROZEN | SUPERSEDED",
  "frozenAt": "RFC3339"
}
```

An `EnvironmentSpec` is immutable. Its `specSha256` is included in the
ActionSpec binding, the candidate record, verifier evidence and the delivery
record. A later environment change creates a new spec; it never rewrites a
frozen spec, accepted evidence or a merged delivery.

### 6.1 Mutable head and immutable revisions (ADR-0051 W5)

The frozen `EnvironmentSpec` remains immutable, but the active environment for
a Campaign is a mutable `environment_heads` pointer to one append-only
`environment_revisions` row (`migration 0119_environment_revisions.sql`).
Every Campaign environment binding starts with a base revision (`seq = 0`,
no installed tools). Each successful automatic `install_tool` operation:

- accepts only a bounded request (`package`, optional dotted `attr`, optional
  exact/numeric-dotted `version`, bounded `reason`) and rejects Nix
  expressions, URLs, store paths and network flags;
- is idempotent per `(attempt_id, call_id)` in `environment_tool_installs`;
  a duplicate request replays the stored success/failure and a reused call id
  with different input conflicts; a failure leaves the head and receipts
  unchanged;
- validates `environment.dynamicTools` (`enabled`, `autoInstall`, license
  policy snapshot and optional `maxToolInstalls`, bounded by the active
  charter budget if present), the exact frozen plan/spec license policy and
  allowed narrow explicit policy, and the returned builder metadata/license/
  closure/store path/sandbox attestation;
- creates the next immutable `EnvironmentRevision` with canonical
  `revision_sha256` over scope, sequence, parent hash, base plan/spec hashes,
  ordered installed tool metadata/store paths/closure hashes, frozen license
  policy/hashes and builder/nix/devenv identity/attestation, inserts it, and
  CAS-advances the head only from the expected previous revision/sequence.

Revisions are immutable and never rewrite old spec/campaign-env/receipt rows.
Explicit rollback moves the head pointer to an earlier revision with an audit
event. Activating a revision invalidates stale candidate Gate evidence:
execution check receipts, candidates, quality receipts and verifier receipts
carry the exact `environment_revision_sha256` and sequence. Checks executed on
an older revision are stale and rejected; the Worker reruns cleared/missing
checks against the active revision before final/candidate. The Gate for an
environment-required candidate requires the candidate's effective revision,
an executed PASS verifier receipt and PASS execution receipts for every frozen
check on the current active revision; revision-scoped verifier retries are
allowed while old immutable receipts remain. The builder check request carries
the active revision and tool store `PATH` overlay, and the broker/builder
validate and echo the revision boundary.

## 7. License Gate

### 7.1 Component findings

The Factory environment components are admitted with these findings:

| Component | License | Required attribution/obligation |
| --- | --- | --- |
| Nix | LGPL-2.1 (`COPYING`; do not assume an "or later" grant without checking the exact release) | Include the license and source offer/relinkable form when distributing a modified Nix binary; Factory invokes Nix as a separate tool and does not link it into Factory code. |
| nixpkgs | MIT | Preserve the copyright and permission notice in distributions/substantial portions. |
| devenv | Apache-2.0 | Retain notices, include any `NOTICE`, mark modified files and comply with the patent-termination terms. The repository `LICENSE` and `Cargo.toml` are authoritative; the marketing page's "MIT" text is a documentation inconsistency. |

Every package selected by the plan has its own license. The component table does
not license the packages.

### 7.2 Gate rules

- `allowUnfree = false` is the default and the frozen value unless an exact
  owner override exists.
- Allowed identifiers are recorded as SPDX expressions. Unknown, missing,
  contradictory or denied licenses produce `ENVIRONMENT_LICENSE_DENIED` or
  `ENVIRONMENT_LICENSE_UNKNOWN`.
- An unfree package requires an authenticated owner override with
  `(package, version, license, planSha256, reason, expiresAt, decisionId)`. It
  applies only to that exact package/version/plan. It never sets a global
  `allowUnfree = true`.
- No Devenv Cloud, Cachix account/token or paid binary-cache service is
  required. `cachix` authentication config, a cloud-only input or a mandatory
  hosted cache is `ENVIRONMENT_PAID_SERVICE_REQUIRED` unless the owner explicitly
  authorizes a new service (which is a reserved matter).
- A public cache such as `cache.nixos.org` may be recorded as an optional
  substitute; the plan must also support a local/offline build. Optional cache
  failure is not a license failure, but it may be a build blocker.
- The SBOM and license inventory include package name, version, source URL,
  hash, license expression, attribution text and any override. The inventory is
  part of the frozen spec and delivery evidence.

### 7.3 Context verdict and shared catalogue

The closure licence catalogue is **one data asset**, not a per-language list or
a global policy profile. Core and the environment builder consume the same
`license_catalog.json`; its `catalogSha256` identity is bound into the plan
inventory, the frozen spec and the build receipt. The catalogue classifies known
identifiers (family, state, obligations, provenance, aliases); classification
is not acceptance.

- **Project policy is the only policy authority.** `ProjectConfig.licensePolicy`
  is `{ "allowed": string[], "denied": string[], "allowUnfree": boolean }`
  with defaults allowed `["MIT", "Apache-2.0", "BSD-3-Clause"]`, denied `[]`
  and `allowUnfree = false`. There is no global `license_profile.json` or
  model-authored licence policy. Planning inherits the normalized snapshot into
  `LicenseInventory.licensePolicy`; freezing copies the exact snapshot and its
  `policySha256` into the `EnvironmentSpec`.
- **Deterministic context verdict.** The evaluator parses SPDX expressions in
  the selected, closure, build and dev/test contexts. A denied identifier
  prevails over allowed and over compound expressions; unknown, missing or
  contradictory expressions fail closed with `ENVIRONMENT_LICENSE_UNKNOWN`.
  The runtime-distributed context is reported as not evaluated and never
  implies an allowance.
- **Unfree packages stay explicit.** `plan.nix.allowUnfree` remains `false`.
  An unfree package is admitted only when the frozen project policy has
  `allowUnfree = true` and an exact authenticated owner override exists for that
  package/version/license/plan; otherwise it fails with
  `ENVIRONMENT_LICENSE_DENIED` or `ENVIRONMENT_LICENSE_BLOCKED`.
- **Builder snapshot validation.** The builder validates the exact frozen
  `licensePolicy`, `policySha256` and `catalogSha256` on the plan inventory and
  `licensePolicy`, `licensePolicySha256` and `licenseCatalogSha256` on the spec,
  and refuses any missing, tampered or mismatched snapshot with
  `ENVIRONMENT_HASH_MISMATCH` or `ENVIRONMENT_SPEC_INVALID` before evaluating
  packages or closure entries.
- **Audit surface.** The environment projection exposes the policy revision,
  policy snapshot, policy digest and catalogue hash, so an operator can verify
  which policy and catalogue produced a verdict. This is audit metadata; it does
  not authorize execution.

### 7.4 Policy identity and replay refusal

`LicensePolicySnapshot.policySha256` is the canonical digest of the normalized
`allowed`, `denied` and `allowUnfree` values. Changing any of them changes the
identity and prevents replay of an incompatible frozen inventory or spec.

- **Exact snapshot binding.** A frozen inventory and spec must carry the same
  policy snapshot and hashes. The spec's `licensePolicySha256` and
  `licenseCatalogSha256` must equal the inventory's `policySha256` and
  `catalogSha256`; a mismatch or a recomputed digest is refused instead of being
  replayed as current.
- **Deny precedence.** A denied identifier denies the whole expression even when
  it appears inside a compound expression; evaluating atoms must not weaken an
  explicit deny.
- **Evidence copies.** Any copied or projected inventory keeps the frozen
  policy snapshot and both catalogue and policy hashes; a copy that drops them
  is not evidence of the same policy.
- **No implicit fallback.** Missing policy data never falls back to a built-in
  profile or per-language default. New planning revisions read the Project's
  current policy; existing frozen evidence keeps its own immutable snapshot.

### 7.5 Exact source origins and unversioned substrate identities

Some substrate identities are unversioned derivations (`stdenv-linux`,
`update-autotools-gnu-config-scripts-hook`). Their licence is not inferred from
a name, a store-path suffix or a neighbouring `COPYING` file. An unversioned
closure entry is admitted only with an **exact reviewed source origin**.

`SourceLicenseOrigin` binds, for one identity:

| Field | Meaning |
| --- | --- |
| `pin` | Exact `github:NixOS/nixpkgs/<commit>` whose source produced the scripts |
| `deriver`, `storePath`, `narHash` | Exact identity of the realised output |
| `sourceStorePath`, `sourceNarSha256` | Pinned nixpkgs source tree and its NAR hash |
| `licenseFile`, `licenseFileSha256` | Exact licence file (`COPYING`) and its bytes |
| `license` | Licence expression the reviewed bytes establish (`MIT`) |
| `inputSources` | Per-input `(storePath, sha256, sourcePath, sourceSha256)` pairs |
| `compositionNarSha256`, `compositionNarSize` | Deterministic reconstruction of the exact output |

Rules:

- **Evidence binding, not authorization.** The reviewed origins live in one data
  asset, `source_license_origins.json`, shared by the builder and Core (Core
  compiles it in). Membership only makes a **factual origin** admissible. It is
  not an allowlist, grants no licence, overrides no verdict and cannot admit a
  new licence family. The verdict still comes from the catalogue/profile context
  evaluator and the entry's licence expression.
- **Exact equality.** A submitted origin must equal the reviewed origin for the
  exact `(pin, deriver, storePath)` key: every hash, size, source path, licence
  file and input pair. Name-only, wildcard, prefix, extra-field or
  structurally-plausible-but-unreviewed origins fail closed with
  `ENVIRONMENT_LICENSE_UNKNOWN`. Inputs are unique and byte-identical
  (`sha256 == sourceSha256`).
- **Explicit version state.** `versionState` is `known` or `unversioned`; an
  absent value is `known`. `known` requires a non-empty version and forbids a
  source origin. `unversioned` requires an empty version **and** an exact
  origin. No other combination is tolerated, so an empty version is never an
  implicit exception.
- **Identity-facts anchor.** Origins are consumed only after the authenticated
  identity-facts receipt exists. The origin `pin` must equal the signed
  challenge pin, and its `storePath`, `deriver` and `narHash` must equal one
  signed manifest fact of that exact environment
  ([identity-facts](identity-facts.md)); an origin without a matching signed
  fact fails closed. Only the broker produces and signs those facts, so a
  caller, builder or model cannot mint one. The acceptance test uses the real
  `sign`/`verify` HMAC path, not a fixture constructor.
- **Output identity.** `compositionNarSha256` must equal the identity's
  `narHash`: the reconstructed composition is the signed output, never a
  different NAR that merely has the right shape.
- **Bounded scope.** These MIT records cover only the exact scripts and outputs
  of the two reviewed identities. Transitive components (`gnu-config`,
  `gcc-wrapper`, `bash`, and the `inputDrvs`) keep their separate frozen
  inventory entries; the `COPYING` file is never extrapolated to them.
- **Provenance.** The data asset carries exactly four evidence digests, each
  with one role: `licenseEvidenceV2Sha256` (the v2 licence evidence),
  `compositionAuditSha256Sums` (the author composition-audit `SHA256SUMS`),
  `compositionAuditCanonicalVerifyLogSha256` (the author canonical verification
  log) and `independentReconstructionSha256Sums` (the independent
  reconstruction `SHA256SUMS`). The independent digest is that artifact's
  `SHA256SUMS`, not the canonical log; extra, missing, duplicated or
  non-hex bindings are refused by both the builder and Core. Changing any byte
  of evidence invalidates the binding rather than silently widening it.
- **Office impact.** None: this is internal evidence and provenance plumbing.
  Existing environment blockers still surface through the same typed
  `ENVIRONMENT_LICENSE_*` errors, so no user-facing control, route or label
  changes.

## 8. Builder sandbox

The generated plan/files are untrusted. Build/evaluation runs in a dedicated
builder with this minimum policy:

| Control | Requirement |
| --- | --- |
| Identity | Non-root ephemeral user; no host `HOME`, SSH agent or git credential helper |
| Secrets | No Factory, provider, GitHub, cloud or host credentials; no secret env/args/files |
| Network | Build/eval `NONE`; package/source acquisition only through the credential-free broker with an explicit allowlist |
| Nix | `sandbox=true`, `--impure` forbidden, no `import <nixpkgs>`, no unpinned `fetchTarball`/`fetchGit`, no `builtins.exec`, no `allowUnfree=true`, no `sandbox=false` |
| Filesystem | Read-only inputs; ephemeral writable store/tmp; no host socket, Podman/Docker socket or Nix daemon socket |
| Resources | Bounded CPU, memory, disk, PIDs and wall-clock time; output/truncated logs bounded |
| Evidence | Exact spec hash, platform, Nix/devenv versions, lock hashes, build command, result, duration, resource limits and sandbox attestation; secrets and source bodies redacted |

A sandbox attestation is evidence of the controls observed for that build, not
an isolation certification. Missing attestation is `NOT_TESTED`; it cannot be
presented as a passing build.

## 9. Invariants

1. Every executable project/check has one frozen `EnvironmentSpec`; there is no
   implicit host or language-image fallback.
2. Conventions come from the exact base commit and precede model proposals;
   there is no hardcoded language default.
3. The Lead review is recorded but grants no authority; Core validation, pinning,
   licensing and freezing are authoritative.
4. `allowUnfree=false` by default; only an exact, authenticated owner override
   may admit an unfree package.
5. No Devenv Cloud/Cachix account, token or paid service is required.
6. Generated Nix/devenv files are untrusted; the builder has no secrets, no host
   network and no host sockets, and runs under resource limits.
7. The exact environment hash is bound to the candidate, checks and delivery.
8. Missing or conflicting conventions, licenses, pins or sandbox evidence fail
   closed.
9. Model output never grants execution, credential, license or delivery
   authority.
10. A frozen spec is immutable; a later environment change creates a new
    revision and never rewrites accepted evidence.

## 10. Failure codes

| Code | Meaning |
| --- | --- |
| `ENVIRONMENT_CONVENTIONS_MISSING` | No usable committed conventions and no explicit owner selection |
| `ENVIRONMENT_CONVENTIONS_CONFLICT` | Equally-specific pins/commands contradict |
| `ENVIRONMENT_CONVENTIONS_STALE` | Snapshot base commit differs from the request/candidate base |
| `ENVIRONMENT_PLAN_INVALID` | Schema, path, argv, resource or network policy invalid |
| `ENVIRONMENT_UNSUPPORTED` | The requested toolchain/package/service cannot be expressed in Nix/devenv |
| `ENVIRONMENT_PIN_MISSING` | A tool, input or package has no exact pin/hash |
| `ENVIRONMENT_LICENSE_DENIED` | Package/license denied by policy |
| `ENVIRONMENT_LICENSE_UNKNOWN` | License missing/unknown/contradictory |
| `ENVIRONMENT_UNFREE_REQUIRES_OWNER` | Unfree package without an exact owner override |
| `ENVIRONMENT_PAID_SERVICE_REQUIRED` | Cloud/Cachix/paid service is required without owner authorization |
| `ENVIRONMENT_LEAD_APPROVAL_REQUIRED` | No bound Lead `APPROVED` review |
| `ENVIRONMENT_OWNER_APPROVAL_REQUIRED` | Reserved matter not decided |
| `ENVIRONMENT_SECRET_DETECTED` | Secret-shaped value in plan/files/args/logs |
| `ENVIRONMENT_SANDBOX_DENIED` | Sandbox/impure/network policy violation |
| `ENVIRONMENT_NETWORK_DENIED` | Fetch not on the broker allowlist |
| `ENVIRONMENT_RESOURCE_LIMIT` | CPU/memory/disk/PID/time bound exceeded |
| `ENVIRONMENT_BUILD_FAILED` | Nix/devenv evaluation or build failed |
| `ENVIRONMENT_BUILD_TIMEOUT` | Build exceeded its bound |
| `ENVIRONMENT_HASH_MISMATCH` | Spec/lock/SBOM/license/candidate hash differs |
| `ENVIRONMENT_NOT_FROZEN` | Execution/check attempted without a frozen spec |
| `ENVIRONMENT_SUPERSEDED` | Spec was superseded before use |
| `ENVIRONMENT_REVISION_STALE` | Check/candidate/receipt evidence binds an older or mismatched environment revision |
| `DYNAMIC_TOOL_REQUEST_INVALID` | `install_tool` request is malformed or unbounded |
| `DYNAMIC_TOOLS_DISABLED` | `environment.dynamicTools.enabled` is false |
| `DYNAMIC_TOOL_AUTO_INSTALL_DISABLED` | `environment.dynamicTools.autoInstall` is false |
| `DYNAMIC_TOOL_BUDGET_EXHAUSTED` | Optional dynamicTools/charter maxToolInstalls budget is exhausted |
| `DYNAMIC_TOOL_POLICY_WIDENED` | Explicit dynamicTools license policy would widen the frozen project policy |
| `ENVIRONMENT_TOOL_LICENSE_DENIED` | Installed tool license is denied by the frozen/explicit policy |
| `ENVIRONMENT_TOOL_LICENSE_UNKNOWN` | Installed tool license is unknown |
| `ENVIRONMENT_TOOL_UNFREE_REQUIRES_OWNER` | Installed tool is unfree without owner authority |
| `ENVIRONMENT_TOOL_SANDBOX_DENIED` | Builder install metadata lacks a complete sandbox attestation |
| `ENVIRONMENT_TOOL_BUILD_FAILED` | Builder install operation failed without changing the head |

Codes are stable API values; human-readable details are bounded and redacted.

## 11. Idempotency

- Compile is keyed by
  `SHA256(projectId, requestId, baseCommit, conventionsSha256, policyRevision,
  explicitConstraintsHash)`. Recompiling the same key returns the same plan;
  changed input creates a new revision.
- Freeze is unique on `(planSha256, reviewId, environmentPolicyRevision)`.
  Repeating freeze returns the existing spec; it never creates a second spec.
- Build is unique on `(specSha256, platform, builderPolicyRevision)`. A repeated
  build returns the existing receipt; a retry after a transient failure creates
  a new receipt revision but not a new spec.
- A duplicate request, Core restart or replay never duplicates an environment
  spec, license override, build artifact or evidence row.

## 12. Evidence

A frozen environment retains:

1. the exact conventions snapshot and hash;
2. the plan and Lead review record;
3. the frozen spec and all lock/derivation hashes;
4. the license inventory, SBOM, attribution and any owner override;
5. the builder sandbox attestation, exact commands and bounded logs;
6. build/check results bound to the spec hash;
7. the candidate/check/delivery bindings that reference the spec.

Evidence is immutable and candidate-bound. A screenshot, a model statement or a
successful package search is not build evidence.

## 13. Office impact and accessibility

The implementation must expose the environment through an existing
authenticated Office plan-review/request surface (no new authority is created by
this contract):

- conventions sources and conflicts, with exact paths and pins;
- selected toolchains/versions, packages, services and commands;
- `allowUnfree`, license gate, SBOM/attribution links and owner override state;
- Lead decision, Core validation, freeze hash and blockers;
- build/sandbox status, resource/network policy and bounded evidence;
- loading, empty (no conventions), blocked, conflicting, build-failed,
  license-denied, stale and frozen states;
- no edit of a frozen spec; a recompile requires a new revision;
- keyboard operation, visible focus, screen-reader names, non-color state cues,
  no horizontal overflow at 320 px and EN/ES copy.

Real Chromium acceptance must cover each option/state; a route smoke test or a
screenshot is not acceptance. Implementation must update the Office parity
matrix and capability registry in the same delivery. WP0 does not change parity
states or capabilities. W5 projects the mutable head/current revision,
`revisions[]`, installed tools, dynamic policy and stale state through the
environment projection and Office environment panel; the panel has component
tests but real browser acceptance for the revision states remains NOT_TESTED.

## 14. Positive and negative acceptance cases

Positive:

- a `devenv.nix` project with a lock resolves its exact pins and produces a
  frozen spec with a complete license inventory;
- a Rust/Node/Python/Go project keeps its committed versions and commands and
  runs checks in the frozen environment;
- a project with an unfree package and an exact owner override is frozen with
  the override recorded and visible;
- a repeated compile/freeze/build is idempotent.

Negative:

- a project with no conventions and no explicit selection is blocked, not
  defaulted to Rust/Node;
- conflicting `rust-toolchain.toml` and CI pins are blocked;
- a generated `builtins.exec` or unpinned fetch is rejected;
- a build attempting network, a secret, host socket or over-limit resources is
  blocked and evidenced;
- an unknown license or `allowUnfree=true` without override is blocked;
- a candidate/check with a different environment hash is rejected;
- a Lead approval that conflicts with a Core failure remains blocked.

## 15. Compatibility

This is an experimental pre-release contract. Until a stable external contract is
declared, incompatible changes update every in-repo caller, fixture, test and
document in one change. Persisted environment specs are immutable; a revision is
a new row, never an in-place rewrite. See
[ADR-0006](../architecture/decisions/ADR-0006-early-development-compatibility.md).
