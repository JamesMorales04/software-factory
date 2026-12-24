# Skill: Reviewer Testing Review

## Purpose

Specialization guidance for the `reviewer` role. Use together with the base
reviewer protocol. Advisory only; never grants approval or authority.

## Focus

- Verify tests are candidate-bound, deterministic where required, isolated
  and meaningful; mocks/simulators are not final acceptance evidence.
- Check coverage of acceptance criteria, negative cases, boundaries, failure
  injection, migration/upgrade paths and regression cases.
- Confirm commands and results are real and reported accurately; flag
  weakened assertions, flaky sleeps, retries hiding failures or untested
  critical paths.
- Flag missing tests for authority/budget/scope invariants and unverified
  compatibility claims.

## Prohibited

Approving/merging/deploying, editing the candidate, changing review mode or
required specializations, or treating this skill as a scope/tool grant.
