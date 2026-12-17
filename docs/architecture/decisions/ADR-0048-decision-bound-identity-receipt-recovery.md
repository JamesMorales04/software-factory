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
ADR addresses the remaining contract question as a **Proposed clarification of
the existing binding rule**. It is not accepted, does not change authority or
the binding rule, and is not an authorization to change product code.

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

The decision keeps the exact `identity_facts_receipt_digest` it reviewed as
immutable licence evidence. Overlay verification **always** selects and verifies
that original decision-bound receipt by that **existing** digest recorded in
`StageBinding`/provenance, resolved against the environment identity-facts
receipts with the exact plan/stage, never by "latest". `content_sha256` /
`decisionContentSha256` is the canonical decision-payload hash, **never** a receipt
selector or substitute; its integrity is checked separately against the decision
and overlay.
A successful or failed fresh build stores its own receipt as separate execution
proof. The exact comparison below may allow the build to continue with coherent
proofs, but it never substitutes, rebinds or changes the decision's receipt,
digest, context, provenance or raw review.

### B. Retain or hide failed-build observations

Core could stop persisting a failed-build receipt when a decision already exists,
or mark it observe-only. This can avoid the observed conflict, but it loses
recovery evidence unless the full observation is preserved elsewhere. It is
**not selected** by this proposal and requires a separate explicit review; it
never makes different facts equivalent.

### C. Re-review or re-decide after every fresh receipt

This is correct but spends a model call and a new Lead/Owner decision for a
nonce-only change; it is not acceptable as automatic recovery.

### D. Treat latest receipt as equivalent by plan/root only

Rejected: it can hide changed facts, source, inventory, candidate, spec or
runtime identity, and would turn a stale decision into apparent authority.

## Decision (proposed, nonbinding)

Adopt **A** as the preferred direction:

1. The decision's existing content, stage, provenance,
   `identity_facts_receipt_digest`, `content_sha256`/`decisionContentSha256` and
   raw review are **byte/digest-immutable**. The original receipt is resolved by
   the existing `identity_facts_receipt_digest` recorded in
   `StageBinding`/provenance plus the exact plan/stage against
   `environment_identity_facts_receipts`. `content_sha256`/`decisionContentSha256`
   is never a receipt selector or substitute; its integrity is verified
   separately against the decision/overlay. No nonce, context or new field may
   be added to the decision, and the fresh proof does not carry
   `decisionContentSha256`. If the existing data cannot resolve the receipt,
   implementation stops and a separate proposal is required.
2. Overlay verification resolves the decision-bound receipt first. `latest` is
   only a candidate lookup hint; it never overrides the recorded identity.
3. Overlay verification always uses the decision-bound receipt. A fresh build
   receipt is compared with it using the exact equivalence context only to
   decide whether the build may continue with coherent proofs; the comparison
   never selects the fresh receipt as the overlay evidence:
   - valid MAC and matching runtime broker context;
   - equal plan SHA/revision, spec SHA or both absent, stage and root binding;
   - equal pin and runtime/builder identity (image/digest and policy revision);
   - equal canonical identity facts (store path, deriver, NAR hash, sorted
     outputs), observed root, fact count and closure manifest SHA;
   - equal canonical source evidence and source/output hashes;
   - equal inventory SHA, evidence-bundle SHA, candidate binding and policy
     catalogue/profile/policy SHAs;
   - equal delegation scope (project, matter, use context, criterion, revision,
     deadline) and an active, unrevoked delegation.
   The fresh-proof comparison does not use `content_sha256` or
   `decisionContentSha256` as a context field or selector.
   Allowed differences are only challenge nonce/operation id, observation
   timestamps and the MAC bytes themselves. Stage is compared semantically
   (the wire default `SPEC` may be omitted).
4. Any divergence in facts/root/plan/spec/source/candidate/identity, a missing
   receipt, invalid MAC, expired/revoked delegation or ambiguous receipt match
   fails closed with a typed `WaitOwner`/recoverable outcome. It must not trigger
   an automatic model re-review or a silent rebind.
5. If the fresh proof is coherent, the build may continue; it is recorded as
   separate execution proof and the decision remains bound to its original
   receipt/digest/context/provenance/raw review. If it is not coherent, the
   environment remains blocked truthfully and the operator/Lead must use the
   existing explicit recovery path.
6. The autonomous runner may skip review/decision only for a current decision
   that is ACTIVE/ACCEPT for the exact plan and after **all** existing guards
   pass. This is not conditioned on the fresh receipt being "equivalent". The
   fresh full-context comparison is used only to continue the build and never
   substitutes the original. Re-entry remains a typed idempotency conflict,
   not retried.

**Option B is not selected.** It may be considered only in a separate explicit
review, with a lossless audit of every failed realisation and every guard above.
It does not authorize treating different facts as equal.

### Scope, risk and authority

- Risk class R3 because this is sensitive code. It applies the existing
  licence/identity binding rule; it does **not** change the binding contract,
  authority or policy.
- Action: `F1-S10-RECEIPT-RECOVERY-01` (contract proposal) and
`F1-S10-RECEIPT-RECOVERY-02` (separate proposed implementation Action).
- Owner standing reference: seq 562, free-commercial/no-mandatory-fee criterion,
  project/pin/use/criterion/revision/deadline scope. This ADR does **not** create
  or widen Owner authority, a new delegation, a new admission or a new lease.
- Implementation is blocked on Reviewer70 and Root review of this proposal.

## Consequences

Positive: the decision evidence is stable and auditable; a fresh nonce cannot
silently replace reviewed evidence; recovery can proceed deterministically when
the full identity is equal; divergence remains fail-closed.

Negative: Core needs a typed lookup over the existing decision digest and
plan/stage against existing receipts; if that is insufficient, implementation
stops for a separate proposal. No decision field may be added. A genuinely
changed environment
still requires an explicit re-review/re-decision. Every attempt remains in the
audit; a divergent fresh proof can never be hidden by the old decision receipt.

Compatibility: no internal compatibility shim; existing v3 decisions and
receipts remain historical. No new database table, column, stage or provenance
field is assumed. Only existing decision data and existing receipt rows may be
read; if the lookup is insufficient, stop.

## Verification (planned, not run here)

See `docs/implementation/licence-receipt-recovery-test-plan.md`. Required:
- positive nonce-only fresh proof with the original decision receipt always
  selected -> one decision, one Campaign, no additional review/model;
- missing/expired/revoked delegation -> typed WaitOwner;
- changed facts/root/plan/spec/source/candidate/inventory/runtime -> fail closed;
- invalid MAC -> fail closed;
- decision-bound receipt selected despite a newer latest receipt;
- restart at every stage -> no duplicate model call, decision or Campaign.

## Supersession

None. This ADR remains Proposed until Reviewer70 and Root complete review; it
does not amend ADR-0036, ADR-0041 or ADR-0047.
