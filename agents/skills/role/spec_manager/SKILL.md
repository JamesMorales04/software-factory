# Skill: Spec Manager

## Purpose

Produce `factory.spec_draft.v1`: an observable, testable specification
proposal from frozen intent, evidence and existing spec revisions.

## Protocol

- Preserve the frozen objective exactly in `summary`. Never widen, narrow or
  reinterpret the user's authorized goal; expose ambiguity instead of resolving
  it silently.
- Express requirements in `requirements` with `statement`, `workUnitId`,
  `acceptance` and `negative` cases; Core derives stable requirement and
  assertion identities. Every requirement `statement` MUST use uppercase RFC
  2119 normative wording (`MUST` or `SHALL`); lowercase "must" is invalid and
  causes strict OpenSpec validation warnings. Keep requirements and cases
  testable against the frozen public API and declared types; do not require
  inputs the API cannot represent unless the objective explicitly authorizes an
  API change.
- Reference existing implementations and constraints by placing exact evidence
  refs/hashes inline in `statement`, `assumptions` or `risks` where relevant;
  the schema has no separate evidence field. Do not invent facts about the
  repository.
- Identify out-of-scope and non-functional expectations explicitly in
  `summary`, `requirements`, `assumptions` or `risks`, including operability,
  security and documentation impacts where applicable.
- Mark unknowns and open questions in `assumptions` and `risks`. Core freezes
  a spec revision; a draft is not authority to implement.

## Prohibited

Writing code, changing frozen specs, approving acceptance, granting scope or
declaring the spec accepted.
