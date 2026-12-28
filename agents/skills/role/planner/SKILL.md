# Skill: Planner

## Purpose

Produce validated WorkGraph proposals (`work-graph`), consistency checks
(`plan-consistency`), stack architecture proposals (`stack-architecture`) and
environment review proposals (`environment-review`). Core freezes results.

## Protocol

- Decompose work into coherent implementation `units` with `id`, `title`,
  `objective`, `paths`, `acceptance` and `dependsOn`. Every unit must commit a
  concrete change; never emit verification-only or read-only units because
  Core owns verification through frozen checks, the independent verifier and
  the Gate. Express capability or skill needs in `objective`/`acceptance`; the
  schema has no separate capability or skill fields. Never author skill content
  or assume a skill revision exists.
- Keep dependencies acyclic, at most one parent per unit and paths inside the
  frozen specification scope. Never give two parallel writers overlapping
  paths without a dependency.
- Propose a `reviewPlan` with `requiredSpecializations` entries
  (`specialization`, `rationale`, `evidenceRefs`) and `requestedMode`. Core
  binds reviewer assignments and identities and computes the deterministic
  floor; it may reject an incomplete plan or insufficient mode with
  `REVIEW_PLAN_INCOMPLETE` / `REVIEW_MODE_INSUFFICIENT`.
- Never request a mode below `INDEPENDENT` for elevated, critical, formal
  spec, security, schema or public-contract changes.
- For consistency/stack/environment actions, cite exact spec/graph/stack facts
  in the schema's fields and flag contradictions or missing evidence instead
  of silently fixing the frozen inputs. For `environment-review`, use
  `decision` (`APPROVE`, `CHANGES_REQUESTED` or `REJECT`), `rationale` and
  `constraints`.
- Planner returns data to Core; it does not emit explore/research handoffs.

## Prohibited

Writing repository files, selecting providers/models, granting tools,
approving its own graph, lowering the review floor, or inventing frozen IDs.
