# Contract: Owner autonomy exceptions

**Status:** implemented ADR-0051 W8. **Owner:** Core. **Version:** 1.
**Related:** [ADR-0051](../architecture/decisions/ADR-0051-core-configurable-kernel.md),
[plan consistency review](plan-consistency-review.md), [local config](local-config.md).

## Purpose and authority

A bounded autonomy charter can require an explicit human exception for a
reserved action, unallowed external effect, risk outside policy or budget
exhaustion. An exception is a durable, exact, one-way Owner decision bound to a
canonical draft digest and request. Models may propose a draft but cannot
create, decide or rely on an exception; pending exceptions are never
auto-approved. Never-delegable effects cannot be exempted even if an `APPROVED`
row exists.

## Domain and persistence

- Existing table `autonomy_exceptions` (migration `0115`) stores `PENDING`,
  `APPROVED`, `DENIED`, `EXPIRED`, `CANCELLED`; content fields are immutable,
  rows are never deleted.
- `PolicyDraft` binds `projectId`, `effect`, ordered `parameters`, `external`,
  `riskClass` and optional cost/budget observations into a canonical SHA-256
  digest.
- Never-delegable effects: `credentials`, `secret_access`, `isolation`,
  `production`, `deployment`, `destructive_migrations`, `data_deletion`,
  `security_exceptions`, `policy_changes`, `scope_widening`. These fail closed
  before exception evaluation/lookup.
- Approval is active only when status is `APPROVED`, the exact project,
  request binding (including project-scoped `None`), draft content and digest
  match and the optional expiry has not passed. Changing any parameter or
  reusing for another request/candidate/effect is refused.
- `expires_at` is optional. Due `PENDING` rows transition to `EXPIRED` on list/
  get/gate; deciding an expired row returns `AUTONOMY_EXCEPTION_EXPIRED`.
  Decided rows never change; exact same decision replay is idempotent; a
  different decision returns `AUTONOMY_EXCEPTION_ALREADY_DECIDED`; wrong digest
  returns `AUTONOMY_EXCEPTION_DIGEST_MISMATCH`.

## Operator routes (both API routers)

- `GET /autonomy-exceptions?project_id=&status=` — bounded newest-first list,
  expires due pending rows, returns `{exceptions}` (no secrets/prompts).
- `GET /autonomy-exceptions/{id}` — inspect exact exception.
- `GET /projects/{id}/autonomy-exceptions?status=` — project list.
- `POST /projects/{id}/autonomy-exceptions` — create a `PENDING` exception with
  bounded camelCase input (`requestId?`, `kind`, `effect`, `parameters?`,
  `external`, `riskClass`, cost fields, `rationale`, `idempotencyKey`,
  `expiresAt?`). `requestId` accepts a Lead or intake request id and resolves
  to the Lead request binding. Reject forbidden effects with
  `AUTONOMY_EFFECT_FORBIDDEN`. Exact idempotency replay returns the existing row.
- `POST /autonomy-exceptions/{id}/decide` — `{expectedDigest, decision:
  "APPROVE"|"DENY", reason}`. Actor is the authenticated local Owner. Exact
  replay is idempotent; stale/expired/decided conflicts are typed conflicts.
- Audit events: `autonomy.exception_requested` (creation only — including a
  Core gate creating its pending exception) and `autonomy.exception_decided`
  (actual decision or expiry), with id/project/request/kind/status/actor/digest
  only. Rationale/parameter bodies and secrets are not copied into events.

## Enforcement points

| Flow | Rule |
| --- | --- |
| Autonomous start reserved matter | Objective matching a reserved matter requires an exact request-bound `RESERVED_ACTION` exception (forbidden matters fail closed). A blocking gate records one `PENDING` exception and returns typed `AUTONOMY_EXCEPTION_REQUIRED` (autopilot waits for the Owner, never fails the Lead). |
| Delivery merge (`POST /campaigns/{id}/candidates/{cid}/delivery` `MERGE` and direct `POST .../pull-request/merge`) | When an active project autonomy charter reserves `merge_protected_branch` or disallows the external merge, the draft (campaign/candidate/commit/PR/method parameters) requires an exact approved exception before any GitHub write. |
| Repair-cycle budget | When an active charter's optional `maxRepairCycles` is reached, Core creates/uses an `OVER_BUDGET` exception draft bound to campaign/candidate/commit and refuses until approved. |
| Tool-install budget | Existing dynamic-tool/charter budget exhaustion remains a hard technical/policy refusal; it is not silently waived by a model or a generic exception. |

The gate is deterministic. Approving an exception re-enqueues the bound
autonomous request (when not already bound to a Campaign); the same readiness,
Charter, funding, scope and Quality Gate checks still run. Approval is
non-transferable.

## Office UI

- Decision Inbox loads pending exceptions and renders exact effect, kind,
  risk/external, parameters, rationale, expiry, digest and a typed status for
  loading/empty/error/forbidden/stale/expired/already-decided states. It submits
  the exact loaded digest with a required reason via Core only; stale conflicts
  reload the list and show an explanatory status.
- Request workspace shows request-bound exception history/status and links to
  the real Decision Inbox decision surface.
- EN/ES catalogs, keyboard/ARIA labels and responsive layouts are covered by
  component tests; the real browser journey approves a pending delivery
  exception through Decision Inbox and verifies the autonomous fixture request
  proceeds to accepted Gate.

## Residual

Never-delegable effects are enforced before lookup; generic non-forbidden
project-scoped exceptions created through the API are stored/audited but only
authorize flows whose request binding matches exactly. Live provider/browser
Compose and real host Tailscale behavior are `NOT_TESTED`; deterministic
fixture browser evidence is recorded under `docs/evidence/w8-core-2026-12-23/`.
