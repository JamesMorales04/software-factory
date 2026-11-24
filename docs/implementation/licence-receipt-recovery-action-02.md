# Action 02: F1-S10-RECEIPT-RECOVERY-02 (PROPOSED)

**Status:** PROPOSED implementation Action; no code is authorized until the
contract in ADR-0048 and this scope receive Reviewer70 PASS and an explicit Root
GO. This document is not an Owner decision, not an acceptance and not a new
authority.

## Classification

- Existing bugfix that applies the current binding rule: the overlay always uses
  the original decision-bound receipt. It is **not** a new binding rule,
  authority change, equivalence substitution or receipt rebind.
- Risk: **R3** because it touches licence/identity evidence and autonomous
  recovery code.
- Decision mechanism: DETERMINISTIC receipt lookup/comparison and guards; the
  existing HYBRID Lead semantic licence review is unchanged.
- Owner standing reference: seq 562, project/pin/use-context/free-commercial
  criterion/revision/deadline. No new/widened Owner, delegation, admission or
  lease.

## Base and allowed source files (after GO only)

- Base: `main` `12f420936224c3553745020e9d6385007b499d98`.
- Required:
  - `native/src/bin/core.rs`
  - `native/src/db/environment.rs`
  - `native/src/planning/license_decision.rs`
  - their focused tests (including `native/src/planning/license_decision/tests.rs`
    and core test modules).
- Conditional only if the existing lookup cannot resolve the decision-bound
  receipt:
  - `native/src/db/license_decisions.rs`
  - `native/src/db/license_decisions/tests.rs`
- Documentation/contract:
  - `docs/architecture/decisions/ADR-0048-decision-bound-identity-receipt-recovery.md`
  - `docs/implementation/licence-receipt-recovery-*.md`
  - existing `CAP-056`/`CAP-068` parity records only.
- Explicitly excluded: migrations, new tables, new endpoints, new crates or
  frameworks, Office UI, Compose/builder/product images, authority/admission
  changes, and any `latest`-only equivalence fallback.

## Minimal implementation intent (not yet authorized)

1. Persist/record the decision-bound receipt identity (digest; nonce/context if
   needed for deterministic lookup) using existing decision stage/provenance or
   receipt tables.
2. Resolve that original receipt for the overlay. The fresh build receipt remains
   separate execution proof and is never selected as the overlay receipt.
3. Compare the fresh proof against the full context only to decide whether the
   build may continue; any divergence outside nonce/operation/observed-at/MAC
   bytes fails closed. No substitution, rebind, raw mutation, retroactive
   preserve or decision digest change.
4. Reuse an ACTIVE/ACCEPT decision only after all current guards (receipt MAC,
   plan/spec/stage/root/pin/runtime/candidate/inventory/source, delegation
   active/unrevoked/unexpired). Do not re-enter the licence review/decision.
5. Preserve audit of every attempt; do not hide a divergent fresh proof behind an
   older decision receipt. The current idempotency conflict must remain visible
   until the authorized fix removes the re-entry.

## Required tests

Positive:
- Current ACTIVE/ACCEPT decision plus a fresh nonce-only proof -> overlay uses
  the original decision receipt, **zero additional review/model/decision**, one
  Campaign, and a restart at each stage does not duplicate it.
- Existing decision remains unchanged in digest/context/provenance/raw review.

Negative:
- revoked/expired/missing delegation or receipt;
- invalid MAC;
- source, plan, spec, stage, root, facts, runtime, candidate, inventory or
  policy divergence -> typed fail closed, no Campaign/model;
- ambiguous receipt match;
- re-entry/idempotency conflict is not swallowed;
- a divergent fresh proof is never hidden by the old decision receipt.

## Stop conditions

Stop without code if the existing tables cannot store the decision-bound receipt
identity, if the fix would alter binding authority, require a new Owner
decision, require a migration/new table, or if any test would need a real model,
paid provider, image, stack or host bypass.

## Deliverable after GO

Exact SHA/tree, changed files, tests/logs/exit/hashes, receipt field diff,
cleanup and risks. No push/merge; Root owns integration. Not autonomy acceptance.
