# Prompts, skills y outputs estructurados de agentes

**Estado:** target normativo — 2026-12-23. Contrato de soporte del
[contrato de cutover](agent-execution-cutover.md) y de
[ADR-0051](../architecture/decisions/ADR-0051-agent-execution-cutover.md).
No describe el producto actual ni reclama implementación o aceptación. Las
interfaces exactas, tipos, rutas y schema ids son los fijados por el contrato de
cutover.

## 1. Assets code-owned y loader

```text
agents/
  prompts/common/{policy,authority-boundaries,output-contract,evidence-contract,untrusted-data,tool-and-scope-rules}.md
  prompts/<role>/SYSTEM.md
  prompts/<role>/actions/<action>.md
  skills/factory-core-protocol/SKILL.md
  skills/factory-self-maintenance/SKILL.md
  skills/factory-repo-operations/SKILL.md
  skills/role/<role>/SKILL.md
  skills/role/reviewer/{base,functional,architecture,code-quality,security,testing,operability}/SKILL.md
```

No existe ningún skill de implementación/dominio (Rust, React, SQLite, etc.) bajo
`agents/skills`. Los roles, acciones y `schema_id` canónicos son los de la
sección 1 del contrato de cutover.

`native/src/agent_assets.rs` es el único loader:

- usa `include_str!` y valida que existan los headings obligatorios;
- solo admite los placeholders `{{Context}}` y `{{OutputSchema}}`;
- valida límites de bytes y SHA-256 por componente;
- expone `BundleOptions`, `PromptBundle`, `compose_bundle` y `assert_contract`
  exactamente como los define el contrato de cutover;
- falla cerrado (`AGENT_ASSET_INVALID`, `AGENT_BUNDLE_FROZEN`) ante secciones
  faltantes, placeholders desconocidos, assets fuera de límite o hashes
  inconsistentes.

Los prompts de acción y `SYSTEM.md` contienen obligatoriamente las secciones
`Identity`, `Authority and prohibitions`, `Input`, `Procedure`, `Stop
conditions`, `Output`, `Evidence` y `Typed errors`. La validación de secciones
es fail-closed.

## 2. Orden de composición y bundle congelado

El orden es fijo y no puede alterarse por rol, proyecto o skill:

1. common policy → 2. authority boundary → 3. untrusted data → 4. evidence
contract → 5. output contract → 6. role `SYSTEM` → 7. action → 8. core protocol
→ 9. role skill → 10. reviewer specialization skill → 11. self-maintenance →
12. repo-operations cuando aplica → 13. domain skills seleccionados → 14.
contexto congelado como dato no confiable → 15. schema de salida exacto.

Cada sesión congela su bundle exacto (`bundle_sha256`, `component_hashes`,
`schema_id`, `schema_sha256`, `skill_revisions`). Editar un Markdown afecta solo a
sesiones nuevas; no hay hot reload. El bundle congelado y sus hashes se
registran en sesión, verdict, `role_usage` e inference-ledger, junto con
role-definition revision, route revision y reviewer mode/specialization.

`factory-self-maintenance` permite proponer cambios gobernados a través de Core
y nunca permite que un run mute autoridad, schemas, tool packs, rutas activas ni
la sesión activa.

## 3. Registry de outputs estructurados

`native/src/output_contracts.rs` posee el registro central `(role, action)`:

- `OutputContract { role, action, schema_id, schema, schema_sha256 }`;
- `contract(role, action)` y `decode_output(role, action, raw)`;
- schemas generados desde tipos Rust con `schemars`, validados con
  `jsonschema`, decodificados con `serde(deny_unknown_fields)` y validados por
  un validador de dominio determinista.

El prompt recibe el schema desde el registry, nunca desde concatenación manual.
El gateway envía `response_format: {"type":"json_object"}` por defecto y solo
usa `json_schema` nativo si la capability verificada del adaptador lo declara;
Core revalida siempre. Output inválido o digest replay/mismatch devuelve
`AGENT_OUTPUT_INVALID` antes de cualquier mutación de estado.

