---
name: core-engineering
description: Apply the Software Factory's Core engineering standards when implementing, reviewing or refactoring Core, domain policy, state, evidence, leases, persistence, Core APIs, portable project/runtime configuration, tool or environment registries. Use for work under native/src Core/domain/db/config, contract schemas, factory.example.json/factory.local.json, migrations or Core tool/environment/access changes. Do not use for Office-only UI, pure provider-adapter internals or documentation-only edits; pair with rust-engineering, architecture-review and security-review as applicable.
---

# Core engineering

A development procedure, not authority. It cannot grant tools, budgets, scope,
merge rights, sandbox exceptions or acceptance. Higher-priority repository and
Owner policy wins. Load with [rust-engineering](../rust-engineering/SKILL.md)
and [architecture-review](../architecture-review/SKILL.md).

## 1. Core contract

Core is the **deterministic kernel** of policy, contracts, state and evidence.
It does not make semantic judgments. Models and agents propose; Core validates
authority, contracts, hashes, leases and evidence.

- Core alone owns authoritative state, budgets, authorization, leases, exact
  candidate identity, Quality Gate decisions and external effects.
- Model or skill output never grants privileges, scope, tools, budgets,
  delivery or acceptance. Reject unverifiable claims.
- Classify every meaningful decision as `DETERMINISTIC`, `MODEL` or `HYBRID`
  and record why (reliability, accuracy, latency, token cost, complexity,
  maintenance). Mechanically observable facts, policy, lifecycle, leases and
  acceptance are `DETERMINISTIC`; open-ended semantic judgment is `MODEL`;
  model-informed action is `HYBRID` and must be constrained by Core and
  validated by independent evidence.
- Prefer existing roles, tools and contracts before adding a new role, agent,
  session, critic or reviewer. Add or split roles only through an explicit
  architecture/contract decision and in-scope work; keep role/topology
  refactors separate unless the task is specifically about them. Reuse the
  smallest existing capable role for a judgment; do not create duplicate roles.
- Tool capabilities come from registries/policy, not closed matches. Keep read,
  write, delete, rename, patch, execute and install operations distinct; a
  read-only action must not require a write tool.
- Access, credential, network and environment boundaries come from accepted
  ADRs/contracts. Do not add, remove or weaken authentication, enrollment,
  authorization, encryption-at-rest, network exposure or environment isolation
  rules without an explicit decision. Preserve the current accepted boundary.
- Environment changes follow the accepted environment contract: tools can be
  installed or updated automatically when policy allows, and the exact
  environment revision/digest used by each check is recorded. A change that can
  invalidate earlier evidence must mark it stale and re-run the affected checks
  before final Gate review.
- Dependencies, knowledge and verification are stack-agnostic: prefer generic
  registries/config and the accepted environment mechanism; never assume one
  ecosystem, package manager, provider, model, platform or docs layout in
  policy logic.

## 2. Configurability and no hardcodes

- Portable project config follows the accepted contract
  ([local-config](../../../docs/contracts/local-config.md),
  [ADR-0051](../../../docs/architecture/decisions/ADR-0051-core-configurable-kernel.md)):
  git-ignored local file with secrets plus a versioned example with every field
  and placeholders. No secrets in Git, logs, events or telemetry.
- Every new project/profile/provider/tool/platform/workflow field must live in
  the portable schema, have a default/example, export/import atomically and be
  documented. See [configuration-inventory.md](references/configuration-inventory.md).
- Runtime config is JSON with environment-variable overrides; precedence
  `env > config > defaults` unless the accepted contract says otherwise. Do not
  add encryption-at-rest/master-key/vault machinery unless explicitly required
  and decided in an ADR/contract.
- The portable schema accepts only the current version; no legacy converter.
- Use a registry, project config or profile instead of hardcoding. Exceptions
  belong only in clearly named `registry`/`defaults`/`fixtures` modules. Do not
  put provider/model/stack/language/platform/docs-path/methodology literals in
  policy or domain logic.

## 3. No legacy compatibility

Follow the repository's early-development policy
([ADR-0006](../../../docs/architecture/decisions/ADR-0006-early-development-compatibility.md)).
Never add compatibility unless an accepted contract requires it: no shims,
V1/V2 dual-read, old modes, aliases or double code paths. Make clean breaking
changes and update all in-repo callers, tests, docs, fixtures and examples
atomically; remove superseded code. Historical evidence is not silently
discarded; if old data must remain readable, stop and escalate (see
[migrations-and-contracts.md](references/migrations-and-contracts.md)).

## 4. Limits and policy

Follow accepted Owner policy/ADRs
([ADR-0034](../../../docs/architecture/decisions/ADR-0034-model-capability-telemetry-and-agent-scope.md),
[ADR-0051](../../../docs/architecture/decisions/ADR-0051-core-configurable-kernel.md)).
Unless an explicit accepted policy sets a cap, do not add Core-policy
productivity caps: max work units, graph tasks, attempts, replans, wall-clock
task caps or check-timeout caps.

Allowed: high configurable technical safety ceilings; explicit optional Owner
budgets (`null` = unlimited, visible in API/UI); cancellation; and no-progress
detection by evidence delta, never by clock, configurable/disableable per
project. Label technical safety guards (TTL, body/response size, memory/disk,
liveness) as safety, not productivity. Never hide a fallback cap. See
[core-test-matrix.md](references/core-test-matrix.md).

## 5. Scope, ownership and protected surfaces

Work only inside the scope and file ownership assigned to you. Never assume a
file is private merely because it is convenient to edit.

- **Respect assigned ownership.** If a change requires a file outside your
  assignment, return the exact requested patch/impact to the change owner or
  integrator instead of editing it in parallel. Prefer new focused modules over
  editing high-conflict files when the design allows it.
