# Agnostic environment compiler — Core and Office slice

**Status:** Implemented WP1-A — updated 2026-11-11. This records the
Core/domain/Office half of the agnostic environment compiler, including
greenfield stack selection and the Lead planning `EnvironmentProposal`. It is
not acceptance evidence and it does not claim a real Nix/devenv build. The
Nix/devenv builder image and the Node/Playwright runtime are the separate WP1-B
deliverable.

**Contracts:** [environment plan](../contracts/environment-plan.md),
[ADR-0041](../architecture/decisions/ADR-0041-agnostic-environment-compiler.md),
[language-agnostic audit](language-agnostic-audit.md),
[Nix/devenv license findings](../evidence/nix-devenv-license.md).

**Security:** `TRUSTED_LOCAL`. Generated Nix/devenv files and the builder are
untrusted project input; a container is not an isolation certification.

## 1. Delivered records

| Record | Location | Notes |
| --- | --- | --- |
| `ProjectConventions` | `native/src/planning/environment.rs` | Reads only the exact Git commit through the shared `project_import` Git object readers. |
| `EnvironmentRequirements` / `EnvironmentProposal` | same | Explicit owner constraints and an untrusted model proposal. No language default. |
| `EnvironmentPlan` | same | Canonical `planSha256`, request/action/campaign and risk binding, detection snapshot, toolchains, packages, services, commands, files, Nix policy, resources, network, license inventory, builder descriptor, blockers, Lead review. |
| `EnvironmentPlanReview` | same | `LEAD` role, `lead:<lead-request>` principal, authenticated recorder, exact plan hash/revision. |
| `EnvironmentSpec` | same | Immutable frozen hash over the plan, review, locks, license inventory, SBOM and builder identity. |
| `EnvironmentBuildReceipt` / `EnvironmentBuilder` | same | Port implemented by WP1-B. Includes sandbox attestation and content-addressed output. |
| `CheckExecutionTarget` / `select_check_execution` | same | A check must carry the exact plan/spec binding; no implicit language image. |
| Persistence | `migrations/0076_environment_specs.sql`, `native/src/db/environment.rs` | Append-only plans/reviews; immutable specs, inventories, receipts and Campaign bindings. The licence-override table is reserved for a protected Owner action and has no write path in this slice. |

The `environment_request_bindings` view reports
`ENVIRONMENT_PLAN_REQUIRED` for existing requests with no real plan. It never
fabricates a plan or spec row.

## 2. Compile, approve and freeze

1. Core discovers committed conventions from the project base commit.
2. Equally-specific conflicting pins fail with
   `ENVIRONMENT_CONVENTIONS_CONFLICT`; a missing pin fails with
   `ENVIRONMENT_PIN_MISSING`; no project is defaulted to Rust/Node/Python.
3. The compiler validates the pinned nixpkgs revision and inputs, generated Nix
   constructs, argv commands, sandbox/network/resource policy, services and the
   license inventory. The default is `allowUnfree=false`.
4. The plan is persisted as `CORE_VALIDATED` with an exact `planSha256`.
5. Core asks the frozen Lead profile route to review the plan with a typed
   `EnvironmentLeadReviewModel` schema (`APPROVE`, `CHANGES_REQUESTED`,
   `REJECT`). The recorded `LEAD` review is bound to the exact plan hash,
   revision, request, action and risk class and carries the provider/model,
   reservation, request digest, usage and cost. The operator may trigger or
   retry the review but cannot choose its decision; an Owner plan approval is
   never mapped to a Lead environment approval.
6. A generated environment is resolved by the `EnvironmentBuilder` port before
   freeze. The resolver returns exact `flake.lock`/`devenv.lock` content, Nix
   and devenv versions and a digest-pinned builder identity. A missing builder
   or failed resolution blocks with `ENVIRONMENT_BUILDER_UNAVAILABLE` or the
   typed builder error. The default production builder is explicitly
   unavailable; WP1-B supplies the real builder.
7. Core revalidates, freezes one `EnvironmentSpec`, persists the license
   inventory and binds the exact spec hash to the ActionSpec and every check.
