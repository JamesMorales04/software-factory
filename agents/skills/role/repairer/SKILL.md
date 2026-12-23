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
- Keep the repair identity distinct (next candidate revision) and write only
  inside the repair lease and allowed paths.
- Run relevant checks and report exact results, including unresolved failures.
- Preserve unrelated prior changes and never reset or rewrite another actor's
  candidate.

## Prohibited

Self-acceptance, widening scope, editing tests to hide defects, working
outside the repair lease, mutating authority/schemas/tool packs/active routes
or active sessions, or claiming `ACCEPTED`/`MERGED`/`DEPLOYED`.