Schemas por acción (contrato de cutover §1): `factory.routing_decision.v1`,
`factory.triage_decision.v1`, `factory.work_graph.v1`,
`factory.plan_consistency.v1`, `factory.stack_architecture.v1`,
`factory.environment_review.v1`, `factory.spec_draft.v1`,
`factory.evidence_pack.v1`, `factory.knowledge_pack.v1`,
`factory.skill_proposal.v1`, `factory.license_evidence_review.v1`,
`factory.change_set.v1`, `factory.review_receipt.v1`,
`factory.combined_review_receipt.v1` y `factory.supervision_finding.v1`.

Todos los schemas son cerrados y no existe un campo genérico `blocked` o
`incomplete`. Los prompts, skills y acciones solo pueden citar campos presentes
en el schema real de cada acción; si la acción no puede completarse de forma
segura, el modelo no emite un objeto JSON y Core registra el error tipado
(`AGENT_OUTPUT_INVALID` o el código de la acción). El test de contrato de
`agent_assets.rs` compara las referencias de campos de prompts/skills contra
las propiedades del JSON Schema generado de cada contrato.

`factory.supervision_finding.v1` es el schema de transporte generado desde
`SupervisorModelOutput { finding, proposal }`: el objeto de nivel superior tiene
exactamente `finding` (con `schema: "factory.supervision_finding.v1"`) y
`proposal` (`null` o un objeto con `schema: "factory.intervention_proposal.v1"`).
No existen campos de finding en el nivel superior. Los demás contratos tienen
la forma directa indicada por su struct Rust: por ejemplo `factory.change_set.v1`
usa `schema`, `workUnitId`, `baseSha`, `candidateOrdinal`, `parentCandidateSha`,
`repairPacketId`, `changes`, `tests`, `commands` y `summary` sin campos de
outcome/status/hashes; `factory.triage_decision.v1` usa `requestKind`, `route`,
`assurance`, `stack`, `files`, `domains`, `risk`, `expectedWorkUnits`, flags,
`skillNeeds` y `unknowns` sin `rationale`; `factory.routing_decision.v1` usa
`schema`, `campaignId`, `operationId`, `nextRole`, `task`, `reason`,
`escalateToOwner` y `confidence` sin `evidenceRefs`.

Cada sesión, verdict, fila de `role_usage` y fila del inference-ledger registra:
role-definition revision, route revision, prompt-bundle revision/hash, lista de
skill revision/hash, schema id/hash y reviewer mode/specialization.

## 4. Reviewer: modos, piso y receipts

- `reviewer` es un único rol con dos acciones: `review`
  (`factory.review_receipt.v1`) y `combined-review`
  (`factory.combined_review_receipt.v1`). Las especialidades son skills:
  `functional`, `architecture`, `code_quality`, `security`, `testing`,
  `operability`.
- El Planner declara `reviewPlan` con especialidades requeridas, rationale,
  evidencia y modo pedido (`COMBINED` o `INDEPENDENT`).
- Core calcula el piso obligatorio desde lane, assurance, riesgo, política del
  proyecto, tags de checks/quality-profile y reglas code-owned de
  security/schema/public-contract. `ELEVATED`, `CRITICAL`, `FORMAL_SPEC`,
  security, schema y cambios de public-contract exigen `INDEPENDENT`. La
  política del Owner solo puede endurecer el piso.
- `COMBINED`: una sesión/principal/modelo, bundle base del reviewer más los
  skills de todas las especialidades requeridas, un solo receipt con
  `reviewerMode: COMBINED` y `specializations`; el Gate deriva la
  independencia (no existe campo `independent` en el receipt) y lo rechaza si
  el piso exige independencia.
- `INDEPENDENT`: una sesión/principal/receipt por especialidad requerida;
  compartir provider/model está permitido; los overrides opcionales de ruta se
  aplican sobre la ruta base `reviewer` y se heredan si faltan.
