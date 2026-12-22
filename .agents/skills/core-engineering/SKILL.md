---
name: core-engineering
description: Apply the Software Factory's Owner-decided Core rules when implementing, reviewing or refactoring Core, domain policy, state, evidence, leases, persistence, Core APIs, portable project/runtime configuration, tool or environment registries. Use for any work under native/src Core/domain/db/config, contract schemas, factory.example.json/factory.local.json, migrations or Core tool/environment/access changes. Do not use for Office-only UI, pure provider-adapter internals or documentation-only edits; pair with rust-engineering, architecture-review and security-review as applicable.
---

# Core engineering

A development procedure, not authority. It cannot grant tools, budgets, scope,
merge rights, sandbox exceptions or acceptance. Higher-priority repository and
Owner policy wins. Load with [rust-engineering](../rust-engineering/SKILL.md)
and [architecture-review](../architecture-review/SKILL.md).

## 1. Core contract

Core is the **deterministic kernel** of policy, contracts, state and evidence.
It does not make semantic judgments. Models (Lead, Planner, Reviewer, …) propose;
Core validates authority, contract, hashes, leases and evidence.

- Core alone owns authoritative state, budgets, authorization, leases, exact
  candidate identity, Quality Gate decisions and external effects.
- Model output never grants privileges, scope, tools, budgets, delivery or
  acceptance. Reject unverifiable claims.
- Classify every meaningful decision as `DETERMINISTIC`, `MODEL` or `HYBRID`
  and record why (reliability, accuracy, latency, token cost, complexity,
  maintenance). Mechanically observable facts, policy, security, lifecycle,
  leases and acceptance are `DETERMINISTIC`; open-ended semantic judgment is
  `MODEL`; model-informed action is `HYBRID` and must be constrained by Core and
  validated by independent evidence.
- Reuse existing roles. **PlanCritic is not a new agent**: the existing
  `planner` role reviews objective ↔ `PlanSummary` consistency. Role/agent/Oracle
  refactors stay in separate backlog; add no role or agent without orchestrator
  approval.
- The tool registry is dynamic: reads, delete, rename, patch and install exist;
  never require `write_file` for a read-only action.
- Access is **single-user local**: no enrollment, login, sessions, cookies or
  recovery codes. Local Office opens directly on loopback. Tailscale remains the
  private-network boundary via the existing
  [ADR-0027](../../../docs/architecture/decisions/ADR-0027-optional-tailscale-access.md)
  and `compose.tailscale.yaml`: Serve exact origin, isolated Unix socket, no
  Funnel, no Factory login/enrollment added for Tailscale. Preserve them.
- `EnvironmentSpec` is a mutable Nix environment: mutable head plus immutable
  revisions. `install_tool` runs automatically when a tool is missing within
  local policy/licence, without pausing or restarting the attempt. Stale checks
  re-run and the Gate requires a final review.
- Dependencies and knowledge stay stack-agnostic, Nix-first/generic — never
  Cargo-only. Provider, model, stack, ecosystem, language, platform, docs paths
  and methodology are data, not logic.

## 2. Configurability and no hardcodes

- Portable project config lives in `factory.local.json` (git-ignored, secrets
  in clear text locally, recommended `0600`) plus versioned
  `factory.example.json` with every field and placeholders. See
  [local-config contract](../../../docs/contracts/local-config.md) and
  [ADR-0051](../../../docs/architecture/decisions/ADR-0051-core-configurable-kernel.md).
- Every new project/profile/provider/tool/platform/workflow field must: live in
  the portable schema, have a default/example in `factory.example.json`,
  export/import atomically, and be documented. See
  [configuration-inventory.md](references/configuration-inventory.md).
- Runtime config is JSON with environment-variable overrides; precedence
  `env > config > defaults`. No master key or encryption-at-rest layer for
  single-user local. Never commit secrets or log them.
- The portable schema accepts only the current version; there is no legacy
  converter.
- Use a registry, project config or profile instead of hardcoding. Exceptions
  belong only in clearly named `registry`/`defaults`/`fixtures` modules. Do not
  put docs paths, `AGENTS.md`, stack commands or provider names in policy logic.

## 3. No legacy compatibility

