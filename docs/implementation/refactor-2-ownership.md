# Refactor 2 — ownership y contratos de ejecución

**Base:** `2c93add6` (`rework/agent-execution-cutover`).
**Plan:** [next-refactor-plan.md](next-refactor-plan.md).

## Reglas

- Un solo owner por archivo compartido; `native/src/bin/core.rs` lo edita
  únicamente **R2-1** en esta ola. R2-2/R2-3/R2-4 dejan sus puntos de wiring
  documentados para el follow-up de integración.
- R2-2/R2-3/R2-4/R2-5 no editan archivos de otro package.
- Core sigue siendo la única autoridad; sin shims, alias, dual-read ni prompts
  libres de rol. `thinking` viaja en rutas portables y overrides de reviewer.
- Todo paquete commitea en su rama y reporta comandos/resultados exactos.

## Packages

| Package | Rama/worktree | Ownership principal | Objetivo |
|---|---|---|---|
| R2-1 | `rework/r2-1-gate-quality` / `/home/james/.cache/opencode/sf-r2-1` | `quality.rs`, `db/quality.rs`, `db/runtime_settings.rs`, `db/stage_telemetry.rs`, `bin/core.rs`, `agent_runtime/review_fleet.rs` solo Gate, `migrations/0126_*`, fixtures de quality | Eliminar `semantic_review_enabled` y el camino legacy de quality receipts/modelo; Gate canónico con `validate_review_gate_receipts`; migración de filas históricas; tests de Gate/independencia. |
| R2-2 | `rework/r2-2-intake-planning` / `/home/james/.cache/opencode/sf-r2-2` | `lead_model.rs`, `intake.rs`, `issue_intake.rs`, `db/intake.rs`, `db/lead.rs`, `planning/{architecture,docs,dod,environment,findings,helper_*,identity_facts,lead_classification,license_*,stack}.rs`, `planning/prompts.rs` | Migrar acciones de intake/planning a sesiones de rol/bundles/contratos; retirar prompts libres; informar wiring exacto de `bin/core.rs` (sin editarlo). |
| R2-3 | `rework/r2-3-config-ui` / `/home/james/.cache/opencode/sf-r2-3` | `agent_roles.rs`/`db/agent_roles.rs` solo endpoints de overrides si hace falta, `office/src/components/agent-roles/**`, `office/src/coreApi.ts`, `office/src/generated/**`, i18n/fixtures/tests de AgentRoles | Overrides de reviewer editables con dropdowns proveedor/modelo/thinking; regenerar tipos; sin editar `bin/core.rs` (documentar endpoints). |
| R2-4 | `rework/r2-4-runtime-office` / `/home/james/.cache/opencode/sf-r2-4` | `agent_runtime/api.rs`, `office/src/views/{Runtime,Skills,KnowledgePanel,AgentRoles,ExecutionProfiles}.tsx` y componentes `agent-runtime/**`/`agent-tools/**` solo si necesario, tests Office | Exponer/consumir DTOs completos de metadata, reviewer mode/independencia, bundle/schema/skills; pulir UI; sin editar `bin/core.rs`/`db` salvo coordinación. |
| R2-5 | `rework/r2-5-verification` / `/home/james/.cache/opencode/sf-r2-5` | `native/tests/**` nuevos, `scripts/ci/**` nuevos, reporte nuevo `docs/implementation/refactor-2-verification-report.md` | Tests/E2E deterministas de Gate/quality, intake/planning sessions, overrides/thinking, DTOs; auditoría; ejecutar suites y reportar `NOT_TESTED`/`BLOCKED`. |

## Contratos de integración

- `R2-1`: `validate_review_gate_receipts` es la única validación de receipts de
  reviewer en el Gate; receipts canónicos independientes (`ReviewReceipt`) o
  combinados (`CombinedReviewReceipt`); no se aceptan receipts del camino
  `SEMANTIC_REVIEWER` ni el flag `semantic_review_enabled`.
- `R2-2`: toda acción de planning usa `agent_assets::compose_bundle` y
  `output_contracts` con el schema exacto; las rutas/modelos salen de
  `agents.routes`; las acciones de Planner/Librarian quedan en su rol canónico.
- `R2-3`: proveedor/modelo/thinking se seleccionan con `<Select>`; los overrides
  de reviewer se editan por especialidad y persisten `thinking`; sin inputs de
  texto libre para esos campos.
- `R2-4`: los DTOs de sesión/usage/verdict/handoff exponen role definition
  revision, route revision, prompt bundle revision/hash, skill revisions/hashes,
  schema id/hash, reviewer mode/specialization e independencia real.
- `R2-5`: la evidencia se registra con comando y resultado exactos; no se
  declara PASS de suites no ejecutadas.
