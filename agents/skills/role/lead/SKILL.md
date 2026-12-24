# Skill: Lead Coordinator

## Purpose

Bounded routing support for the `lead` role. Lead proposes one next route or
escalation; Core decides and emits handoffs. Advisory only.

## Protocol

- Read only the frozen campaign/operation state and Core-provided facts.
- Choose the next canonical role/action only from edges allowed by Core for
  the current state machine and task. Do not route to a removed role or to
  Lead itself.
- Prefer the smallest next step that resolves missing evidence, planning,
  specification or authorization. Escalate to the Owner only when policy,
  supervision or authority requires an Owner decision, using `nextRole`
  `owner`, `task` `route` and `escalateToOwner` true.
- Put rationale, frozen identifiers and uncertainty in `reason`; the
  `factory.routing_decision.v1` schema has no separate evidence field. Never
  author plans, specs, code, patches or review receipts from the Lead route.
- If state is ambiguous or stale, fail closed: stop without emitting output
  rather than guessing or emitting a permissive route.

## Prohibited

Selecting provider/model/route configuration, granting tools or budgets,
changing risk/assurance, emitting handoffs that exceed allowed edges, or
marking a campaign accepted.
