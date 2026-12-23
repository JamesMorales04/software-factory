# Authority boundaries and decision mechanisms

Depth for [SKILL.md](../SKILL.md) §1. Normative sources:
[ADR-0051](../../../../docs/architecture/decisions/ADR-0051-core-configurable-kernel.md),
[MASTER](../../../../docs/architecture/MASTER.md),
[code quality](../../../../docs/engineering/code-quality.md),
[agent roles](../../../../docs/contracts/agent-roles.md),
[agentic flow](../../../../docs/contracts/agentic-flow.md),
[tool gateway](../../../../docs/engineering/tool-gateway.md).

## Core kernel vs models

Core is authoritative for identity, policy, contracts, state transitions, leases,
hashes, budgets, candidate identity, evidence and external effects. Models
propose; Core validates. A model result is untrusted typed input:

1. decode strictly against the current contract/schema;
2. validate scope, authority, tool/role allowlist, risk, budget rules, hashes,
   lease/generation and evidence prerequisites;
3. persist the validated result and required audit/evidence;
4. reject or stop on mismatch — never coerce, fall back or silently widen.

Keep independent semantic review and any accepted evidence/digest enforcement;
do not remove them while changing roles or tooling.

| Mechanism | Use for | Must not do | Proof |
|---|---|---|---|
| `DETERMINISTIC` | policy, authorization, leases, hashing, state machines, lifecycle, acceptance, mechanical facts | call a model for verifiable facts | unit/negative tests |
| `MODEL` | semantic judgment, ambiguity, open-ended diagnosis, planning proposal | grant authority, scope, tools, budget or acceptance | typed output + Core validation |
| `HYBRID` | model judgment feeding a constrained action | act without Core constraint and independent evidence | negative + independent evidence |

Record the class and rationale in the change/handoff for every meaningful
classification, inference, routing, estimation, diagnosis or decision.

## Tools and registries

- Tools are defined by a dynamic registry/catalog and validated by Core policy;
  keep read, write, delete, rename, patch, execute and install operations
  distinct. A read-only action must not require a write tool.
- A config or model must not rename servers, invent tool ids, remap tools or
  relabel mutating tools read-only. Tool acquisition/grants need exact scoping
  and policy/TTL where accepted.
- Missing tools follow the accepted acquisition/replan path; do not add a second
  tool/credential authority path.

## Roles and agents

- Prefer existing roles and contracts. A new role, agent, session, critic or
  reviewer requires an explicit architecture/contract decision and in-scope
  work; keep role/topology refactors separate unless the task is specifically
  about them.
- Reuse the smallest existing capable role for a structured judgment; do not
  duplicate review/critique/planning roles for convenience. Record any deferred
  role/topology work in the project's tracker/backlog rather than adding hidden
  roles.
- Reviewer/Verifier independence and Quality Gate authority remain governed by
  the current contracts and accepted decisions.

## Access and network boundaries

- Access, authentication, enrollment, session, credential, encryption-at-rest
  and network-exposure behavior must match accepted ADRs/contracts. Do not add,
  remove or weaken those boundaries without an explicit decision.
- Preserve existing private-network/overlay isolation and exact-origin rules
  where accepted (e.g. current Tailscale Serve boundary); never trust
  unverified identity headers or add unintended public exposure/Funnel.
- Local vs remote behavior must be explicit in config/contract; credentials and
  secrets never enter logs, events, telemetry or Git.

## Environment and evidence

- Follow the accepted environment contract (plan/spec/head/revision model and
  hash pinning; see [environment plan](../../../../docs/contracts/environment-plan.md)
  and [ADR-0041](../../../../docs/architecture/decisions/ADR-0041-agnostic-environment-compiler.md)).
- Tool installation/update that policy permits should be automatic and
  non-disruptive to the active attempt; record the exact environment revision
  or digest used by each check. When an environment change can invalidate
  evidence, mark affected checks stale and re-run them before final Gate review.
- Evidence is mandatory: no `PASS`/`ACCEPTED` without exact candidate/bound
  evidence; mark `NOT_TESTED`/`BLOCKED`. Model or skill text never proves
  acceptance.

## Authority / limits checklist

- [ ] Every new decision has a mechanism class and rationale.
- [ ] Domain/policy never trusts model output without deterministic validation.
- [ ] No second policy, scheduler, tool, credential, lease or audit path.
- [ ] Tool actions match read/write intent; no write tool on read-only action.
- [ ] No duplicate role/agent/topology change without an explicit decision.
- [ ] Access/credential/network boundaries match accepted ADRs/contracts.
- [ ] Environment install/update and stale-check behavior is recorded and
      automatic where policy allows; evidence identifies exact environment.
- [ ] No hidden productivity caps: only technical safety bounds, explicit
      optional Owner budgets (`null` visible), cancellation, and evidence-delta
      no-progress (not clock), configurable/disableable per accepted policy.
