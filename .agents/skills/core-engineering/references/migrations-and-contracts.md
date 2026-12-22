# Migrations, contracts and shared files

Depth for [SKILL.md](../SKILL.md) §3 and §5. Normative source:
[ADR-0006](../../../../docs/architecture/decisions/ADR-0006-early-development-compatibility.md)
and [rust-engineering](../../rust-engineering/SKILL.md).

## Clean-break rule

- No shims, compatibility adapters, V1/V2 dual-read, old modes, aliases,
  deprecation wrappers or double code paths.
- One current contract. Change it cleanly and update every in-repo caller, test,
  fixture, example, schema and doc atomically in the same change.
- Remove superseded code and dead configuration instead of hiding it.
- Portable config accepts only the current version; no legacy converter.
- Do not silently delete audit/evidence history or real external consumer data.
  If historical rows must remain readable or a published contract changes, stop
  and escalate to the orchestrator (ADR-0006 boundaries).

## Shared-file ownership

Only the orchestrator edits these unless explicitly assigned in the Action:

- `native/src/bin/core.rs` and `native/src/db/mod.rs`;
- `factory.example.json` (and the config schema it exemplifies);
- `AGENTS.md`;
- shared docs: ADRs, `docs/contracts/**`, parity matrix
  (`docs/product/office-parity.json`), capability registry/roadmap/tracker;
- `migrations/**` without a number reserved by the orchestrator.

For needed shared changes, return in the handoff: exact path, minimal patch or
description, why required, and affected tests/docs. Do not edit them yourself.

## Migrations

1. Request and record an explicit migration number from the orchestrator.
2. Forward-only, deterministic, transactional; no edit of applied migrations.
3. Test from a clean database and from the previous schema; verify data
   preservation or documented authorized reset.
4. No dual-read/dual-write compatibility layer. Read the current shape only.
5. Keep evidence and audit retention decisions explicit; never drop silently.
6. Update SQL/query tests and fixtures atomically.
7. Follow the SQLx/transaction guidance in rust-engineering references.

## Contracts and docs updates

When a Core contract, API, schema or state transition changes, update the
matching in-repo artifacts: field names, canonical examples, validators, tests,
fixtures, telemetry/event shapes, parity/capability status when user-facing, and
normative docs. In this subagent flow, shared docs are orchestrator-owned; report
the exact required updates and do not leave contradictory claims silently.

A material architectural change (authority, persistence semantics, contracts,
security, service topology) requires an Action, ADR and acceptance tests; do not
decide it inside implementation.

## Checklist

- [ ] `rg` for old names/versions/aliases shows no active path remains.
- [ ] All callers, tests, fixtures, examples updated atomically.
- [ ] No dual-read/dual-write, fallback mode or legacy converter.
- [ ] Migration number reserved; clean and upgrade tests pass; no silent data loss.
- [ ] Shared files untouched; exact orchestrator patch requests listed.
- [ ] ADR/contract impact and required doc/parity/tracker updates reported.