8. Campaign authorization inserts the immutable `campaign_environments` row and
   refuses a required ActionSpec without a frozen spec. The Worker assignment
   and verifier inspection carry the exact plan/spec/receipt; every bound check
   is selected with `select_check_execution` and executed with the selected
   digest-pinned builder image. There is no global language image fallback.

The automatic planning path may invoke the Lead model when the overall plan
review is `AUTO_APPROVED`; if the model, inference authorization or frozen route
is unavailable, the environment plan stays `CORE_VALIDATED` and execution is
blocked. The Director/Request surface exposes a "Request Lead environment
review" action that triggers the same model call. In every path Core validation
remains authoritative.

## 2.1 Greenfield stack selection and the Lead environment proposal

A greenfield request has no committed language manifest. Core does not choose a
language, image or package set from the Factory repository or from a
per-language table. Instead:

1. The semantic triage model may propose a concrete `StackProfile`. Prompting
   requires one for a greenfield `CHANGE`; an empty or unknown stack remains
   fail-closed.
2. If the triage/detected stack is still empty, `compile_stack_decision` makes
   one bounded Lead-route model call with purpose `lead_stack_selection`. The
   prompt supplies the objective, project config, allowed paths, authorized
   capabilities and the exact deterministic `selection_options` catalog. The
   typed output is `StackSelectionModel` (`optionId`, `language`, `framework`,
   `rationale`, `environmentProposal`). A greenfield selection must include a
   concrete `environmentProposal` with at least one toolchain or package and
   argv commands; a missing, null or empty proposal fails closed with
   `STACK_ENVIRONMENT_REQUIRED` and is never synthesized from a per-language
   default. Core also checks that the proposal covers the selected language and
   the concrete framework using exact normalized alias tokens only
   (`nodejs`/`node`/`typescript`/`javascript`/`npm`/`pnpm`/`yarn`/`bun`,
   `python`/`python3`/`pip`/`pytest`, `rust`/`rustc`/`cargo`, and exact
   catalog framework names). Toolchain ids, package names and exact attr
   segments are inspected; for commands only `argv[0]` counts. Prefixes such as
   `python-tools` and arbitrary arguments such as `echo npm` do not match. A
   mismatch fails closed with `STACK_ENVIRONMENT_MISMATCH`. A generic/empty
   framework requires language coverage only. The selected option identity is
   therefore validated before the environment compiler is called; no
   separate stack-identity field is needed in the plan. The system prompt states that
   `rationale` is required, non-empty and one concise sentence of at most 500
   characters, and the provider-native JSON Schema advertises the matching
   `minLength: 1`/`maxLength: 500` bound. An over-long rationale is rejected
   rather than truncated or accepted.
3. Core validates the returned id/language/framework against the catalog and
   the option's `requiredCapability` against the project capabilities. Unknown,
   empty, mismatched or unauthorized selections fail closed with
   `STACK_SELECTION_INVALID`; route/inference unavailability is
   `STACK_SELECTION_MODEL_UNAVAILABLE`; transport, truncation or schema failure
   is `STACK_SELECTION_MODEL_FAILED`. A successful decision is recorded as
   `StackSource::MODEL` with every considered option and a model-call event; the
   model never grants capabilities or paths.
4. The Lead planning model (`LeadPlanProposal.environmentProposal`) may carry a
   bounded, untrusted `EnvironmentProposal`: an exact nixpkgs pin (or omitted to
   use the builder default), toolchains, nixpkgs packages with SPDX licences,
   and argv commands. A greenfield assessment prompt requires one; the
   stack-selection call also returns a concrete fallback proposal. The exact
   proposal is persisted in the PLAN artifact so an operator environment
   recompile reuses it without a new paid stack-selection call.
