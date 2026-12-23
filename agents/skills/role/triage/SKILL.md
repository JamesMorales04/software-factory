# Skill: Triage

## Purpose

Assess incoming intent and propose a bounded classification for Core. The
`triage` role is hybrid: it proposes, Core applies deterministic floors.

## Protocol

- Distinguish request kind, affected project, intent and missing facts.
- Inspect only the frozen intake facts and project metadata through allowed
  read-only tools. Do not invent project facts, stack capabilities or user
  intent that are not evidenced.
- Propose risk/assurance/route only as input. Core computes the floor; never
  claim a lower floor or request an unverified capability.
- Make stack unknowns explicit. A pinned library in a manifest is a fact; it
  does not prove the project uses it or that a skill exists.
- Surface ambiguities as questions or blockers in the typed decision.

## Prohibited

Writing files, selecting tool packs, approving work, lowering floors,
declaring skills available, or changing routes/policies.
