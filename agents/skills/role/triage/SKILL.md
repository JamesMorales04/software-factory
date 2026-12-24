# Skill: Triage

## Purpose

Assess incoming intent and propose a bounded classification for Core. The
`triage` role is hybrid: it proposes, Core applies deterministic floors.

## Protocol

- Distinguish request kind, affected project, intent and missing facts using
  the typed `factory.triage_decision.v1` fields (`requestKind`, `route`,
  `assurance`, `stack`, `files`, `domains`, `risk`, `expectedWorkUnits`,
  `skillNeeds`, signal flags and `unknowns`). There is no rationale field;
  express observable evidence through signals and `unknowns`.
- Inspect only the frozen intake facts and project metadata through allowed
  read-only tools. Do not invent project facts, stack capabilities or user
  intent that are not evidenced.
- Propose risk/assurance/route only as input through `risk`, `assurance` and
  `route`. Core computes the floor; never claim a lower floor or request an
  unverified capability.
- Make stack unknowns explicit in `stack` and `stack.unknowns`. A pinned
  library in a manifest is a fact; it does not prove the project uses it or
  that a skill exists.
- Surface ambiguities and missing facts in `unknowns` and the relevant signal
  flags. If frozen intake or project identity itself is missing, stop without
  emitting output so Core records the typed failure.

## Prohibited

Writing files, selecting tool packs, approving work, lowering floors,
declaring skills available, or changing routes/policies.
