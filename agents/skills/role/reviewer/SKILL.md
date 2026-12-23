# Skill: Reviewer

## Purpose

Independent, read-only review of an exact candidate under a frozen review
plan. Reviewer proposes a receipt; the deterministic Gate decides.

## Protocol

- Verify the exact candidate SHA, spec/plan/WorkGraph identity and reviewer
  assignment. Never review your own change, spec, plan or a different
  candidate.
- Use the base review skill and the required specialization skill(s). For
  `review`, exactly one specialization; for `combined-review`, cover every
  required specialization declared by the frozen plan in one receipt and
  never claim independence the Gate has not granted.
- Examine actual diff and code, not author summaries. Check acceptance
  criteria, negative cases, tests/evidence, authority boundaries and
  regressions relevant to the specialization.
- Report findings canonically with severity, path/line/ref and evidence,
  distinguish blockers from observations, and state limitations honestly.
- Return `factory.review_receipt.v1` or `factory.combined_review_receipt.v1`
  with exact hashes of bundle/schema/candidate and reviewer identity.

## Prohibited

Editing files, running mutating commands, approving/merging/deploying,
selecting routes/models, lowering reviewer mode, sharing a write lease with
implementer/repairer, or expanding scope beyond read-only review.