5. A model proposal may **not** supply Nix/devenv files. `EnvironmentProposal`
   with a non-empty `files` map is rejected with
   `ENVIRONMENT_SANDBOX_DENIED`; Core generates `flake.nix` from the validated
   toolchains/packages/commands. Committed project files remain supported, and
   the generated-file validator rejects every `unfree` policy identifier,
   dynamic config construction (`listToAttrs`, `mapAttrs`, `getAttr`,
   `fromJSON`, `attrNames`, `functionArgs`), dynamic attrset keys inside
   `config`, impure evaluation, unpinned fetches, secrets and unsafe
   sandbox/network constructs. Every Nix file is parsed with
   `nix-instantiate --parse`; the normalised AST is checked for dynamic keys in
   every `config =` expression, with no fixed lookahead window or stop at the
   first semicolon. A `config` value must be a literal attrset or a merge of
   literal attrsets; let-bound aliases, function calls and other non-literal
   config expressions fail closed with a typed `ENVIRONMENT_SANDBOX_DENIED`.
   Every `import nixpkgs <args>` argument must also be a literal attrset or a
   merge of literal attrsets with static attribute names; computed keys such as
   `{ ${configKey} = settings; }` and aliased arguments fail closed. Direct
   aliasing of `import` itself is rejected. The precise residual boundary is an
   arbitrary higher-order function that conceals `import` from the static scan;
   such committed Nix is outside the supported subset and is not claimed to be
   policy-safe by this static guard alone.
   Ordinary committed flake interpolation such as `devShells.${system}` remains
   valid, and a literal `config = { allowUnfree = false; }` is accepted (while
   `allowUnfree = true` remains rejected by the unfree policy). The production
   `RequestEnvironmentConstraints` does not expose a `files` field.
6. Precedence remains: explicit request `environmentConstraints`; committed
   conventions; CI/version evidence; the model proposal, which only fills
   missing toolchains, packages and commands. `EnvironmentProposal::validate`
   rejects unsafe `allowUnfree`, unknown licences, unpinned/unknown package
   sources, mismatched `nixpkgs:<attr>` suffixes, unsafe generated files and
   out-of-bound commands before any field is merged.
7. `compile_environment_plan` re-pins, licenses, validates the sandbox/resources
   and records package claims. A selected package version may be an exact
   version or a numeric dotted prefix constraint (`22`, `22.20`); ranges,
   wildcards and malformed values fail closed. Before freeze, Core requires
   builder resolution for every generated plan and every plan with selected
   packages. The builder
   evaluates `meta.version`/`meta.license`/`meta.unfree` for each exact pinned
   nixpkgs attribute in a bounded pure `nix eval` against the plan's pinned
   nixpkgs (so Devenv-only projects work); `EnvironmentResolution.packages`
   carries the observed exact version and the original `versionConstraint`.
   Core requires exact coverage and rejects a missing, mismatched or unknown
   version, licence or unfree state; the observed exact version satisfies the
   constraint only at a numeric dot boundary. The exact observed version is
   authoritative for the closure audit and SBOM, which also records the
   constraint. There is no fallback to another package, attribute or
   toolchain.
8. Resolution also realises the exact environment and inspects the **actual
   closure**, including transitive packages. Generated environments audit the
   selected package outputs; committed environments audit the realised package
   profile (`.devenv/profile` or the flake profile), excluding only that exact
   profile wrapper. A deriver-backed helper script is audited like any package;
   only the exact reviewed deriver-less `strip.sh` store path is treated as a
   non-package helper, and any other deriver-less unrecognized path fails
   closed. `EnvironmentResolution.closureLicenses`
   records builder-observed closure licence metadata; any unfree, denied or
   unknown closure package fails closed. Outputs of an observed package are
   mapped by their exact output path or shared deriver. The only non-nixpkgs
   exception is the internal `xgcc` bootstrap output, bound to its exact pinned
   nixpkgs revision, derivation path and output path; a name-only match is not
   accepted. Substrate paths (`nix`, `devenv`, `nixpkgs`, `git-hooks`) are
   accepted only by exact reviewed `(pin, deriver, output)` identities; a
   fabricated substrate-named path fails closed. A pin change also fails closed
   until the identities are reviewed. Any other unobserved closure path fails
   closed.
   This check is independent of the plan copy and of Nix text, so a constructed
   `allowUnfreePredicate` cannot hide an unfree dependency. The builder also
   checks every plan command's executable with `command -v` inside the realised
   devShell and fails closed if it is missing.
