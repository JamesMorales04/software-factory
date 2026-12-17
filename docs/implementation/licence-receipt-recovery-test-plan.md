# Licence receipt recovery — test plan (PROPOSED)

**Status:** PROPOSED; no product test or code is authorized by this document.
Companion to ADR-0048 and `F1-S10-RECEIPT-RECOVERY-01`.

## Oracle

A licence decision is exact evidence. The overlay **always** selects and
verifies the original decision-bound receipt. A fresh build receipt is separate
execution proof; the exact comparison below may allow the build to continue with
coherent proofs, but never substitutes or rebinds the decision receipt. Any
difference outside the allowed metadata is a typed owner/recoverable stop,
never a model re-review, a silent rebind or a Campaign.

## Exact equivalence context

Compare canonical values (sorted where collections are unordered):

- receipt MAC valid under the runtime broker bearer;
- identity-facts context, plan SHA/revision, spec SHA (or both absent), stage and
  root binding;
- pin and runtime/builder identity (image, digest, policy revision);
- canonical identity facts: store path, deriver, NAR hash and sorted outputs;
- observed root, fact count and closure-manifest SHA;
- canonical source evidence and source/output digests;
- inventory/evidence-bundle SHA, candidate/base binding;
- policy catalogue/profile/policy SHAs;
- decision-content integrity is checked separately; it is not a fresh-proof
  context or receipt selector;
- delegation project/matter/use context/criterion/revision/deadline, active and
  not revoked.

Allowed differences: challenge nonce/operation id, observation timestamps and
the MAC bytes. Stage is compared semantically; the `SPEC` wire default may be
absent. All other differences fail closed.

Invariant: the existing decision content, stage, provenance,
`identity_facts_receipt_digest`, `content_sha256`/`decisionContentSha256` and raw
review are byte/digest-unchanged before and after recovery. Lookup uses only the
existing `identity_facts_receipt_digest` plus exact plan/stage; no nonce/context/
field may be added to the decision.

## Positive cases (later implementation)

1. Licence-gated build -> signed receipt -> normal Lead review + v4 decision ->
   fresh build with only nonce/operation difference -> exactly one environment
   spec, one Campaign, zero extra model calls.
2. Same as 1 with a restart after decision and before the fresh build; durable
   review/decision/receipt are reused.
3. Same as 1 with a restart after the fresh build; no duplicate Campaign,
   decision, reservation or model call.
4. Decision-bound receipt is older than another plan receipt; selection uses the
   decision identity, not latest, and the environment is not silently changed.
5. Exact replay of the positive journey returns the same Campaign.

## Negative cases (later implementation)

1. Missing receipt -> typed `LICENSE_IDENTITY_FACTS_REQUIRED`/WaitOwner.
2. Invalid/replaced MAC -> typed failure, no Campaign/model.
3. Expired delegation -> WaitOwner; revoked delegation -> WaitOwner.
4. Facts differ (store/deriver/NAR/outputs), root differs, fact count/closure
   differs -> fail closed, no equivalence.
5. Plan/spec/stage/root-binding differs -> fail closed.
6. Source evidence/source-output hash differs -> fail closed.
7. Candidate/base, inventory/evidence-bundle, runtime/builder or policy SHA
   differs -> fail closed.
8. Ambiguous multiple receipts with different contexts -> fail closed, no
   arbitrary first/latest choice.
9. Nonce-only difference with all exact facts is the only allowed positive
   metadata difference.
10. Review re-entry after a decision must not create a second model call or a
    duplicate decision; the current probe expects the typed idempotency conflict
    and it must not be swallowed.
11. Using `content_sha256`/`decisionContentSha256` as a receipt selector must not
    resolve the receipt or be accepted as valid.

## Existing oracle/probe

- `c6d32b8e` (tests only) is the current negative probe. It asserts the known
  current failure and is **not** a positive recovery test.
- `autopilot-receipt-analysis-20261124/ANALYSIS.md` records the exact receipt
  field delta: changed nonce/operation/digest; equal pin/plan/spec/root/facts.
- Existing canonical checks remain `cargo fmt`, scoped clippy, core-bin tests
  and `cargo xtask check-container` in the dev image; no model/provider/image/
  stack is needed for the deterministic fake gateway/builder tests.

## Acceptance criteria for a future implementation

- Positive: one model review/decision, one Campaign, no duplicate dispatch or
  reservation across the normal and restart paths.
- Negative: every divergence above is typed, fail-closed and leaves no Campaign.
- No new database table, column, stage or provenance field. Only existing
  decision data and existing receipt rows may be read; if the lookup is
  insufficient, implementation stops for a separate proposal.
- Evidence must include exact commit/tree, test logs, receipt field diffs,
  exit codes, cleanup and the list of intentionally skipped host-boundary tests
  (bwrap/provider) as SKIPPED/NOT_TESTED, not PASS.
