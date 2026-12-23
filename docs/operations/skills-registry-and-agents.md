# Skills Registry, agentes y procesos reviewer — guía de operador

**Estado:** target del cutover — 2026-12-23. La implementación de UI/Registry y
Compose/reviewer corresponde a SA-4, SA-5, SA-6 y SA-7 y está **`PENDIENTE`**
hasta evidencia. Este documento describe el comportamiento esperado y los límites
actuales; no afirma que el cutover esté desplegado.

Autoridades: [ADR-0051](../architecture/decisions/ADR-0051-agent-execution-cutover.md),
[cutover contract](../contracts/agent-execution-cutover.md),
[prompts, skills y outputs](../contracts/agent-prompts-skills-outputs.md),
[agent roles](../contracts/agent-roles.md) y
[migración 0123/0124](../implementation/agent-execution-cutover-migration.md).

## 1. Configuración de agentes (`agents.routes`)

- `agents.routes` es la única fuente de rutas para los diez roles
  (`lead`, `triage`, `planner`, `spec_manager`, `explorer`, `librarian`,
  `implementer`, `repairer`, `reviewer`, `operation_manager`).
- `lead` y `operation_manager` son obligatorios en todo deployment completo; su
  ausencia, deshabilitación o capability no verificada falla cerrado.
- `reviewer` admite `specializationOverrides` por `functional`, `architecture`,
  `code_quality`, `security`, `testing`, `operability`; sin override se hereda
  la ruta base `reviewer`.
- Los `executionProfiles` son solo-política (`name`, `description`, `category`,
  `operations`, `progress`, `autoStart`, `reviewPolicy`); no contienen `roles`
  ni `semanticReviewer`.
- La supervisión está siempre activa: no existe `supervisorPolicy.enabled` ni un
  estado "supervisor deshabilitado" en la UI. El proceso `factory-supervisor`
  conserva su nombre y no es el rol `operation_manager`.

## 2. Skills UI y Skill Registry

Rutas y superficies target (detalle en el contrato de prompts/skills/outputs):

- Listado/inspección de revisiones: `skillId`, `revisionId`, `status`, `scope`,
  fuentes, provenance, licencia, compatibilidad, `reviewAfter`, usos y estado de
  revisión semanal.
- Gaps visibles y separados: **KnowledgeGap** (falta conocimiento externo
  autorizado para investigar) y **SkillGap** (no hay revisión `ACTIVE`
  compatible/fresca/licenciada/no revocada/en scope). Una dependencia pineada en
  lockfile no elimina el SkillGap.
- Acciones del operador: revisar/revocar con razón, promover `RUN`→`PROJECT`
  solo tras dos usos exitosos verificados, y `PROJECT`→`GLOBAL` solo con
  aprobación del Owner. Un refresh crea una nueva revisión con
  `supersedesRevisionId`; las revisiones previas y los pins de sesiones activas
  no se tocan.
- Las propuestas del Librarian (`factory.skill_proposal.v1`) pasan por
  validación de Core/TrustGate; la UI muestra el rechazo tipado
  (`SKILL_PROPOSAL_INVALID`, `SKILL_SOURCE_MISMATCH`, `SKILL_LICENSE_DENIED`)
  sin presentar la propuesta como activa.
- Los skills son contexto no confiable y advisory: no otorgan tools, paths,
  scope, budget ni comandos. `<project>/.factory/skills/<id>/SKILL.md` es como
  máximo una proyección de solo lectura; los comandos solo corren si coinciden
  con checks/allowlist congelados del ActionSpec.

Estado real: los endpoints y la vista `Skills` previos al cutover existen en el
árbol, pero la integración con revisiones inmutables/0124, la UI final de
revisiones/gaps y la regeneración de tipos/fixtures de Office están
`PENDIENTE` (SA-4/SA-7). No se claim aceptación de navegador.

## 3. Reviewer: modos, receipts y procesos Compose

- Un solo rol `reviewer` con acciones `review` y `combined-review`.
- El Planner emite `reviewPlan`; Core calcula el piso determinista y rechaza
  planes incompletos o modos insuficientes.
- `COMBINED`: una sesión/principal/modelo, skills de todas las especialidades
  requeridas, un receipt `factory.combined_review_receipt.v1` con
  `independent=false`; rechazado si el piso exige `INDEPENDENT`.
- `INDEPENDENT`: una sesión/principal/receipt por especialidad requerida
  (`factory.review_receipt.v1`); compartir provider/model está permitido. El Gate
  rechaza receipts combinados, duplicados o con principal duplicado.
- `ELEVATED`, `CRITICAL`, `FORMAL_SPEC`, security, schema y public-contract
  requieren `INDEPENDENT`.
- Procesos Compose/deploy: el target alinea las identidades del reviewer con el
  rol único y sus modos (SA-5/SA-6), eliminando la flota de seis servicios
  `reviewer_*` y la conversión `semantic_reviewer`/`semanticReviewer` y de
  `semantic_review_prompt`. El binario `reviewer` sigue siendo el único entry
  point de review y consume bundles congelados emitidos por Core; no construye
  system prompts de rol ni elige proveedor/modelo. `/model/calls` no es una API
  genérica de ejecución de roles.
- La autenticación Codex/ChatGPT, el aislamiento read-only de credenciales y la
  ubicación de `/codex-home` descritos en
  [codex-review-auth](codex-review-auth.md) siguen aplicando al rol único
  `reviewer`; la evidencia de Composer/Office para el cutover queda pendiente.

Estado real: la flota de seis servicios y el alias `semantic_reviewer` siguen
presentes en el árbol pre-cutover y en
[compose-deployment](compose-deployment.md)/[codex-review-auth](codex-review-auth.md)
como verdad de implementación actual con nota de cutover. No afirmar que el
despliegue nuevo existe hasta evidencia SA-5/SA-6/SA-9.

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

## 5. Verificación operativa pendiente

La verificación de Compose/reviewer, migraciones 0123/0124, UI de Skills y
journeys de navegador es `PENDIENTE`/`NOT_TESTED` hasta que SA-3..SA-7 y SA-9
ejecuten y registren sus comandos. Ver el
[reporte de estado del cutover documental](../implementation/agent-execution-cutover-docs-report.md).