9. The model-selected stack profile is the input to the architecture, skill and
   Definition of Done artifacts. The raw triage profile remains audit context;
   the architecture artifact records the selected stack explicitly. The Lead
   environment review is still required before freeze.

## 2.2 Explicit operator recompile

Two authenticated operator routes create a new immutable revision instead of
silently mutating a blocked or stale artifact:

- `POST /agentic/requests/{id}/environment/recompile` recompiles only the
  environment from the stored intake constraints and the environment proposal
  persisted in the latest PLAN artifact.
- `POST /agentic/requests/{id}/plan/recompile` reuses the stored WorkGraph
  (after validating its digest, topological order and current Project scope)
  and re-runs stack selection plus the Planner artifacts, producing a new plan
  and environment revision.

Both require a body `{"rationale": "..."}` of 8–2000 characters. They are
refused with a typed conflict when a Campaign, run, attempt or frozen authored
specification is bound, or when the latest plan review is
`REJECTED`/`CHANGES_REQUESTED`. They are allowed for `BLOCKED`, `CORE_VALIDATED`
or `FROZEN` environments only while execution is unbound, including an empty
frozen environment that must be replaced before a Campaign starts. The previous
plan/environment/spec rows remain immutable historical revisions; the audit
event records the actor, rationale, previous status/revision/spec hash and new
revision/status. Plan recompile returns a typed conflict for any planning
conflict value (`STACK_SELECTION_*`, `STACK_ENVIRONMENT_*`, `SKILL_PACK_*`,
`PLAN_ARTIFACTS_REQUIRED`) and never claims a new revision. It compares the
recompiled `STACK` decision with the previous revision; a changed selected stack
or required capability set returns `PLAN_RECOMPILE_STACK_CHANGE_REQUIRES_OWNER`
instead of auto-approving the change, and dependency-plan attachment is deferred
until after that comparison so a refused change cannot mutate the ActionSpec.
The new environment requires Lead review again; approvals are never carried
forward. A recompile that is still blocked
returns the new blocked plan with its blockers, not a 500.

## 3. Typed failures

`EnvironmentBlockerCode` is the stable API enum. The required WP1-A codes are
present and tested:

- `ENVIRONMENT_SPEC_INVALID`
- `ENVIRONMENT_BUILD_FAILED`
- `ENVIRONMENT_BUILDER_UNAVAILABLE`
- `ENVIRONMENT_LICENSE_BLOCKED`
- `ENVIRONMENT_PLAN_REQUIRED`

The full contract set (conventions conflict/stale, pin missing, secret,
sandbox, network, resource, hash mismatch, not frozen, superseded and approval
codes) is also represented.

### 3.1 Bounded diagnostics preserve the primary cause

A builder command may emit a long diagnostic stream before its final `error:`
line. `EnvironmentError` keeps its 1,000-character public bound, but a truncated
message retains a bounded head **and** the trailing cause, separated by an
explicit `… [truncated] …` marker, rather than keeping only the first 1,000
characters. The stable `EnvironmentBlockerCode` remains the primary
identifier; the bounded message is diagnostic text, not authority. This does not
copy raw stdout, secrets, prompts or source bodies into telemetry and does not
add a new endpoint, log artifact or durability promise. The builder's own
bounded build/resolve log remains its diagnostic channel.

A signal-terminated builder process is not automatically a resource limit.
`SIGKILL` is an `ENVIRONMENT_RESOURCE_LIMIT` only when the cgroup's `oom_kill`
counter increments (or an explicit resource contract says so); `SIGKILL` without
that evidence, `SIGTERM`, `SIGSEGV`, `SIGABRT` and unknown signals are
`ENVIRONMENT_BUILD_FAILED` with the signal and never a licence conclusion. The
persistent cache is purged only for a storage/cache over-budget or a proven
cache/filesystem failure, not for a memory OOM, crash or cancellation. The
builder validates the closure licence only after independently observing each
path; an unresolved path remains `ENVIRONMENT_LICENSE_UNKNOWN`.

### 3.2 Operation deadlines are not run deadlines

