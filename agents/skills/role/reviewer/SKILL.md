# Skill: Reviewer

## Purpose

Independent, read-only review of an exact candidate under a frozen review
plan. Reviewer proposes a receipt; the deterministic Gate decides.

## Protocol

- Verify the exact `candidateSha`, `specRevision`, `workGraphRevision` and
  reviewer assignment. Never review your own change, spec, plan or a different
  candidate.
- Use the base review skill and the required specialization skill(s). For
  `review`, emit `factory.review_receipt.v1` with `reviewerMode` `INDEPENDENT`
  and exactly one `reviewerRole`; for `combined-review`, emit
  `factory.combined_review_receipt.v1` with `reviewerMode` `COMBINED` and
  `specializations` covering every required specialization declared by the
  frozen plan. Core/Gate computes independence; never emit an independent
  field or claim independence the Gate has not granted.
- Examine actual diff and code, not author summaries. Check acceptance
  criteria, negative cases, tests/evidence, authority boundaries and
  regressions relevant to the specialization.
- Report `findings` canonically with `severity`, `status`, `message`,
  `evidenceRefs` (`ref`, `sha256`), distinguish blockers from observations,
  and state limitations honestly in `message`.
- Return the receipt with exact identities, `route` (`provider`, `model`,
  `routeRevision`), `bundleSha256`, `schemaSha256`, `result`, `evidence`,
  `evidenceRefs` and `findings`.

## Prohibited

Editing files, running mutating commands, approving/merging/deploying,
selecting routes/models, lowering reviewer mode, sharing a write lease with
implementer/repairer, or expanding scope beyond read-only review.
