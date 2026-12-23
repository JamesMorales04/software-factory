# Dependency acquisition and knowledge inventory (agnostic adapters)

**Status:** ADR-0051 W4 implementation contract (2026-12-22).
**Owner:** Core. **Related:** [ADR-0051](../architecture/decisions/ADR-0051-core-configurable-kernel.md),
[local config](local-config.md), [environment plan](environment-plan.md),
[tool capabilities](tool-capabilities.md).

## Shared manifest adapter registry

Core uses one data-driven registry (`native/src/manifest_adapters.rs`) for
dependency planning, brokered acquisition, knowledge inventory, project
discovery and stack detection. Adapter data declares id, ecosystem, parser
token, manifest/lockfile globs, committed vendor paths, default registries,
trusted command templates and primary tool program. No language enum or Cargo
default is policy. Built-in data covers:

- Nix/devenv/flake conventions (`flake.nix`, `flake.lock`, `devenv.nix`,
  `devenv.yaml`, `devenv.lock`) as environment evidence; when no dependency
  manifests exist the plan is `NIX_PROVIDED` with no broker fetch or Cargo
  command.
- Cargo (`Cargo.toml`/`Cargo.lock`, workspace, target and dependency table
  sections).
- Node `package.json` with `npm`/`pnpm`/`yarn`/`bun` manager selection from
  committed lockfiles, including nested workspace manifests.
- Python `pyproject.toml` (PEP 621, optional dependencies, dependency-groups,
  Poetry tables), `requirements*.txt`, `Pipfile`/`Pipfile.lock`, `uv.lock` and
  `poetry.lock`.
- Go modules (`go.mod`/`go.sum`).
- Generic evidence for unsupported/unknown manifests (`pom.xml`,
  `build.gradle*`, `*.csproj`, `composer.json`, `Gemfile`, `mix.exs`,
  `pubspec.yaml`, `Package.swift`, `CMakeLists.txt`, unknown `*.lock`/manifest
  names). An unsupported manifest yields `UNSUPPORTED` with explicit manifest
  evidence; it is never silently `NOT_REQUIRED`.

Every parsed library records name, version constraint, pinned state computed
per adapter, adapter id, ecosystem, manifest path, section/scope, provenance,
evidence reference and exact-duplicate occurrence count. Exact duplicate rows
are merged with an explicit count; distinct manifests/sections are retained.
Scans are bounded by manifest/file/tree entry/count limits, skip symlinks,
read only committed Git objects by exact base commit for Core evidence, and
report `truncated` and `skippedEntries`.

## Dependency strategies and plan validation

Planning `DependencyPlan` and execution `DependencyPlan` are generic validated
contracts. Old Cargo-shaped fields (`kind`, `rust`, `brokeredFetch`) and
unknown fields are rejected. The strategy is one of:

| Strategy | Selection | Execution |
|---|---|---|
| `NOT_REQUIRED` | no dependency/environment manifests | no acquisition; no items/adapters/paths |
| `NIX_PROVIDED` | only Nix/devenv conventions (or policy override Nix) | nix adapter evidence only; no broker/vendor/commands |
| `VENDOR_CACHE` | committed vendor/cache evidence for selected adapters (or policy override with evidence) | verified vendor tree only; broker not required |
| `BROKERED_FETCH` | supported manifests with pinned lockfile/manifest input | adapter template fetch/vendor in brokered staging |
| `BOTH` | mixed committed vendor and non-vendor adapters | vendor verification plus broker acquisition |
| `UNSUPPORTED` | any selected generic/unsupported manifest | explicit blocker; never claims no dependencies |

The plan carries selected adapter ids, per-adapter inputs (manifests, pinned
lockfile/manifest path and SHA-256, vendor path, registry/allowlist), manifest
records with digests, items with adapter/manifest/section/version constraint/
pinned flags, evidence references, and truncation counts. Paths must be safe
relative paths, digests SHA-256, registries bounded and allowlisted, and
commands must exactly equal the trusted adapter registry template. Model and
config data can select an adapter or valid policy overrides but never supply
arbitrary argv. Core computes the plan from the committed base tree in
`compile_stack_decision`/`attach_dependency_plan`; Nix/devenv projects with no
dependency manifests attach a non-acquiring Nix-provided plan and keep working
without broker fetch or fixture rejection.

## Broker, service and worker boundary

`DependencyAcquireRequest`/wire request/receipt bind the adapter id, adapter
lockfile/manifest path digest, vendor path, registry, timeout and image. The
service, supervisor, execution and verifier forward the generic request; the
broker validates adapter commands against the registry, uses a credential-free
allowlisted egress proxy and fixed container argv/env (including
`FACTORY_DEPENDENCY_ADAPTER`), runs acquisition in staging and atomically
promotes vendor plus deterministic SBOM/license/advisory evidence. Evidence is
honest: advisory status is `NOT_CHECKED` without a pinned database and
unparsed licenses are `UNKNOWN`. The worker forwards only the frozen primary
adapter input, checks the receipt adapter/digest and blocks unsupported
generic plans or fixture execution of acquisition plans.

Runtime defaults and Compose are adapter-driven across Cargo, npm/pnpm/yarn/
bun, Python and Go registries/egress hosts; they are not Cargo-only. The
dependency image remains pinned by digest/id and credential-free.

## Project policy

`ProjectConfig.dependencies` (migration `0118_dependency_knowledge_config.sql`,
included in the config hash) holds `mode`, `adapters`, `excludedAdapters`,
`manifestPaths`, `ignoredPaths`, `registries` and `egressHosts`, with defaults
`AUTO` and empty lists (adapter-default registries). Validation rejects
unknown modes/adapters, unsafe paths, credentials in registry URLs and
oversized lists. `factory.example.json` includes all fields.

## Knowledge inventory and gap semantics

`RepositoryInventory` is the single shared committed-tree inventory: manifests,
adapter records with digests, libraries with adapter/manifest/section/
provenance, adapters used, unsupported manifests, vendor-cache evidence,
evidence references, truncation and skipped counts. Core's explorer/knowledge
endpoints and `ProjectDiscovery.inventory` use it; graph/toolchain discovery
uses the same scan. `detect_knowledge_gap` checks all library occurrences: any
pinned occurrence suppresses the gap; unpinned range/workspace/wildcard
constraints report each occurrence with provenance; absent libraries remain
gaps when evidenced by the objective/skill needs. `detect_stack` uses the
shared working-tree adapter scan (still advisory evidence only).

## Verification

Unit tests cover Nix-provided plan without broker/Cargo, Node/Python/Go
adapter-specific command templates, unsupported generic evidence, policy
validation, vendor-cache requirement, deterministic multi-ecosystem monorepo
inventory with pinned/range semantics, duplicate counts and gap detection.
Integration/worker tests cover broker adapter request/receipt/command
allowlist validation, engine fixture acquisition, and Core committed-tree
inventory/endpoints. Real registry acquisition remains `NOT_TESTED` unless a
live smoke is run.
