# Skills Registry, agentes y procesos reviewer — guía de operador

**Estado:** implementación del cutover — 2026-12-24. La evidencia de código y
tests deterministas está en el [reporte de cutover](../implementation/agent-execution-cutover-verification-report.md)
y el [reporte de Refactor 2](../implementation/refactor-2-verification-report.md);
la evidencia real de Compose/Podman, navegador y acceptance independiente
permanece `NOT_TESTED`/`BLOCKED` y este documento no afirma despliegue ni
aceptación.

Autoridades: [ADR-0052](../architecture/decisions/ADR-0052-agent-execution-cutover.md),
[cutover contract](../contracts/agent-execution-cutover.md),
[prompts, skills y outputs](../contracts/agent-prompts-skills-outputs.md),
[agent roles](../contracts/agent-roles.md) y
[migración 0123–0128](../implementation/agent-execution-cutover-migration.md).

## 1. Configuración de agentes (`agents.routes`)

- `agents.routes` es la única fuente de rutas para los diez roles
  (`lead`, `triage`, `planner`, `spec_manager`, `explorer`, `librarian`,
  `implementer`, `repairer`, `reviewer`, `operation_manager`). Cada ruta
  incluye `provider`, `model` y `thinking` (`default`, `low`, `medium`, `high`);
  los overrides de reviewer pueden fijar su propio `thinking`.
- `lead` y `operation_manager` son obligatorios en todo deployment completo; su
  ausencia, deshabilitación o capability no verificada falla cerrado.
- `reviewer` admite `specializationOverrides` por `functional`, `architecture`,
  `code_quality`, `security`, `testing`, `operability`; sin override se hereda
  la ruta base `reviewer`.
- Los `executionProfiles` son solo-política (`name`, `description`, `category`,
  `operations`, `progress`, `autoStart`, `reviewPolicy`); no contienen rutas ni
  roles de modelo.
- La supervisión está siempre activa y no tiene estado deshabilitado en
  configuración, schema, DB ni UI. El proceso `factory-supervisor` conserva su
  nombre y no es el rol `operation_manager`.

## 2. Skills UI y Skill Registry

Superficie implementada y acciones reales (Core + Office):

| Operación | Endpoint Core | UI Office |
|---|---|---|
| Listar/inspeccionar revisiones (`skillId`, `revisionId`, `status`, `scope`, fuentes, provenance, licencia, compatibilidad, `reviewAfter`, usos, stale/expired) y gaps separados | `GET /agentic/skills` (opcional `?project_id=`) devuelve `revisions`, `skillGaps`, `knowledgeGaps`, `refreshRequests` | vista `Skills` y `KnowledgePanel`; muestra `SkillGap` y `KnowledgeGap` separados |
| Revisar licencia y marcar revisión periódica | `POST /agentic/skills/{id}/license` y `POST /agentic/skills/{id}/review` | vista `Skills` (`reviewLicense`/`review`) |
| Promover `RUN`→`PROJECT` solo tras dos usos exitosos verificados, y `PROJECT`→`GLOBAL` solo con aprobación explícita del Owner | `POST /agentic/skills/{id}/promote` (`scope`, `owner_approved`, `confirm`; GLOBAL sin aprobación devuelve `OWNER_DECISION_REQUIRED`) | vista `Skills` con confirmación de Owner para `GLOBAL` |
| Revocar con razón | `POST /agentic/skills/{id}/revoke` | vista `Skills` |
| Registrar uso verificado de una revisión exacta | `POST /agentic/skills/{id}/uses` | `KnowledgePanel` registra usos; no hay botón de uso libre en `Skills` |
| Adoptar/pinnear una revisión en una request | `POST /agentic/requests/{id}/skills/{skill_id}/adopt` | endpoint Core; sin botón dedicado en `Skills` |
| Estado/ejecución del refresco y cola `QUEUED`/`CLAIMED`/`DONE`/`FAILED` | `GET/POST /agentic/skills/refresh` | **PENDIENTE**: el botón de refresh se retira de Office; el endpoint encola solicitudes con `supersedesRevisionId` y drena su ciclo, pero no crea una revisión sucesora concreta |

Las revisiones son inmutables y append-only; un refresh debe crear una nueva
revisión con `supersedesRevisionId` sin tocar revisiones previas ni pins de
sesiones activas. **Refresh/supersession de autoría de una nueva revisión
queda explícitamente `PENDIENTE`**: no hay endpoint ni UI que cree la revisión
sucesora y el botón de refresh se retira en Office para no presentar una
acción decorativa. Los gaps visibles distinguen **KnowledgeGap** (falta
conocimiento externo autorizado para investigar) y **SkillGap** (no hay
revisión `ACTIVE` compatible/fresca/licenciada/no revocada/en scope). Una
dependencia pineada en lockfile no elimina el SkillGap.