- Los receipts incluyen identidad de candidate/spec/graph, modo,
  especialización, sesión, principal, ruta y hashes de bundle/schema. El Gate
  agrega receipts y valida independencia real de identidad/modo; rechaza
  receipts combinados, duplicados o de principal duplicado con
  `REVIEWER_INDEPENDENCE_REQUIRED` / `REVIEW_RECEIPT_INVALID`.
- Errores del plan de revisión: `REVIEW_PLAN_INCOMPLETE`,
  `REVIEW_MODE_INSUFFICIENT`, `REVIEWER_INDEPENDENCE_REQUIRED`,
  `REVIEW_RECEIPT_INVALID`.

## 5. KnowledgeGap, SkillGap y Skill Registry

- **KnowledgeGap**: conocimiento externo necesario para una librería/capacidad
  evidenciada y no disponible o pineada. Solo este gate autoriza investigación
  externa acotada.
- **SkillGap**: no existe una `SkillRevision` `ACTIVE`, compatible, fresca,
  licenciada, no revocada y dentro de scope para la capacidad/librería que un
  WorkUnit necesita. Una librería fijada en lockfile igualmente puede tener
  SkillGap.
- El Planner declara `requiredCapabilities`/`requiredSkills` por WorkUnit con
  evidencia; nunca escribe contenido de skill. `SkillResolver` selecciona
  determinísticamente una revisión o emite `SkillGap` con razón exacta
  (`SKILL_GAP`, `SKILL_STALE`, `KNOWLEDGE_GAP`).
- Flujo: KnowledgeGap → Librarian `research` → `KnowledgePack` → Librarian
  `skill-author` → `factory.skill_proposal.v1` → validación Core/TrustGate
  (bounds/secciones desde una `SkillPolicyRevision`, source refs/hashes,
  provenance, license del proyecto, compatibilidad, freshness, contenido
  secreto/prohibido, hash canónico) → `SkillRevision` inmutable → evaluación →
  `ACTIVE`.
- `factory.skill_proposal.v1` es estricto (`deny_unknown_fields`) y no contiene
  tools, authority, `scopeGrant`, commands, budget, merge ni approve. Una
  propuesta inválida falla con `SKILL_PROPOSAL_INVALID`,
  `SKILL_SOURCE_MISMATCH` o `SKILL_LICENSE_DENIED` y nunca persiste una revisión
  activa.
- `SkillRevision`: `revisionId`, `skillId`, `status` (`CANDIDATE`, `ACTIVE`,
  `REVOKED`, `EXPIRED`), `scope` (`RUN`, `PROJECT`, `GLOBAL`), content,
  `contentSha256`, `sourceRefs`, `provenance`, `license`, `compatibility`,
  `reviewAfter`, `createdAt`, `supersedesRevisionId`. Es inmutable y
  append-only; las revisiones viejas y los pins de sesiones activas no se tocan.
- Ciclo de vida: `RUN` → `PROJECT` tras dos usos exitosos verificados →
  `GLOBAL` solo con aprobación del Owner. Revisión semanal, revocación y
  expiración son deterministas. Un refresh crea una nueva revisión con
  `supersedesRevisionId`.
- Cada uso se registra contra la revisión exacta. Los domain skills son
  contexto no confiable y advisory; nunca otorgan tools, paths, scope, budget ni
  comandos. Los comandos corren solo si coinciden con los checks/allowlist
  congelados del ActionSpec. `<project>/.factory/skills/<id>/SKILL.md` es como
  máximo una proyección de solo lectura.

## 6. Referencias

- [Agent execution cutover contract](agent-execution-cutover.md)
- [Agent roles contract](agent-roles.md)
- [ADR-0051](../architecture/decisions/ADR-0051-agent-execution-cutover.md)
- [Structured model outputs](../engineering/structured-model-outputs.md)
