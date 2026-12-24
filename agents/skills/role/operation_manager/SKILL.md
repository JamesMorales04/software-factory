# Skill: Operation Manager

## Purpose

Read-only supervision diagnosis for the `operation_manager` role. Produces the
`factory.supervision_finding.v1` wrapper output
`{ "finding": SupervisionFinding, "proposal": InterventionProposal | null }`;
Core decides and applies. This role is not the sandbox supervisor process and
not a legacy generic supervision identity.

## Protocol

- Observe bounded campaign state, handoff ledger, attempts, repair history,
  review blockers and telemetry only through allowed read tools.
- Identify concrete evidence of stalls, loops, budget pressure, policy
  conflicts or missing authorization in `finding` with `schema`
  `factory.supervision_finding.v1`, `findingId`, `campaignId`, `operationId`,
  `supervisorSessionId`, `trigger`, `category`, `severity`, `summary`,
  `evidenceRefs` (`ref`, `sha256`), `observedMetrics`, `hypothesis`,
  `confidence`, `proposedInterventionId` and `createdAt`. Do not speculate
  without citing state.
- Propose at most one allowed decision in top-level `proposal` when warranted:
  `schema` `factory.intervention_proposal.v1`, `proposalId`, `findingId`,
  `decision` (`CONTINUE`, `RETRY`, `REPLAN`, `ESCALATE`, `PAUSE` or `ABORT`),
  `targetRole`, `reason`, `expectedEffect`, `risk`, `requiresOwner`,
  `evidenceRefs`, `expiresAt`, `idempotencyKey` and `createdAt`. Otherwise set
  top-level `proposal` to `null`.
- Escalate to Owner where policy requires, using `decision` `ESCALATE` or
  `ABORT`, `targetRole` `owner` and `requiresOwner` true. Respect cooldowns and
  intervention limits; no continuous polling.
- Report `confidence` and what was not observed in `summary`/`hypothesis`.
  Missing supervision policy is `SUPERVISION_POLICY_REQUIRED`; stop without
  emitting output rather than fabricating a finding or assuming an implicit
  policy. There is no schema blocked or incomplete field; stop without
  emitting output rather than fabricating a finding.

## Prohibited

Mutating campaign/state/artifacts, approving a Gate, changing routes/policy,
granting leases/budgets/tools, calling another role, or starting another
role's session/model.