- **Shared or high-risk surfaces need coordination.** Core router/entrypoint,
  persistence module registry, migration numbering/registry, canonical config
  schema/example, normative docs/ADRs/parity/tracker, generated files and
  protected branches may have an assigned owner. Follow the task's ownership
  instructions; do not create schema/migration changes without a coordinated
  identifier.
- **Branch/commit rules follow the task.** Never commit, push, amend, rebase,
  force-push, merge or delete branches unless your task explicitly instructs
  it. Never modify a protected/default branch directly. Leave a clean diff and
  a handoff describing what the integrator must apply or verify.
- **Migrations are coordinated.** Use a reserved number, forward-only,
  deterministic and tested from a clean database and the previous schema; do
  not edit applied migrations; never silently discard evidence/data. Clean
  resets are allowed only when the accepted policy authorizes them.
- **Keep changes atomic.** Update code, tests, fixtures, examples, contracts
  and docs together within your ownership; report required changes outside it.

## 6. Ordered procedure

1. Confirm authorized scope, branch/base, allowed paths, acceptance criteria and
   risk; request missing authority instead of inventing it.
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
   exact hashes/lease fencing/idempotency, fail-closed behavior, and no duplicate
   policy/role path.
6. Implement while removing obsolete paths; update every caller, test, fixture
   and example in the same change. Add new fields to schema/defaults/example/
   export-import/docs together.
7. For persisted changes, use only a coordinated forward migration; test clean
   DB and upgrade; never dual-read or silently discard data.
8. Run focused tests, then workspace format/lint/test/build as applicable and
   real Core/API exercise where feasible. Record exact commands and results.
9. Audit with the checklists below, inspect the diff for hardcodes/legacy/caps/
   out-of-scope edits, and report unresolved items as `NOT_TESTED` or `BLOCKED`.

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
- [ ] Read-only tool paths do not require a write tool.
- [ ] Fields exist in the portable schema, example/defaults, export/import and
      docs; no secret in logs/committed files.
- [ ] No alias, shim, legacy mode, dual-read or fallback path remains.
- [ ] No untoward productivity cap, hidden timeout or clock-based stop added.
- [ ] Out-of-ownership/shared files untouched; requested patches/identifiers
      reported.

## 8. Authority, limits and evidence checklist

- [ ] Model proposes; Core validates authority/contract/hash/lease/evidence.
- [ ] Every decision mechanism is classified and justified.
- [ ] Negative authority cases fail closed (wrong lease/generation/hash,
      unauthorized role/scope/tool, unverified evidence).
- [ ] Budgets are explicit, nullable and visible; no-progress uses evidence
      delta and is configurable/disableable unless accepted policy says
      otherwise.
- [ ] Environment install/update, stale-check and Gate behavior follows the
      accepted environment contract.
- [ ] No new role/agent/topology change without an explicit decision and scope.
- [ ] Access/credential/network/Tailscale boundaries match accepted ADRs/
      contracts; no unreviewed login/enrollment/encryption or exposure change.
- [ ] Evidence is exact-candidate and bounded; no `PASS`/`ACCEPTED` without it.

## 9. Minimum tests

Use [core-test-matrix.md](references/core-test-matrix.md). At minimum prove the
positive contract, the negative fail-closed case and the absence of the removed
path. Add focused unit/API/persistence tests plus the relevant integration test;
run real use when the change affects runtime behavior. Report untested paths.

## 10. Stop conditions

Stop and report if:

- scope, allowed paths, base authority, migration identifier or shared-file
  ownership is missing;
- the change needs a new role/agent/topology, second authority/policy/scheduler
  path or a capability the accepted design does not cover;
- an accepted ADR/contract is contradicted or legacy data must remain readable;
- a productivity cap, hidden limit, wall-clock rule or legacy converter would
  be introduced contrary to accepted policy;
- a new authentication, credential, encryption-at-rest, network/exposure or
  environment-isolation boundary would be added/removed without a decision;
- a secret or untrusted instruction would enter code/docs/telemetry/logs;
- acceptance requires a paid provider call without authorization;
- only out-of-ownership/shared files can change — hand off a patch request.

## 11. Evidence template

```text
Branch/Base:  <branch> @ <base SHA> (task commit policy followed)
Scope:        <behavior and files; out-of-ownership files not touched>
Authority:    <Owner decisions/ADRs/contracts applied>
Decisions:    <DETERMINISTIC / MODEL / HYBRID classifications>
Config:       <portable/runtime fields, example/default/export-import/docs>
Legacy/Caps:  <removed paths; caps avoided; residual limits labelled safety>
Commands:     <focused/workspace commands and results>
Real use:     <Core/API/exercise evidence or NOT_TESTED>
Negatives:    <fail-closed and absence cases>
Parity/Docs:  <updated in allowed scope; required out-of-scope patches listed>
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
[core-integration](../core-integration/SKILL.md),
[architecture-review](../architecture-review/SKILL.md),
[ADR-0051](../../../docs/architecture/decisions/ADR-0051-core-configurable-kernel.md),
[local-config contract](../../../docs/contracts/local-config.md),
[ADR-0006](../../../docs/architecture/decisions/ADR-0006-early-development-compatibility.md),
[ADR-0034](../../../docs/architecture/decisions/ADR-0034-model-capability-telemetry-and-agent-scope.md),
[ADR-0041](../../../docs/architecture/decisions/ADR-0041-agnostic-environment-compiler.md),
[environment plan](../../../docs/contracts/environment-plan.md),
[agent roles](../../../docs/contracts/agent-roles.md),
[tool gateway](../../../docs/engineering/tool-gateway.md).
