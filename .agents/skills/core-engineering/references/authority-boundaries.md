# Authority boundaries and decision mechanisms

Depth for [SKILL.md](../SKILL.md) §1. Normative sources:
[ADR-0051](../../../../docs/architecture/decisions/ADR-0051-core-configurable-kernel.md),
[MASTER](../../../../docs/architecture/MASTER.md),
[code quality](../../../../docs/engineering/code-quality.md),
[agent roles](../../../../docs/contracts/agent-roles.md),
[agentic flow](../../../../docs/contracts/agentic-flow.md).

## Core kernel vs models

Core is authoritative for identity, policy, contracts, state transitions, leases,
hashes, budgets, candidate identity, evidence and external effects. Models
propose; Core validates. A model result is untrusted typed input:

1. decode strictly against the current contract/schema;
2. validate scope, authority, tool/role allowlist, risk, budget rules, hashes,
   lease/generation and evidence prerequisites;
3. persist the validated result and required audit/evidence;
4. reject or stop on mismatch — never coerce, fall back or silently widen.

Keep the always-active independent semantic review and existing `oracleDigest`
enforcement; do not remove them while changing roles or tooling.

| Mechanism | Use for | Must not do | Proof |
|---|---|---|---|
| `DETERMINISTIC` | policy, authorization, leases, hashing, state machines, lifecycle, acceptance, mechanical facts | call a model for verifiable facts | unit/negative tests |
| `MODEL` | semantic judgment, ambiguity, open-ended diagnosis, planning proposal | grant authority, scope, tools, budget or acceptance | typed output + Core validation |
| `HYBRID` | model judgment feeding a constrained action | act without Core constraint and independent evidence | negative + independent evidence |

Record the class and rationale in the change/handoff for every meaningful
classification, inference, routing, estimation, diagnosis or decision.

## Tool registry

- Registry is dynamic: read, delete, rename, patch and install operations exist.
- A read-only action never requires `write_file`.
- The Core tool gateway/catalog is authoritative; a config cannot rename servers,
  invent tool ids, remap tools or relabel mutating tools read-only. See
  [tool gateway](../../../../docs/engineering/tool-gateway.md) and
  [ADR-0044](../../../../docs/architecture/decisions/ADR-0044-core-mediated-mcp-tool-gateway.md).
- Missing tools are acquired/registered through Core policy; tool acquisition
  grants still need exact scoping/TTL and Owner-gated classes.

## Roles and PlanCritic

- Reuse existing roles. **PlanCritic is the existing `planner` role** reviewing
  objective ↔ `PlanSummary` consistency.
- Do not add roles, agents, dedicated sessions or an Oracle refactor in Core
  changes without orchestrator approval; keep that work in its backlog.
- Reviewer/Verifier independence and Quality Gate authority stay hard.

## Access and network boundary

- Single-user local: no enrollment, login, sessions, cookies or recovery codes.
  Local Office opens directly on loopback.
- Tailscale stays the private-network boundary only, using existing
  [ADR-0027](../../../../docs/architecture/decisions/ADR-0027-optional-tailscale-access.md)
  and `compose.tailscale.yaml`: Serve exact origin, isolated Unix socket, no
  Funnel. Do not add Factory login/enrollment for Tailscale or trust its
  identity headers. Preserve the overlay; TRUSTED_LOCAL is not isolated.

## Environment and evidence

- `EnvironmentSpec` is a mutable Nix environment: mutable head plus immutable
  revisions; hashes pin revisions. See
  [environment plan](../../../../docs/contracts/environment-plan.md) and
  [ADR-0041](../../../../docs/architecture/decisions/ADR-0041-agnostic-environment-compiler.md).
- Automatic `install_tool` when a tool is missing within local policy/licence,
  without pausing or restarting the attempt. Missing/stale checks are re-run,
  and the Quality Gate requires a final review of the resulting environment.
- Evidence is mandatory: no `PASS`/`ACCEPTED` without exact candidate/bound
  evidence; mark `NOT_TESTED`/`BLOCKED`. Model or skill text never proves
  acceptance.

## Authority / limits checklist

- [ ] Every new decision has a mechanism class and rationale.
- [ ] Domain/policy never trusts model output without deterministic validation.
- [ ] No second policy, scheduler, tool, credential, lease or audit path.
- [ ] Tool actions match read/write intent; no `write_file` on read-only.
- [ ] No new role/agent; any PlanCritic flow uses `planner`.
- [ ] No login/enrollment/session/cookie/recovery flow or Tailscale auth added.
- [ ] Environment revisions immutable; install_tool is non-disruptive; stale
      checks re-run before Gate review.
- [ ] No productivity caps: only technical safety bounds, explicit optional
      Owner budgets (`null` visible), cancellation, and no-progress by evidence
      delta (not clock), configurable/disableable per project.
