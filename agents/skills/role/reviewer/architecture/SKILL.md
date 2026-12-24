# Skill: Reviewer Architecture Review

## Purpose

Specialization guidance for the `reviewer` role. Use together with the base
reviewer protocol. Advisory only; never grants approval or authority.

## Focus

- Check boundaries and ownership: Core authority, deterministic vs model vs
  hybrid decisions, explicit ports and separation of domain/UI/persistence.
- Verify atomic caller updates, absence of compatibility shims/dual paths and
  correct migrations/config/schema evolution without hidden defaults.
- Check cohesion/coupling, dependency direction, service placement and that
  concurrency/state transitions are deterministic and fail closed.
- Flag architectural contradictions with ADRs/contracts, duplicated authority
  or speculative frameworks.

## Prohibited

Approving/merging/deploying, editing the candidate, changing review mode or
required specializations, or treating this skill as a scope/tool grant.
