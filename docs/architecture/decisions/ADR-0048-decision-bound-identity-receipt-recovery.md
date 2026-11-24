---
id: ADR-0048
status: Proposed
date: 2026-11-24
owner: product-owner
supersedes: null
---
# ADR-0048: Decision-bound identity receipts across licence-gated build recovery

## Context and problem

The autonomous licence path has been observed end-to-end with a deterministic
fake builder and gateway in an isolated branch based on `main` `12f42093`:

1. An environment build refuses with `ENVIRONMENT_LICENSE_UNKNOWN`; Core issues
   a challenge, the builder returns a signed identity-facts receipt, and Core
   persists it.
2. The normal Lead licence review and deterministic v4 decision record the
   selected licensing fact (`ed.h`) and the derived `COPYING` text, bound to that
   receipt digest.
3. A post-decision build retry fails. Core observes the failure and persists a
   new receipt with a new challenge nonce/operation, while the facts, pin, plan,
   spec, stage and observed root are unchanged.
4. Recovery selects the **latest** receipt and cannot treat it as the
   decision-bound receipt. The current path re-enters the licence review, whose
   exact idempotency context includes the new receipt digest, and returns a typed
   409 conflict (`idempotency key reused with a different result payload`).
   No Campaign starts and no second model call occurs.

The negative reproducer is `c6d32b8e` (tests only). It identified two layers:
the earlier invalid `fixture_verified_receipt` was a test artifact; after
replacing it with a valid signed receipt, the remaining mismatch is the receipt
identity (nonce/operation/digest) with identical facts/root/pin/plan/spec. This
ADR addresses the remaining contract question. It is **Proposed**, not accepted
and not an authorization to change product code.

## Decision drivers and invariants

- A licence decision is bound to the exact evidence it reviewed; latest storage
  order must never silently substitute different evidence.
- Fresh build receipts are legitimate execution proof, but must not erase or
  retroactively rewrite the decision's evidence.
- Facts, root, plan, spec, stage, pin, runtime/builder, source evidence,
  candidate and inventory divergence must fail closed, never be treated as
  equivalent.
- Revocation, expiry and receipt MAC verification remain mandatory.
- No new Owner authority, no silent receipt preserve/rebind, no retroactive
  state, no automatic re-model, no new database table or framework.
- Selection and equivalence are DETERMINISTIC. The Lead's semantic licence
  review remains the existing HYBRID model judgment and is not replaced by a
  model-based equivalence decision.

## Considered alternatives

### A. Decision-bound receipt evidence plus a separate fresh build receipt (preferred)

The decision keeps the exact receipt digest it reviewed as immutable licence
evidence. Overlay verification selects the receipt by the decision's recorded
digest/nonce/context, not by "latest". A successful or failed fresh build may
store its own receipt as execution evidence; it is not automatically the
decision's evidence. A fresh receipt is usable for the overlay only if Core
proves the exact equivalence context below.

### B. Retain or hide failed-build observations

Core could stop persisting a failed-build receipt when a decision already exists,
or mark it observe-only. This can avoid the observed conflict, but it loses
recovery evidence for the failed realisation unless the full observation is
preserved elsewhere. It is acceptable only with lossless audit and the same
divergence guards; it does not by itself make different facts equivalent.

### C. Re-review or re-decide after every fresh receipt

This is correct but spends a model call and a new Lead/Owner decision for a
nonce-only change; it is not acceptable as automatic recovery.

### D. Treat latest receipt as equivalent by plan/root only

Rejected: it can hide changed facts, source, inventory, candidate, spec or
runtime identity, and would turn a stale decision into apparent authority.

## Decision (proposed, nonbinding)

Adopt **A** as the preferred direction:

1. The licence decision's persisted stage/provenance records the exact identity
   receipt identity (digest and, if needed for deterministic lookup, the nonce)
   plus plan/spec/stage/pin/runtime/candidate/inventory/source context.
2. Overlay verification resolves the decision-bound receipt first. `latest` is
   only a candidate lookup hint; it never overrides the recorded identity.
3. A fresh receipt may be compared with the decision-bound receipt using the
   exact equivalence context:
   - valid MAC and matching runtime broker context;
   - equal plan SHA/revision, spec SHA or both absent, stage and root binding;
   - equal pin and runtime/builder identity (image/digest and policy revision);
   - equal canonical identity facts (store path, deriver, NAR hash, sorted
     outputs), observed root, fact count and closure manifest SHA;
   - equal canonical source evidence and source/output hashes;
   - equal inventory SHA, evidence-bundle SHA, candidate binding, policy
     catalogue/profile/policy SHAs and decision content;
   - equal delegation scope (project, matter, use context, criterion, revision,
     deadline) and an active, unrevoked delegation.
   Allowed differences are only challenge nonce/operation id, observation
   timestamps and the MAC bytes themselves. Stage is compared semantically
   (the wire default `SPEC` may be omitted).
4. Any divergence in facts/root/plan/spec/source/candidate/identity, a missing
   receipt, invalid MAC, expired/revoked delegation or ambiguous receipt match
   fails closed with a typed `WaitOwner`/recoverable outcome. It must not trigger
   an automatic model re-review or a silent rebind.
5. If a fresh build receipt is admitted as equivalent, it is recorded as fresh
   execution proof and the decision remains bound to its original evidence. If
   it is not equivalent, the environment remains blocked truthfully and the
   operator/Lead must use the existing explicit recovery path.
6. The autonomous runner must not re-enter the licence review when a current
   accepted decision exists and the receipt is equivalent; if it does, the
   typed idempotency conflict is reported, not retried.

**Option B** remains a possible implementation detail only if it preserves the
failed realisation in a lossless audit record and applies every guard above;
its tradeoff is reduced recovery observability versus simpler storage. It does
not authorize treating different facts as equal.

### Scope, risk and authority

- Risk class R3: this changes the licence/identity evidence contract and
  autonomous recovery behavior.
- Action: `F1-S10-RECEIPT-RECOVERY-01` (proposed; see implementation plan).
- Owner standing reference: seq 562, free-commercial/no-mandatory-fee criterion,
  project/pin/use/criterion/revision/deadline scope. This ADR does **not** create
  or widen Owner authority, a new delegation, a new admission or a new lease.
- Implementation is blocked on Reviewer70 and Root review of this proposal.

## Consequences

Positive: the decision evidence is stable and auditable; a fresh nonce cannot
silently replace reviewed evidence; recovery can proceed deterministically when
the full identity is equal; divergence remains fail-closed.

Negative: Core needs a deterministic lookup/equivalence routine and explicit
decision provenance for the receipt nonce/digest; a genuinely changed environment
still requires an explicit re-review/re-decision. Option B may reduce failure
telemetry.

Compatibility: no internal compatibility shim; existing v3 decisions and
receipts remain historical. No new database table is assumed; reuse existing
decision stage/provenance and receipt tables if the required fields can be
stored there.

## Verification (planned, not run here)

See `docs/implementation/licence-receipt-recovery-test-plan.md`. Required:
- positive nonce-only fresh receipt -> one decision, one Campaign, no model;
- missing/expired/revoked delegation -> typed WaitOwner;
- changed facts/root/plan/spec/source/candidate/inventory/runtime -> fail closed;
- invalid MAC -> fail closed;
- decision-bound receipt selected despite a newer latest receipt;
- restart at every stage -> no duplicate model call, decision or Campaign.

## Supersession

None. This ADR remains Proposed until Reviewer70 and Root complete review; it
does not amend ADR-0036, ADR-0041 or ADR-0047.
