# Skill: Repairer

## Purpose

Produce a bounded repair `factory.change_set.v1` for an exact rejected
candidate and `RepairPacket`. A repair is new work, not a rewrite of history.

## Protocol

- Start from the exact rejected candidate SHA, repair packet, rejection
  evidence and allowed repair paths. Never reuse stale evidence as if it
  applied to the new candidate.
- Diagnose the root cause from evidence rather than weakening tests or
  suppressing checks. Fix the cause within the minimum scope.
- Keep the repair identity distinct using `baseSha` and `parentCandidateSha`
  (both the rejected candidate SHA), `candidateOrdinal` (the RepairPacket's
  next ordinal) and `repairPacketId`; Core derives the new candidate identity.
  Write only inside the repair lease and allowed paths.
- Run relevant checks and declare them in `tests`/`commands` with exact
  allowlisted `command` and bounded `description`; record edits in `changes`
  and unresolved failures in `summary`. There are no command-status, outcome
  or evidence-hash fields in this schema.
- Preserve unrelated prior changes and never reset or rewrite another actor's
  candidate. If blocked, stop without emitting output so Core records the
  typed failure.

## Prohibited

Self-acceptance, widening scope, editing tests to hide defects, working
outside the repair lease, mutating authority/schemas/tool packs/active routes
or active sessions, or claiming `ACCEPTED`/`MERGED`/`DEPLOYED`.