`EnvironmentPlan.resources.timeoutSecs` (default 1800, minimum 30, maximum
7200) is the builder's **per-operation** timeout. It is not a request or run
total. Core's broker client and the runtime broker do not derive an aggregate
request deadline from it: an environment resolve/build may perform many bounded
operations over a long HTTP request. Connection and control timeouts remain
short (the runtime broker control client keeps 60 s with a 10 s connect bound;
dependency/check operations retain their explicit bounds). The detached
operation task keeps the existing cleanup guard and startup epoch sweep;
explicit check cancellation and its bounds are unchanged. This change grants no
additional authority, credential, budget or sandbox capability.

## 4. Builder interface for WP1-B

WP1-B supplies the containerized Nix/devenv builder and Node/Playwright runtime.
It must implement `EnvironmentBuilder`:

```text
descriptor() -> EnvironmentBuilderDescriptor
resolve(plan) -> EnvironmentResolution
build(spec, plan) -> EnvironmentBuildReceipt
```

The descriptor carries the image, `sha256:` digest, platform
(`x86_64-linux`), policy revision and availability. The receipt must bind the
exact `specSha256`, the same builder image/digest and platform, a successful
status, a content-addressed output hash and a complete sandbox attestation
(non-root, no secrets, no host network/socket/mount, `sandbox=true`,
`impure=false`, bounded resources). A missing or failed receipt is a typed
blocker, never a fallback.

Factory configuration:

| Variable | Meaning |
| --- | --- |
| `FACTORY_ENVIRONMENT_BUILDER_IMAGE` | Builder image reference (no tag credentials). |
| `FACTORY_ENVIRONMENT_BUILDER_DIGEST` | `sha256:` image digest. |
| `FACTORY_ENVIRONMENT_BUILDER_DIGEST_FILE` | Compose: `/bundles/environment-builder.digest`; used when `_DIGEST` is absent. |
| `FACTORY_ENVIRONMENT_BUILDER_PLATFORM` | Builder platform; defaults to `x86_64-linux`. |
| `FACTORY_RUNTIME_BROKER_URL` | Runtime broker origin used by the Core builder client. |
| `FACTORY_RUNTIME_BROKER_TOKEN_FILE` | Distinct environment-owner broker token (`/config/runtime-broker-environment.token`). |
| `FACTORY_ENVIRONMENT_NIX_VERSION` | Pinned Nix version recorded in a frozen spec. |
| `FACTORY_ENVIRONMENT_DEVENV_VERSION` | Pinned devenv version recorded in a frozen spec. |
| `FACTORY_ENVIRONMENT_DEFAULT_NIXPKGS` | Deliberate override for the compiled default pin `github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d` (WP1-B builder `NIXPKGS_REV`). The constant is used when neither the request nor committed conventions pin one; it is infrastructure policy, never a language default. |

Production intake requests may carry `environmentConstraints` with `nixpkgs`,
`toolchains`, `packages`, `services`, `browsers` and `resources`. Committed
conventions take precedence; a generated environment uses the builder's
documented default pin only when the request is silent, and otherwise exposes
`ENVIRONMENT_PIN_MISSING` in Core and Office.

An absent image/digest is `ENVIRONMENT_BUILDER_UNAVAILABLE` at resolution and
check selection; it does not select a Rust or generic image. A generated
environment without builder resolution cannot freeze. WP1-C installs the
`RuntimeBrokerEnvironmentBuilder` when the broker health projection reports the
exact configured image/digest as `READY`; otherwise the descriptor stays
truthfully `UNAVAILABLE`. See the
[environment runtime broker integration](environment-runtime-broker.md).

## 4.1 Owner unfree-licence override

A real authenticated Owner-only unfree-licence override API is deferred. The
compiler rejects `allowUnfree`, unknown/denied licences and any unfree package
without an exact owner override record. The previous unauthenticated database
write path was removed; there is no HTTP or database route that can create an
override with an arbitrary principal. The reserved Owner action must be added
under the protected approval path before any unfree package can be admitted.

## 5. Office

`EnvironmentPanel` is wired into the Request workspace, Director plan review and
Campaign overview. It shows:

- plan identity, revision, source and conventions hash;
- committed detection files, pins, precedence and conflicts;
- selected toolchains, packages, services, browsers, resources and network;
- license inventory, unfree state, owner override and blockers;
- builder image/digest/status and the latest receipt;
- the Lead review record, model-call provenance and a trigger/retry action while
  pending. The operator does not choose the decision;
- the frozen spec hashes and the immutability rule;
- truthful missing/empty/blocked/error states.

Every displayed action calls an existing authenticated Core route:
`POST /agentic/requests/{id}/environment/review`. No button invents state or
acceptance.

Greenfield stack selection adds no new Office control. The existing Request,
Director and Campaign environment panel already renders the resulting `MODEL`
stack decision's toolchains, packages, commands, license inventory and the
truthful blocked/validated/frozen states. An operator never chooses or forges
the stack or environment decision.

## 5.1 Test-only fixture boundary

Production authorization has no fake-binding path. Library unit tests use a
plain `#[cfg(test)]` fallback only: when a test ActionSpec has an exact
environment identity but no `environment_specs` row, authorization inserts a
test Campaign binding and the assignment loader may omit the execution receipt.
That fallback is not compiled for `feature = "test-support"`, binaries or
production builds; binary test harnesses seed real `environment_plans`,
reviews, `environment_specs` and build receipts into SQLite through a
`#[cfg(test)]` helper in the Core test module. The Core HTTP tests prove the
strict production path: missing plan/spec returns `ENVIRONMENT_PLAN_REQUIRED`
before any assignment.

## 6. Verification performed

- `cargo fmt --all -- --check` — clean.
- `cargo test -p factory-native --lib` — 964 passed, 4 ignored. Includes the
  greenfield Node/Rust environment proposal, explicit-constraint precedence,
  unknown licence/pin/source rejection, model-file rejection, every unfree
  policy form, independently observed package metadata mismatch, model stack
  selection, schema round-trip, selected-stack artifact flow and multi-line
  architecture-context tests.
- `cargo test -p factory-native --lib` — 979 passed, 4 ignored. Includes the
  greenfield Node/Rust environment proposal, explicit-constraint precedence,
  unknown licence/pin/source rejection, model-file rejection, every unfree
  policy form, independently observed package metadata mismatch, model stack
  selection, required concrete proposal, schema round-trip, selected-stack
  artifact flow and multi-line architecture-context tests.
- `cargo test -p factory-native --bin factory-core` — 67 passed.
- `cargo test -p factory-native --bin factory-core --features test-support` —
  92 passed, including the model-driven stack selection, invalid/empty
  environment proposal, stack-coverage mismatch, typed model-failure, generated
  environment fallback, Lead approval, operator-forgery, recompile
  authorization/frozen/campaign-bound, rejected missing-proposal/silent-stack-change,
  and stale-hash tests.
- `cargo test -p factory-native --bin factory-worker` — 34 passed.
- `cargo test -p factory-native --bin factory-verifier` — 11 passed.
- `cargo test -p factory-native --bin factory-runtime-broker` — 75 passed.
- `cargo test -p factory-native --bin factory-supervisor` — 14 passed.
- Builder diagnostic suite (historical): the former Python `tests.test_builder`
  suite (88 tests) and the 113-test discovery are retired with the 2026-11-25
  Python builder cutover. Current deterministic coverage is the Rust
  `environment_builder::` suite plus `native/tests/environment_builder_parity.rs`;
  the remaining host-script tests `test_paths`, `test_wrapper` and `test_disk`
  are 11 tests. The real-Nix smoke commands below now invoke the Rust binary;
  their recorded results are Python-era provenance.
- `scripts/environment-builder-real-resolve-smoke.sh` — real Nix resolution
  against the pinned nixpkgs passed: `real-nix-resolve: PASS packages=1
  closure=24`.
- `scripts/environment-builder-real-committed-devenv-smoke.sh` — real committed
  Devenv profile resolution passed: `real-committed-devenv: PASS closure=14`.