Never add compatibility. Forbidden: shims, V1/V2 dual-read, old modes, aliases
and double code paths. Make clean breaking changes per
[ADR-0006](../../../docs/architecture/decisions/ADR-0006-early-development-compatibility.md)
and update all callers, tests, docs, fixtures and examples **atomically**.
Remove superseded code. Historical evidence is not silently discarded; if old
data must stay readable, stop and escalate (see
[migrations-and-contracts.md](references/migrations-and-contracts.md)).

## 4. No productivity limits

Do not add Core-policy caps: max work units, max graph tasks, max attempts, max
replans, wall-clock task caps, check-timeout caps.

Allowed: high configurable technical ceilings; explicit optional Owner budgets
(`null` = unlimited, visible in API/UI); cancellation; no-progress detection by
evidence delta, never by clock, configurable/disableable per project. Label
technical safety guards (TTL, body/response size, memory/disk, liveness) as
safety, not productivity. Never hide a fallback cap. See
[ADR-0034](../../../docs/architecture/decisions/ADR-0034-model-capability-telemetry-and-agent-scope.md).

## 5. Shared files — orchestrator only

Do not edit `core.rs`, `db/mod.rs`, `factory.example.json`, `AGENTS.md`, shared
ADR/contracts/parity/tracker docs or migrations unless the orchestrator assigns
them. Return the exact needed patch/request in your handoff. Never touch `main`.
Do not commit. Reserve migration numbers through the orchestrator.

## 6. Ordered procedure

1. Confirm authorized scope, branch, base commit, allowed paths, acceptance
   criteria and risk; request missing authority instead of inventing it.
2. Read `AGENTS.md`, the relevant ADRs/contracts, `docs/engineering/code-quality.md`
   and Rust standards; load only task-relevant docs. Check `git status` and
   recent changes first.
3. Inspect actual code, schema, builders/registries, call sites, config, DB and
   tests. Do not assume documented components exist.
4. State observable acceptance and negative cases; classify every decision
   mechanism. Define whether the change is config, registry, policy, state,
   persistence, API or evidence.
5. Design the smallest cohesive change: parse untrusted input once, typed
   errors, explicit ownership, transaction boundaries, no lock/await mixing,
   exact hashes/lease fencing/idempotency, fail-closed behavior.
6. Implement while removing obsolete paths; update every caller, test, fixture
   and example in the same change. Add new fields to schema/defaults/example/
   export-import/docs together.
7. For persisted changes, use only a reserved forward migration; test clean DB
   and upgrade; never dual-read or silently discard data.
8. Run focused tests, then workspace format/lint/test/build as applicable and
   real Core/API exercise where feasible. Record exact commands and results.
9. Audit with the checklists below, inspect the diff for hardcodes/legacy/caps,
   and report unresolved items as `NOT_TESTED` or `BLOCKED`.

## 7. Hardcode audit

Run targeted searches; inspect every hit and justify only named
registry/defaults/fixtures exceptions.

```sh
rg -n -i '\b(openai|anthropic|opencode|codex|cargo|npm|pnpm|yarn|rust|node|python|linux|windows|darwin|macos|en-US|es-ES)\b' \
  native/src -g '!**/registry/**' -g '!**/defaults/**' -g '!**/fixtures/**'
rg -n 'AGENTS\.md|docs/|README|ADR-|clippy|cargo test' native/src -g '*.rs'
rg -n -i 'max_(work_?units?|graph_?tasks?|tasks?|attempts?|replans?)|wall_?clock|deadline|check_?timeout' \
  native/src -g '!**/fixtures/**'
rg -n -i 'compat|legacy|alias|dual[_-]?read|fallback|deprecated|v1|v2|schema_?version' \
  native/src -g '*.rs'
```

Checklist:

- [ ] Provider/model/stack/language/platform/workflow choices come from
      config/profile/registry; no hidden literals in policy or domain.
- [ ] Docs paths, `AGENTS.md` and methodology are not used as Core logic.
- [ ] Read-only tool paths do not require `write_file`.
- [ ] Fields exist in the portable schema, example/defaults, export/import and
      docs; no secret or key material stored.
- [ ] No alias, shim, legacy mode, dual-read or fallback path remains.
- [ ] No productivity cap, hidden timeout or clock-based progress stop added.
- [ ] Shared files untouched; migration number reserved if needed.

