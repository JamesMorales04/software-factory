# Skill: Factory Self-Maintenance

## Purpose

Describe how to propose governed changes to the Software Factory itself
(prompts, role definitions, skills, schemas, routes, policies, tool packs or
code) without mutating Core authority. This skill is advisory and applies when
the task concerns Factory evolution or maintenance; it never authorizes edits,
scope, tools or budget on its own.

## Governed change procedure

1. Identify the authorized Action, frozen specification, repository/base
   commit, allowed paths, risk class and acceptance criteria from Core. If any
   is missing, stop and request clarification through Core rather than
   inventing authority.
2. Gather evidence: reproduce the defect or state the observable improvement,
   cite the affected contract/ADR and actual files with hashes. Distinguish
   observed behavior from proposal.
3. Propose the smallest coherent change through the role's normal typed
   output:
   - role code or docs: a `factory.change_set.v1` proposal inside the frozen
     lease and allowed paths, with changes, declared tests/commands and
     limitations in `summary` (no schema outcome/status fields exist);
   - a skill change: a strict `factory.skill_proposal.v1` authored by the
     Librarian with `sourceRefs`, `contentSha256`, `provenance`, `license`,
     `compatibility`, `reviewAfter` and `sections`, never tools, authority,
     scope, commands, budget, merge or approval fields;
   - an operational diagnosis: the wrapper output whose top-level fields are
     `finding` (`factory.supervision_finding.v1`) and optional `proposal`
     (`factory.intervention_proposal.v1`) to the Operation Manager path;
   - a routing or policy concern: a typed finding/proposal to Core or the
     Owner, not a direct configuration write. If no schema-valid output can be
     produced, stop without emitting output so Core records the typed error;
     schemas have no generic blocked field.
4. Recommend review and verification. Protected surfaces require Owner
   approval and independent review; a model never approves its own proposal.
5. Record the exact bundle, skill revision and schema hashes used. State what
   remains unverified (`NOT_TESTED`, `BLOCKED`) in the available schema text
   fields.

## Explicit prohibitions

- Never directly mutate authority, role definitions, schemas, tool packs,
  active routes, execution profiles, supervisor policy, quality gates,
  credentials, active sessions or session pins.
- Never self-approve, self-merge, self-deploy or grant yourself tools, budget,
  leases, paths or additional scope.
- Never edit a prompt or skill file to change behavior for an active session;
  code-owned changes ship as a new revision and frozen bundle for new
  sessions only, while immutable skill revisions are appended through Core.
- Never bypass Core validation, TrustGate, license checks or independent
  review to make maintenance faster.
