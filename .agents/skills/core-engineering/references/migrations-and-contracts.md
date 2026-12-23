# Migrations, contracts and shared files

Depth for [SKILL.md](../SKILL.md) §3 and §5. Normative source:
[ADR-0006](../../../../docs/architecture/decisions/ADR-0006-early-development-compatibility.md)
and [rust-engineering](../../rust-engineering/SKILL.md).

## Clean-break rule

- No shims, compatibility adapters, V1/V2 dual-read, old modes, aliases,
  deprecation wrappers or double code paths unless an accepted contract
  explicitly requires compatibility.
- One current contract. Change it cleanly and update every in-repo caller, test,
  fixture, example, schema and doc atomically in the same change.
- Remove superseded code and dead configuration instead of hiding it.
- Portable config accepts only the current version; no legacy converter.
- Do not silently delete audit/evidence history or real external consumer data.
  If historical rows must remain readable or a published contract changes, stop
  and escalate through the change owner/architecture process.

## Scope and shared-surface coordination

Respect your assigned file ownership; do not edit out-of-scope or shared surfaces
in parallel. Shared/high-risk surfaces commonly include:

- Core entrypoint/router/state files and persistence module registries;
- migration numbering/registry and applied migration files;
- canonical config schema/example files;
- top-level agent instructions and normative docs (ADRs, contracts, parity,
  capability/roadmap/tracker);
- generated files and any file called out as owned by another task.

If a necessary change lies outside your assignment, return in the handoff: exact
path, minimal patch or description, why required, and affected tests/docs. The
owner/integrator applies it. Prefer extracting a focused new module over editing
a hot shared file when feasible.

## Migrations

1. Use a coordinated/reserved migration identifier; do not invent one inside a
   parallel workstream.
2. Forward-only, deterministic, transactional; never edit an applied migration.
3. Test from a clean database and from the previous schema; verify data
   preservation or a documented authorized reset.
4. No dual-read/dual-write compatibility layer. Read the current shape only.
5. Keep evidence and audit retention decisions explicit; never drop silently.
6. Update SQL/query tests and fixtures atomically.
7. Follow the SQLx/transaction guidance in rust-engineering references.

## Contracts and docs updates

When a Core contract, API, schema or state transition changes, update the
matching in-repo artifacts within your ownership: field names, canonical
examples, validators, tests, fixtures, telemetry/event shapes, parity/capability
status when user-facing, and normative docs. If shared docs are owned by another
task, report the exact required updates instead of leaving contradictory claims
silently.

A material architectural change (authority, persistence semantics, contracts,
security, service/role topology) requires an explicit decision/ADR and
acceptance tests; do not decide it inside implementation.

## Checklist

- [ ] `rg` for old names/versions/aliases shows no active path remains.
- [ ] All callers, tests, fixtures, examples updated atomically.
- [ ] No dual-read/dual-write, fallback mode or legacy converter.
- [ ] Migration identifier coordinated; clean and upgrade tests pass; no silent
      data loss.
- [ ] Out-of-ownership/shared files untouched; exact patch requests listed.
- [ ] ADR/contract impact and required doc/parity/tracker updates reported.