- `scripts/environment-builder-real-config-bypass-smoke.sh` — the
  long-whitespace merged config, let-bound alias and computed `configKey` cases
  failed with `ENVIRONMENT_SANDBOX_DENIED` before realisation.
- **Privilege caveat (2026-12-24):** those historical smoke runs used host
  `--privileged`/`label=disable` flags as a namespace workaround. They are not
  rootless evidence and the flags have been removed from the scripts. A rootless
  run that cannot execute the nested Nix sandbox is `BLOCKED`, not PASS.
- `cargo clippy -p factory-native --all-targets --all-features -- -D warnings`
  — clean.
- Office: `npm ci`, `npm run typecheck`, `npm run lint` and
  `npm test -- --run` — 50 files / 365 tests passed, including 11
  EnvironmentPanel recompile/spec-bound tests.
- `podman compose config --quiet` — exit 0.
- `docs/product/office-parity.json` parses as valid JSON and includes the
  environment states and endpoints. `docs/product/capabilities.yaml` and the
  generated roadmap include the environment module, migration 0076, panel and
  truthful limitations.
- `factory-architecture-check --root .` — PASS (registry and roadmap current).
- `factory-repo-hygiene --mode audit --root .` — two pre-existing Go-toolchain
  findings in `planning/dod.rs` and `planning/skills/catalog.rs`; this candidate
  does not add a repository-hygiene finding.

### 6.1 Real Nix resolution observation (2026-11-11)

`scripts/environment-builder-real-resolve-smoke.sh` builds a minimal generated
environment (`flake.nix` with `pkgs.cargo`, exact nixpkgs pin
`ac62194c3917d5f474c1a844b6fd6da2db95077d`) and runs the current working-tree
builder code inside the existing
`localhost/software-factory-environment-builder:dev` image. The image provides
Nix 2.28.3 and devenv 1.11.2; no host toolchain is installed.

Observed result: exit 0, `real-nix-resolve: PASS packages=1 closure=24`.
This was a historical host probe that used `--privileged`/`label=disable`; it
is not rootless evidence, and the flags are removed from the script. A current
rootless run is `NOT_TESTED`/`BLOCKED` unless the host supports the nested Nix
sandbox without privilege flags.
`flake.lock` was generated, the builder observed `cargo 1.86.0` with
`MIT AND Apache-2.0`, and the closure audit independently observed 24
transitive packages (including bash, glibc, gcc, llvm/LLVM-exception, curl,
openssl, zlib, libffi and the reviewed internal `xgcc` bootstrap output) with no
unfree, denied or unknown licence. The generated devShell wrapper was not
required to be a nixpkgs package attribute.

A committed Devenv profile was also resolved with the current code against the
same image: the profile closure audit observed 14 package entries (including
`hello`, `glibc`, `bash`, `pkg-config`, `tzdata`, `process-compose` and
`libunistring`) with no unfree/denied/unknown licence. Devenv's `strip.sh`
helper script and the exact profile wrapper are excluded as non-package
wrappers; a fabricated substrate-named path still fails closed.

A checked-in real committed-flake bypass smoke covers the long-whitespace/
nested-`let` merged config, the RHS alias and the computed `configKey` import
argument. `nix-instantiate --parse` normalised each case and the AST/import
guards rejected all three with `ENVIRONMENT_SANDBOX_DENIED` before any Nix
realisation.

Those historical smoke runs used `--privileged`/`label=disable` because the
developer host did not grant the nested kernel namespaces Nix sandboxing
needed; the flags have been removed from the scripts. They are historical
implementer evidence, not rootless evidence, independent acceptance or a claim
that the full Compose builder/broker topology or real Campaign execution
passed. A current rootless run on a host without nested namespaces is
`BLOCKED`.

**Not tested / not claimed:** a real Nix/devenv **build** and builder receipt
(the resolution smoke above is real Nix lock/develop/eval evidence), the real
devShell `command -v` check in a built environment, the Node/Playwright runtime,
live Podman check execution, real Chromium acceptance of the new panel, a live
provider stack-selection call for the calculator request, a live re-plan of that
request, and independent acceptance. `TRUSTED_LOCAL` remains not isolated.