- Las propuestas del Librarian (`factory.skill_proposal.v1`) pasan por
  validación de Core/TrustGate; la UI muestra el rechazo tipado
  (`SKILL_PROPOSAL_INVALID`, `SKILL_SOURCE_MISMATCH`, `SKILL_LICENSE_DENIED`)
  sin presentar la propuesta como activa.
- Los skills son contexto no confiable y advisory: no otorgan tools, paths,
  scope, budget ni comandos. `<project>/.factory/skills/<id>/SKILL.md` es como
  máximo una proyección de solo lectura; los comandos solo corren si coinciden
  con checks/allowlist congelados del ActionSpec.

Estado real: las revisiones inmutables, gaps, usos, pins, promoción/revocación
y migraciones `0124`/`0127` están integradas en Core y la vista `Skills` cubre
listado/inspección, licencia, revisión, promoción y revocación; la UI final de
gaps y la regeneración de tipos/fixtures de Office están integradas con tests
deterministas. La creación de una revisión sucesora por refresh/supersession y
la aceptación real de navegador/Compose siguen `PENDIENTE`/`NOT_TESTED`.

## 3. Reviewer: modos, receipts y procesos Compose

- Un solo rol `reviewer` con acciones `review` y `combined-review`.
- El Planner emite `reviewPlan`; Core calcula el piso determinista y rechaza
  planes incompletos o modos insuficientes.
- `COMBINED`: una sesión/principal/modelo, skills de todas las especialidades
  requeridas, un receipt `factory.combined_review_receipt.v1` con
  `reviewerMode: "COMBINED"`; Core/Gate deriva la independencia de modo e
  identidades (no hay campo `independent`) y lo rechaza si el piso exige
  `INDEPENDENT`.
- `INDEPENDENT`: una sesión/principal/receipt por especialidad requerida
  (`factory.review_receipt.v1`); compartir provider/model está permitido. El Gate
  rechaza receipts combinados, duplicados o con principal duplicado.
- `ELEVATED`, `CRITICAL`, `FORMAL_SPEC`, security, schema y public-contract
  requieren `INDEPENDENT`.
- Procesos Compose/deploy: hay un único servicio `reviewer` con un token,
  principal y volumen de estado. Las especialidades se resuelven como sesiones
  y skills emitidas por Core, no como procesos o roles separados. El binario
  `reviewer` es el único entry point de review y consume bundles congelados
  emitidos por Core; no construye system prompts de rol ni elige
  proveedor/modelo. `/model/calls` no es una API genérica de ejecución de roles.
- La autenticación Codex/ChatGPT y el aislamiento read-only de credenciales
  descritos en [codex-review-auth](codex-review-auth.md) aplican al rol único
  `reviewer`, pero el flujo Compose `codex-auth`/`codex-status` y el volumen
  `factory-codex-home` son `NOT_IMPLEMENTED`/protocol-only en este cutover; el
  binario `factory-reviewer` es el proceso determinista y no implementa
  `codex-login`/`codex-status`.

Estado real: el contrato de rol único, `COMBINED`/`INDEPENDENT`, receipts y
Gate canónico está implementado en el árbol y verificado de forma determinista;
la evidencia real de navegador/Compose/Playwright y acceptance independiente
sigue `NOT_TESTED`/`BLOCKED` hasta el reporte de verificación.

## 4. Límites de seguridad y alcance sin cambios

- **Office local directo / Tailscale privado:** el acceso local directo de
  Office (loopback) y el boundary de Tailscale Serve privado/origin/socket no
  cambian con este cutover.
- **TRUSTED_LOCAL:** no es aislamiento; `SEC-01-ISOLATED` sigue fuera de alcance
  de producto (ADR-0035). No hay claim de aislamiento ni de certificación.
- **Fuera de alcance:** `SEC-01` (aislamiento extendido), encryption-at-rest /
  master-key y expansión Windows/Nix/Podman. Cualquier cambio allí requiere su
  propio ADR/Action y evidencia. Si un test existente bloquea, se escala; no se
  relaja política.

## 5. Verificación y pendientes reales

Las migraciones `0123`–`0128` (incluidas `0124`/`0127` del Skill Registry y
`0128` de integridad DB/planning), los endpoints/Core y la UI de Skills están
integrados en la rama con tests deterministas. Siguen `PENDIENTE`/`NOT_TESTED`:
la creación de una revisión sucesora por refresh/supersession (el botón de
refresh se retira de Office), la verificación real Compose/Podman del
reviewer/stack, los journeys de navegador con Chromium real y la aceptación
independiente. Ver el
[reporte de verificación del cutover](../implementation/agent-execution-cutover-verification-report.md)
y el [reporte de Refactor 2](../implementation/refactor-2-verification-report.md).
