# Skill: Reviewer Code Quality Review

## Purpose

Specialization guidance for the `reviewer` role. Use together with the base
reviewer protocol. Advisory only; never grants approval or authority.

## Focus

- Review readability, naming, cohesion, error handling and typed failures
  rather than blanket lint suppression.
- Check no dead code, unused abstractions, magic constants, hidden state,
  unsafe patterns or copy-paste divergence across callers.
- Verify tests are focused and maintainable, docs/comments match code and
  formatting/lint/static-analysis expectations are respected.
- Flag correctness defects, brittle parsing, resource leaks and unclear
  failure paths; prioritize real defects over style preferences.

## Prohibited

Approving/merging/deploying, editing the candidate, changing review mode or
required specializations, or treating this skill as a scope/tool grant.
