# Reporte de estado — SA-8 documentación del cutover de agentes

> **Checkpoint histórico pre-integración (2026-12-23):** este reporte describe
> el trabajo documental SA-8 antes de integrar los paquetes SA-1..SA-9. Los
> estados `PENDIENTE`/`NOT_TESTED` de las tablas son de ese checkpoint y quedan
> superseded por el [reporte de verificación del cutover](agent-execution-cutover-verification-report.md)
> y el [reporte de Refactor 2](refactor-2-verification-report.md); el cutover y
> las migraciones `0123`–`0128` están implementados en la rama integrada. La
> evidencia real Compose/Podman/browser/independiente sigue
> `NOT_TESTED`/`BLOCKED`.

**Fecha:** 2026-12-23. **Rama:** `rework/sa-8-docs` (`/tmp/opencode/sf-sa8`).
**Base:** `703dcdd3` (`docs: define agent execution cutover contract and package ownership`).
**Autoridad del target:** [ADR-0051](../architecture/decisions/ADR-0051-agent-execution-cutover.md)
y [agent execution cutover contract](../contracts/agent-execution-cutover.md).

Este reporte es honesto sobre lo que SA-8 hizo y lo que **no** se ejecutó. SA-8
solo puede editar `docs/**` (excepto el contrato de cutover, ADR-0051 y el plan
de cutover, propiedad del orquestador). No edita código, migraciones, Office,
Compose ni tests.

## 1. Entregables SA-8

| Entregable | Archivos | Estado |
|---|---|---|
| Contrato de roles canónico alineado al cutover | `docs/contracts/agent-roles.md` | Documentado; coherente con cutover (solo docs) |
| Contrato nuevo de prompts/skills/outputs | `docs/contracts/agent-prompts-skills-outputs.md` | Creado (target) |
| MASTER y ADRs con enmiendas de supersesión | `docs/architecture/MASTER.md`, `ADR-0037`, `ADR-0039`, `ADR-0049`, `decisions/README.md` | Documentado; historia preservada + notas ADR-0051 |
| Plan de confiabilidad agente alineado | `docs/implementation/agentic-reliability-plan.md` | Documentado |
| Planes/estado que contradicen el cutover | `docs/implementation/quality-first-planning-plan.md`, `quality-first-planning-status.md`, `docs/contracts/agentic-flow.md`, `semantic-review-s4c.md`, `contracts/README.md`, `docs/README.md` | Documentado con notas de cutover/supersesión |
| Migración 0123/0124 | `docs/implementation/agent-execution-cutover-migration.md` | Documentado; implementación `PENDIENTE` (SA-3/SA-4) |
| Config portable, `agents.routes`, Skills UI/Registry, Compose/reviewer | `docs/implementation/agent-execution-cutover-migration.md`, `docs/operations/skills-registry-and-agents.md`, notas en `docs/operations/compose-deployment.md` y `codex-review-auth.md` | Documentado; implementación/verificación `PENDIENTE`/`NOT_TESTED` |
| Límites Office local/Tailscale y fuera de alcance | docs anteriores | Documentado sin cambios de alcance |

## 2. Estado real por ola/paquete (sin claims no verificados)

El worktree de SA-8 parte en `703dcdd3`, antes de la integración de los paquetes
del cutover. SA-8 no verificó ramas/worktrees de otros paquetes.

| Paquete / gate | Estado real | Evidencia requerida |
|---|---|---|
| Ola 0 contrato/ADR/ownership | `PENDIENTE` de verificación por orquestador (en base existe el contrato; el plan de cutover estaba fuera de este worktree) | Commit del orquestador |
| SA-1 assets/loader code-owned | `PENDIENTE` | Tests `agent_assets` / `assert_contract` |
| SA-2 output contracts/gateway | `PENDIENTE` | Tests de registry/decode/`AGENT_OUTPUT_INVALID` |
| SA-3 topología/rutas/profiles/0123 | `PENDIENTE` | Tests migración 0123/config portable/Office types |
| SA-4 Skill Registry/KnowledgeGap/SkillGap/0124 | `PENDIENTE` | Tests 0124/skill flow |
| SA-5 runtime/reviewer único/Core wiring | `PENDIENTE` | Tests runtime/reviewer/Gate/piso de revisión |
| SA-6 Worker cutover | `PENDIENTE` | Tests worker/protocolo/compose |
| SA-7 Office/tipos/fixtures | `PENDIENTE` | Typecheck, tests Office, navegador real |
| SA-9 E2E/integración/verificación | `PENDIENTE` | Suite E2E y reporte con salida registrada |
| Verificación Rust (`cargo fmt/check/test`) | `NOT_TESTED` en SA-8 | SA-8 no tocó código; no ejecutó Cargo |
| Verificación Office (`typecheck/test/browser`) | `NOT_TESTED` en SA-8 | SA-8 no tocó Office; no ejecutó npm/Playwright |
| Migraciones 0123/0124 aplicadas | `NOT_TESTED` en SA-8 | SA-8 no ejecutó migraciones |
| Compose/reviewer real | `NOT_TESTED` / `BLOCKED` si el entorno no está disponible | Evidencia SA-5/6/9 |
| Provider real/Tailscale/Podman/Windows | `BLOCKED` fuera del alcance de SA-8 y del cutover (`SEC-01`, encryption-at-rest, Windows/Nix/Podman fuera de alcance) | No aplica a este doc |
| Verificación documental SA-8 (`git diff --check`, búsqueda de contradicciones, links) | Ejecutada — ver §4 | Salida registrada en este reporte |

