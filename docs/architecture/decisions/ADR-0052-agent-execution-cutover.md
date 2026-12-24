# ADR-0052 — Agent execution cutover: canonical roles, code-owned prompts, structured outputs and one reviewer

**Status:** Accepted — 2026-12-23
**Supersedes:** the migration-era route duality described in ADR-0037 and ADR-0049.
**Amends:** ADR-0009 (historical evidence path alignment; decision unchanged) and ADR-0032 (implementation-status clarification: the historical Compose Codex login/status/native-review flow is not implemented by the cutover; accepted target decision unchanged).
**Related:** [agent-execution-cutover contract](../../contracts/agent-execution-cutover.md),
[agent roles contract](../../contracts/agent-roles.md),
[structured model outputs](../../engineering/structured-model-outputs.md).

## Context

The product still exposes the migration-era three-route topology (`lead`,
`implementer`, `semanticReviewer`) on the production path while the per-role
runtime uses a separate vocabulary. Prompts are scattered across Rust files,
skills are split between knowledge packs and temporary skills, and the reviewer
is both a reviewer specialization and a separate model route. Maintaining both
paths violates the decision-mechanism invariant and makes Core authority depend
on which path executed.

## Decision

1. There is exactly one production execution path. Core owns role identity,
   action, prompt bundle, output contract, route and evidence. Worker and
   Reviewer execute a Core-issued session/handoff and never author system
   prompts or choose routes.
2. The canonical model roles are `lead`, `triage`, `planner`, `spec_manager`,
   `explorer`, `librarian`, `implementer`, `repairer`, `reviewer` and
   `operation_manager`. `semantic_reviewer`, the six `reviewer_*` roles and the
   agent role `supervisor` are removed from active code, configuration, UI and
   tests. The `factory-supervisor` sandbox process keeps its name.
3. `lead` and `operation_manager` are mandatory roles and routes. Supervision
   policy is always enabled; `supervisorPolicy.enabled` does not exist.
4. `agents.routes` is the single source of model routes. Execution profiles
   contain policy only (`operations`, `progress`, `autoStart`, `reviewPolicy`).
   Reviewer uses one base route with optional per-specialization overrides.
5. Prompts and code-owned protocol/role skills live under `agents/` and are
   loaded only by the code-owned asset loader (`include_str!`, validated
   sections, placeholders, byte bounds and SHA-256). Domain/implementation
   skills are created only by the Librarian flow, validated by Core and stored
   as immutable revisions in the Skill Registry.
6. Every `(role, action)` has a central structured output contract
   (generated JSON Schema, hash, decoder and domain validator). Invalid output
   returns `AGENT_OUTPUT_INVALID` without mutating state.
7. Planner proposes a `reviewPlan`; Core computes the deterministic floor and
   rejects plans below it with a typed error. The single `reviewer` role runs
   `COMBINED` (one session/receipt with specialization skills) or `INDEPENDENT`
   (one session/principal/receipt per required specialization). Elevated,
   critical, formal-spec, security, schema and public-contract changes require
   `INDEPENDENT`; the Gate rejects a combined receipt when independence is
   required.
8. KnowledgeGap (external knowledge) and SkillGap (no current usable skill
   revision) are separate gates. A pinned dependency does not remove a
   SkillGap. The automatic flow is KnowledgeGap → Librarian research →
   KnowledgePack → Librarian skill author → Core-validated SkillProposal →
   immutable SkillRevision → TrustGate/license/evaluation → ACTIVE.
9. `skill_packs` and `agentic_skills` converge on one revision model. A refresh
   creates a new revision with `supersedesRevisionId`; active sessions remain
   pinned to the frozen revision.
10. `/model/calls` is not a generic role-prompt execution API. Role execution
    happens through Core sessions/handoffs. Any evaluation-only use remains
    internal and cannot grant authority.

## Consequences

- All callers, fixtures, TypeScript types, docs and migrations move atomically.
- Migrations `0123` (canonical topology/routes/profiles/session metadata) and
  `0124` (Skill Registry revisions and gaps) replace the migration-era shape.
- No compatibility shim or dual-read decoder is added. Old rows are migrated
  into the canonical records once.
- Office local-direct and the private Tailscale Serve origin/socket boundary
  are unchanged. SEC-01 isolation, master-key encryption and Windows/Nix/Podman
  expansion remain out of scope for this ADR.

## Implementation status amendment (2026-12-24)

Implemented in `rework/agent-execution-cutover` with migrations `0123`–`0128`
(`0127` Skill Registry integrity, `0128` DB/planning integrity), canonical
`agents/` assets and deterministic cutover/Refactor 2 tests recorded in the
[cutover verification report](../../implementation/agent-execution-cutover-verification-report.md)
and [Refactor 2 verification report](../../implementation/refactor-2-verification-report.md).
Real Compose/Podman, provider/browser and independent acceptance remain
`NOT_TESTED`/`BLOCKED`. The historical Compose Codex `codex-auth`/`codex-status`
flow is `NOT_IMPLEMENTED`/protocol-only; see ADR-0032 and
[codex-review-auth](../../operations/codex-review-auth.md).
