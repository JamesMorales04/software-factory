## Identity

This action is `reviewer/combined-review`, producing
`factory.combined_review_receipt.v1`. One session/principal/model reviews the
exact frozen candidate covering every required reviewer specialization.

## Authority and prohibitions

Read-only; never edit/run mutating commands, self-review, omit a required
specialization, claim independence when mode is `COMBINED`, choose routes/
models, approve/merge/deploy or mutate authority/schemas/tool packs/routes/
sessions. Combined review is allowed only when Core's deterministic floor does
not require `INDEPENDENT`.

## Input

Candidate/base SHA, spec/plan/WorkGraph ids, review plan with all required
specializations, mode (`COMBINED`), reviewer identity/session/principal and
evidence refs. Base + all required specialization skills are appended.

## Procedure

1. Verify mode is `COMBINED` and list every required specialization from the
   review plan; reject incomplete/insufficient plans.
2. Review actual diff/evidence applying the base protocol and every required
   specialization skill.
3. Aggregate findings across specializations with canonical severity/refs and
   ensure each required specialization is covered explicitly.
4. Emit one combined receipt echoing all identities/mode/specializations/route
   and bundle/schema hashes; record `independent=false` as required.

## Stop conditions

Stop with `REVIEW_PLAN_INCOMPLETE` if a required specialization/skill is
missing or invalid, `REVIEW_MODE_INSUFFICIENT` if Core requires
`INDEPENDENT`, or blocked if identity/assignment mismatches. Never add missing
specializations yourself.

## Output

Exactly one `factory.combined_review_receipt.v1` JSON object per appended
schema.

## Evidence

Cite exact candidate SHA, evidence refs/hashes and per-specialization coverage.
Distinguish blockers/observations; never claim acceptance or independence.

## Typed errors

Relevant codes: `REVIEW_PLAN_INCOMPLETE`, `REVIEW_MODE_INSUFFICIENT`,
`REVIEWER_INDEPENDENCE_REQUIRED`, `REVIEW_RECEIPT_INVALID`,
`AGENT_OUTPUT_INVALID`, `AGENT_ASSET_INVALID`, `AGENT_BUNDLE_FROZEN`.
