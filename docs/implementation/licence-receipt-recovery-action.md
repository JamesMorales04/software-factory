# Action and frozen proposal: F1-S10-RECEIPT-RECOVERY-01

**Status:** PROPOSED for Reviewer70 and Root review. This document and its
companion ADR/test plan are the only deliverables of this Action. No product
code, migration, image, stack, model, push or merge is authorized by this
document.

## Identity

- Action: `F1-S10-RECEIPT-RECOVERY-01` (contract) and
  `F1-S10-RECEIPT-RECOVERY-02` (implementation, separate GO)
- Base: `main` `12f420936224c3553745020e9d6385007b499d98`, tree
  `cd6a43ab75acdf4e24c44069aa0243594a8a3dd1`.
- Author branch/worktree: `factory/autopilot-e2e-20261124` at isolated probe
  commit `c6d32b8e` (negative reproducer; not autonomy accepted).
- Risk: **R3** (licence/identity evidence contract and autonomous recovery).
- Owner authority reference: standing seq **562**, scope
  `licenses-identity-evidence`, project/pin/use-context/free-commercial
  criterion/revision/bounded-deadline. This Action does not create, widen,
  renew or silently reuse Owner authority, delegation, admission or lease.
- Decision mechanism: DETERMINISTIC receipt selection/equivalence and guards;
  the existing HYBRID Lead semantic licence review is unchanged.
- Reviewer: Reviewer70; Root is the only integration/merge authority.

## Allowed files (docs only)

- `docs/architecture/decisions/ADR-0048-decision-bound-identity-receipt-recovery.md`
- `docs/architecture/decisions/README.md` (index entry only)
- `docs/implementation/licence-receipt-recovery-action.md`
- `docs/implementation/licence-receipt-recovery-test-plan.md`
- `docs/implementation/licence-receipt-recovery-action-02.md` (separate proposed
  implementation Action; requires its own Root GO)

No file outside this list may change in this Action. Product implementation
paths (`native/src/...`, migrations, Office, Compose, builder) are explicitly
out of scope until this proposal is reviewed and a new implementation Action is
authorized.

## Proposed behavior (summary)

1. A licence decision remains bound to the exact identity-facts receipt it
   reviewed. Its content, stage, provenance, digest and raw review are
   byte/digest-immutable; no nonce/context/field may be added to resolve it.
2. Overlay verification **always** selects and verifies that original
   decision-bound receipt by its existing `identity_facts_receipt_digest`
   recorded in `StageBinding`/provenance plus exact plan/stage against
   `environment_identity_facts_receipts`. `content_sha256`/
   `decisionContentSha256` is the canonical decision-payload hash, never a
   receipt selector or substitute, and is verified separately. `latest` is only
   a lookup candidate and cannot overrule the recorded identity. If existing
   data cannot resolve it, stop for a separate proposal.
3. A fresh build receipt is separate execution proof. Exact comparison across
   facts, root, plan, spec, stage, pin, runtime, inventory, source, candidate,
   policy and delegation scope may allow the build to continue with coherent
   proofs, but it never substitutes, rebinds or changes the decision receipt,
   digest, context, provenance or raw review. Only nonce/operation/observed-at/
   MAC bytes may differ.
4. Missing receipt, invalid MAC, expiry/revocation, ambiguity or any divergence
   fails closed with a typed owner/recoverable outcome; no automatic model
   re-review, no silent rebind, no retroactive preserve, no new table/module.
5. Option B (retain/observe-only failed receipt) is **not selected**; it
   requires a separate explicit review with lossless audit and the same
   divergence guards.

## Observable acceptance (later implementation, not this Action)

- Positive: licence-gated build -> signed receipt -> normal review + v4 decision
  -> fresh build with only nonce/operation difference -> exactly one frozen
  environment, one Campaign and zero additional model calls, including a
  restart at each stage.
- Negative: missing/expired/revoked delegation; changed facts/root/plan/spec/
  source/candidate/inventory/runtime; invalid MAC; receipt ambiguity; stale or
  duplicate decision -> fail closed and no Campaign/model call.
- The existing negative probe `c6d32b8e` remains evidence of the current
  blocking behavior until an authorized implementation changes it.

## Non-goals / explicit non-authorizations

- No product fix, no ADR acceptance, no Owner decision, no new authority, no
  receipt preserve/rebind, no model call, no retry, no new image/builder/stack,
  no push or merge.
- No claim of autonomy, E2E, Office, security or delivery acceptance.
- No `latest`-only equivalence and no family/name/suffix substitution.

## Required review

Reviewer70 must check the exact equivalence context, typed failure classification
and the option A/B tradeoff. Root must approve the implementation Action and its
allowed files before any product code is written. Until then this document is
nonbinding.