## 8. Authority, limits and evidence checklist

- [ ] Model proposes; Core validates authority/contract/hash/lease/evidence.
- [ ] Every decision mechanism is classified and justified.
- [ ] Negative authority cases fail closed (wrong lease/generation/hash,
      unauthenticated, forbidden scope, forbidden tool/role).
- [ ] Budgets are explicit, nullable, visible; no-progress uses evidence delta
      and is configurable/disableable.
- [ ] `EnvironmentSpec` install/stale-check/Gate behavior matches policy.
- [ ] No new role/agent/Oracle refactor without orchestrator approval.
- [ ] Single-user local loopback direct access; no login/enrollment/session/
      cookie/recovery flow; Tailscale exact-origin/socket/no-Funnel preserved.
- [ ] Evidence is exact-candidate and bounded; no `PASS`/`ACCEPTED` without it.

## 9. Minimum tests

Use [core-test-matrix.md](references/core-test-matrix.md). At minimum prove the
positive contract, the negative fail-closed case and the absence of the removed
path. Add focused unit/API/persistence tests plus the relevant integration test;
run real use when the change affects runtime behavior. Report untested paths.

## 10. Stop conditions

Stop and report if:

- scope, allowed paths, base authority, reserved migration number or shared-file
  permission is missing;
- the change needs a new role/agent, Oracle refactor or second authority path;
- a doc/ADR contradicts an Owner decision or legacy data must remain readable;
- a productivity cap, hidden limit, wall-clock rule or legacy converter would
  be introduced;
- a master key, encryption-at-rest design, login/enrollment or Factory
  Tailscale auth would be added contrary to single-user local policy;
- a secret or untrusted instruction would enter code/docs/telemetry;
- acceptance requires a paid provider call without authorization;
- only shared files can change — hand off a patch request instead.

## 11. Evidence template

```text
Branch/Base:  <branch> @ <base SHA> (no commit from subagent)
Scope:        <behavior and files; shared files not touched>
Authority:    <Owner decisions/ADRs/contracts applied>
Decisions:    <DETERMINISTIC / MODEL / HYBRID classifications>
Config:       <portable/runtime fields, example/default/export-import/docs>
Legacy/Caps:  <removed paths; caps avoided; residual limits labelled safety>
Commands:     <focused/workspace commands and results>
Real use:     <Core/API/exercise evidence or NOT_TESTED>
Negatives:    <fail-closed and absence cases>
Parity/Docs:  <updated in allowed scope; orchestrator patch requests>
Residual:     <NOT_TESTED / BLOCKED / risks>
```

## 12. References

- [authority-boundaries.md](references/authority-boundaries.md) — kernel vs
  models, mechanisms, access, tools, environment and role boundaries.
- [configuration-inventory.md](references/configuration-inventory.md) — portable
  config contract, field traceability and audit.
- [migrations-and-contracts.md](references/migrations-and-contracts.md) — clean
  breaks, shared ownership, migrations and documentation updates.
- [core-test-matrix.md](references/core-test-matrix.md) — minimum evidence matrix.

Normative links: [AGENTS.md](../../../AGENTS.md),
[code quality](../../../docs/engineering/code-quality.md),
[Rust standards](../../../docs/engineering/rust-standards.md),
[rust-engineering](../rust-engineering/SKILL.md),
[architecture-review](../architecture-review/SKILL.md),
[ADR-0051](../../../docs/architecture/decisions/ADR-0051-core-configurable-kernel.md),
[local-config contract](../../../docs/contracts/local-config.md),
[ADR-0006](../../../docs/architecture/decisions/ADR-0006-early-development-compatibility.md),
[ADR-0027](../../../docs/architecture/decisions/ADR-0027-optional-tailscale-access.md),
[ADR-0034](../../../docs/architecture/decisions/ADR-0034-model-capability-telemetry-and-agent-scope.md),
[ADR-0041](../../../docs/architecture/decisions/ADR-0041-agnostic-environment-compiler.md),
[environment plan](../../../docs/contracts/environment-plan.md),
[agent roles](../../../docs/contracts/agent-roles.md),
[tool gateway](../../../docs/engineering/tool-gateway.md).
