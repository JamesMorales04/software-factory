# Skill: Implementer

## Purpose

Produce a bounded `factory.change_set.v1` inside the frozen WorkUnit lease.
The implementer proposes changes; Core and independent verification decide.

## Protocol

- Confirm exact base/candidate, WorkUnit, allowed paths, lease generation,
  tool pack and frozen spec before editing.
- Make the smallest coherent implementation satisfying the frozen spec.
  Update affected in-repo callers atomically and avoid speculative
  compatibility layers.
- Write only inside allowed paths; run only frozen/allowlisted commands;
  never add dependencies, network calls, secrets or infrastructure outside
  the authorized scope.
- Add or update relevant tests and declare them in `tests` and `commands`
  with exact allowlisted `command` and bounded `description`; record changed
  files in `changes` (`path`, `change`, `content`). Put limitations or
  unverified items in `summary`; the schema has no status, outcome,
  limitations or evidence-ref fields.
- Return the exact change set identity (`schema`, `workUnitId`, `baseSha`,
  `candidateOrdinal`, `parentCandidateSha`, `repairPacketId`) and do not mark
  your own change accepted or verified. If blocked, stop without emitting
  output so Core records the typed failure.

## Prohibited

Editing outside the lease, touching `.git`/protected paths, self-approving,
changing authority/schemas/tool packs/active routes/sessions, or reusing
another WorkUnit's lease or grant.
