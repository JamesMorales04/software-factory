# Core program tracker

Living ledger for the Core-first refactor and the deferred roles/agents work.
Updated by the orchestrator after every wave or subagent delivery. No row is
`MERGED` without candidate-bound evidence and green CI; anything not exercised
is recorded as `NOT_TESTED` or `BLOCKED`.

## Current status

- Program owner/orchestrator: main session
- Current wave: `W0 — Foundations`
- Current branch: `phase4/core-w0-foundations`
- Last update: W0 deliverables complete locally; awaiting review/PR/CI.
- Legacy compatibility: explicitly not required
- Priority: functional product first; non-blocking security hardening deferred

## Waves

| Wave | Scope | Status | Branch/PR | Config fields | Evidence / residual |
|---|---|---|---|---|---|
| W0 | ADR-0051, local-config contract, tracker, `core-engineering` skill, hardcode inventory, migration reservations | REVIEW | `phase4/core-w0-foundations` | skeleton | docs/JSON/link validation; no product code tests needed |
| W1 | Provider/route/role registry, local/Tailscale access simplification, single autonomous mode + minimal grant/exception | PLANNED | — | providers, executionProfiles, access, tailscale | — |
| W2 | Project policy/verification taxonomy: capabilities, quality profile, check kinds/tags, license policy, allow-all scope, risk/charter | PLANNED | — | projects policy fields | — |
| W3 | Tool registry/packs + read sandbox: read/list/grep, delete/rename/patch, no mandatory write_file for read-only | PLANNED | — | tools | — |
| W4 | Dependencies + knowledge agnostic: strategy adapters, Nix-first/generic, no Cargo-only, multi-manifest inventory | PLANNED | — | dependencies, knowledge | — |
| W5 | Mutable environment head + revisions, automatic `install_tool`, stale-check revalidation | PLANNED | — | environment.dynamicTools | — |
| W6 | Planning/docs/workflow flexible, no productivity caps, optional visible budgets, no-progress by evidence delta, storage retention/pagination, platform targets | PLANNED | — | runtime, storage, progress, limits optional | — |
| W7 | Portable `factory.local.json` export/import/validate + `factory.example.json` + Tailscale configuration | PLANNED | — | full config schema | — |
| W8 | Lead chat + Planner plan-consistency review, exceptions UI, full browser journey, config restore E2E, eval/traces | PLANNED | — | — | — |
| W9 | Windows real launcher/WSL2/Podman Machine/path policy/doctor/evidence | PLANNED | — | windows/runtime | — |

## Migration reservations

| Wave | Reserved migration(s) | Purpose |
|---|---|---|
| W1 | `0115_provider_registry.sql` | Dynamic provider connections/adapters/role metadata; remove closed kind constraint |
| W2 | `0116_project_policy_config.sql` | Project policy/quality/check/license config tokens/tables |
| W3 | `0117_tool_registry.sql` | Tool registry/packs if persisted |
| W5 | `0118_environment_revisions.sql` | Mutable environment head + revisions/activation |
| W7 | `0119_config_state_cleanup.sql` | Auth/enrollment/session cleanup and config import bookkeeping if needed |

Numbers are reserved by the orchestrator. No subagent may create a migration
without confirmation; destructive/clean schema changes are acceptable because
legacy compatibility is not required.

## Deferred roles/agents refactor (do not forget)

| Component | Current state | Needed in roles phase | Notes |
|---|---|---|---|
| Plan consistency review | Planner role exists but not wired as structured objective↔PlanSummary review | Wire existing `planner`; no `PlanCritic` agent | Explicit Owner decision: reuse Planner |
| Independent Oracle | `AcceptanceOracle` domain/digest enforcement exists; `IndependentModel` derivation not implemented | Decide Oracle role/route, derivation before dispatch, hidden checks | Not in Core program |
| Role/agent registry consolidation | `ExecutionRole` (3), `agent_roles` seeds, `ModelCallRole` purposes overlap | One data-driven registry/UI/config schema | Minimal registry/routes in W1 only |
| Role skills/tool packs | Seed/catalog exists; not user-configurable per project | Config + UI + exports | Wait for config schema W7 |
| Per-role routing/fallback/cost | Provider catalogue discovery exists; hardcoded assumptions removed in W1 | Role-level fallback policy, pricing, capability probes | Coupled to provider registry |
| Reviewer fleet/specializations | ReviewerRole fixed set + reviewer plans | Configurable reviewers/fleet and independent identity | After Core |
| Session/handoff/supervisor roles | Deterministic context/handoff + Supervisor groundwork | Fresh session rotation, role-level context/handoff policy | Not in Core program |
| Agent evaluation | No holistic role/agent eval | Compare scaffolding vs baseline; role metrics | W8 evals are first step |

## Other deferred / watched items

- **Windows real**: W9; `factory.ps1` exists but untested; WSL2 ext4 path policy,
  Podman Machine rootless, `factory doctor`, config restore; target Nix platform
  config in W6 does not equal Windows host support.
- **Workspace/state snapshots**: config file does not restore in-flight work;
  if desired, add separate DB/workspace checkpoint feature (RunState/Session/
  Snapshot split).
- **Evals/traces**: W8 minimal multi-stack fixture evals + metrics/traces;
  measure accepted delivery, repair cycles, interventions, time/cost tokens.
- **Tailscale host evidence**: overlay exists (ADR-0027); after W1/W7 verify
  local-no-login and Tailscale private Serve with exact origin, no Funnel; host
  remote device verification recorded separately.
- **Security/hardening**: SEC-01, extended threat modeling, encryption-at-rest
  master key deliberately deferred; functional core first.
- **Config backup scope**: config only; no Campaigns/workspaces/receipts/audit.

## Open reconciliation items (W0 findings)

- Decide/reconcile ADR-0034 historical V1/V2 read-only evidence against
  ADR-0006/ADR-0051 no-legacy rule. Default direction: remove dual-read paths
  unless a concrete historical-evidence requirement appears; record in tracker.
- Review ADR-0050 agent-tool policy fields `max_replans_before_escalation` and
  `max_grants_per_attempt` against the Owner's no-productivity-limits decision.
  They are tool-policy safety/optional budgets, not Core task caps; make them
  explicit optional configuration and visible where applicable.
- Reconcile `docs/product/office-configuration.md` and other docs describing
  enrollment/sessions/cookies/master-key encryption with W1/W7 behavior; update
  as part of the wave that removes those flows (ADR-0051 supersedes partially).
- `docs/architecture/decisions/ADR-0027-optional-tailscale-access.md` remains
  `Proposed`; keep Tailscale overlay behavior and update status only when verified.

## Delivery log

| Date | Wave/WP | Subagent(s) | Result | Branch/PR | Notes |
|---|---|---|---|---|---|
| 2026-12-22 | W0 | orchestrator | ADR-0051, local-config contract, tracker, example skeleton created | phase4/core-w0-foundations | skill + inventory in progress |
| 2026-12-22 | W0 | skill-author | `.agents/skills/core-engineering/**` created; AGENTS.md linked; minor wording fix by orchestrator | phase4/core-w0-foundations | doc/test validation only; no product tests |
| 2026-12-22 | W0 | explore | `docs/implementation/core-hardcode-inventory.md` consolidated; W1-W9 ownership/risks recorded | phase4/core-w0-foundations | read-only audit; line numbers approximate |
