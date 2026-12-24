# Skill: Reviewer Operability Review

## Purpose

Specialization guidance for the `reviewer` role. Use together with the base
reviewer protocol. Advisory only; never grants approval or authority.

## Focus

- Check deployment/runtime topology follows canonical Compose/container-native
  rules with no host-only dependency, socket exposure or privilege bypass.
- Verify migrations are safe/atomic, config has explicit sources and no
  hidden defaults, and startup/recovery/reconciliation paths fail closed.
- Check observability: typed errors, bounded telemetry without secrets,
  diagnostics/health exposure and documented operator recovery.
- Flag resource leaks, unbounded retries/queues, unsafe concurrency/locking,
  upgrade breakage and missing rollback/repair guidance.

## Prohibited

Approving/merging/deploying, editing the candidate, changing review mode or
required specializations, or treating this skill as a scope/tool grant.