Ningún estado de este reporte debe leerse como aceptación del producto, del
cutover o de seguridad.

## 3. Contradicciones detectadas y tratamiento

1. `agent-roles.md` describía la implementación de tres roles y el contrato
   pre-cutover: actualizado a target de diez roles, acciones por rol,
   `agents.routes`, perfiles solo-política, supervisión siempre activa sin
   `enabled`, reviewer único con especialidades/modos y sección 19 apuntando al
   cutover/0123/0124.
2. `MASTER.md` afirmaba tres roles actuales y `Supervisor/Operation Manager`:
   actualizado a target con nota explícita de que la implementación sigue
   pendiente; `operation_manager` reemplaza al agente `supervisor`.
3. ADR-0037/ADR-0039/ADR-0049 contenían enum roles `reviewer_*`, `supervisor`,
   `semanticReviewer` y supuestos de reviewer por rol: añadidas notas de
   enmienda/supersesión enlazando ADR-0051 sin reescribir la historia.
4. `agentic-reliability-plan.md` nombraba Skill Author/Planner hardcodeado,
   seis reviewer roles/procesos y review crítico con modelo distinto: alineado a
   Librarian `skill-author`, reviewer único con modos/piso e independencia por
   identidad/principal.
5. `quality-first-planning-plan.md`/`status.md`, `agentic-flow.md` y
   `semantic-review-s4c.md` contenían topología/route legacy activa: añadidas
   notas de supersesión/cutover; el detalle histórico se preserva como
   provenance, no como autoridad activa.
6. `compose-deployment.md` y `codex-review-auth.md` describen la flota
   `reviewer_*` y el toggle semantic-reviewer reales pre-cutover: se dejó la
   verdad actual con nota de cutover pendiente (SA-5/SA-6) en lugar de afirmar un
   despliegue no realizado.
7. Documentos de evidencia/históricos y `wp*`/`wave*` conservan menciones legacy
   como provenance; no se reescribieron. No se tocó `Capabilities`/`office-parity`
   para no inventar estados de UI no verificados; SA-7 debe actualizar tipos,
   fixtures y matriz junto con su implementación.

## 4. Comandos de verificación documental ejecutados por SA-8

Resultados registrados en el commit de SA-8 (ver mensaje/PR):
- `git diff --check` — sin errores de whitespace.
- Búsqueda de contradicciones activas en docs editados
  (`semantic_reviewer`, `semanticReviewer`, `reviewer_*`, `supervisorPolicy.enabled`,
  `supervisor_policy` como rol activo, `enabled` de supervisión, `Skill Author`)
  — solo referencias históricas/notas de eliminación o explicación.
- Comprobación de links relativos de los documentos nuevos/editados.
- No se ejecutaron tests de código, migraciones, Compose ni navegador: fuera de
  ownership de SA-8 y `NOT_TESTED`/`BLOCKED` según §2.

## 5. Handoff

- El orquestador debe integrar la documentación SA-8 con los paquetes SA-1..SA-7
  y actualizar el tracker/plan de cutover (propiedad del orquestador) con la
  evidencia real de cada paquete.
- SA-9 debe verificar el cutover con tests/E2E reales; hasta entonces las
  afirmaciones de implementación del cutover permanecen `PENDIENTE`/`NOT_TESTED`.
- Riesgo residual: los docs de operador previos (Compose/Codex) describen la
  implementación pre-cutover con notas de transición; SA-5/SA-6 deben actualizar
  el texto definitivo cuando el despliegue nuevo exista y esté verificado.
