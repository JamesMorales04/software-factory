# Flujos end-to-end de Software Factory

**Estado:** mapa operativo del árbol actual (`rework/agent-execution-cutover`,
post Refactor 2). Describe el camino canónico; no sustituye a los contratos
([agent-roles](../contracts/agent-roles.md), [agent-execution-cutover](../contracts/agent-execution-cutover.md),
[agent-prompts-skills-outputs](../contracts/agent-prompts-skills-outputs.md)).

## Convenciones

- **Core** es la autoridad: sesiones, leases, budgets, riesgo, Gate, entrega.
- Los roles de modelo (`lead`, `triage`, `planner`, `spec_manager`, `explorer`,
  `librarian`, `implementer`, `repairer`, `reviewer`, `operation_manager`) usan
  bundles code-owned (`agent_assets`) + contratos de salida
  (`output_contracts`) y rutas de `agents.routes`.
- Roles deterministas sin modelo: `verifier`, `integrator`, `spec_publisher`,
  `delivery`, `cheap_ops`, Quality Gate, Core Router, SkillResolver,
  KnowledgeGapDetector y TrustGate.
- `factory-supervisor` es el proceso sandbox de workspaces; no es el rol
  `operation_manager`.

## 1. Arranque, provisión y configuración del stack

- **Servicios:** `init`, `provider-bundle`, `dependency-bundle`,
  `environment-builder-bundle`, `runtime`, `core`, `supervisor`, `worker`,
  `verifier`, `reviewer`, `tailscale` (opcional), `dev`/`sqlx-metadata`
  (desarrollo).
- **Roles:** ninguno; bootstrap determinista.
- **Módulos:** `bin/compose_init.rs`, `bin/runtime_broker.rs`,
  `runtime_broker.rs`, `db/mod.rs` (migraciones embebidas), `agent_roles.rs`,
  `db/agent_roles.rs`, `portable_config.rs`, `execution_profile.rs`,
  `provider_settings`/`db/provider_settings.rs`, `secrets.rs`,
  `bin/core.rs`, `deploy/Containerfile*`, `deploy/runtime-entrypoint.sh`,
  `compose*.yaml`.
- **Secuencia:**
  1. `init` genera secretos/tokens/claves, identidades de reviewer y permisos
     de volúmenes; no tiene red.
  2. Los servicios `*-bundle` empaquetan rootfs de provider, dependency y
     environment-builder en `factory-image-bundle`.
  3. `runtime` importa las imágenes empaquetadas y expone el broker en `:8770`.
  4. `core` aplica migraciones SQLite, carga/valida rutas y políticas, y sirve
     API + Office estática en loopback.
  5. `supervisor` y `worker` esperan a runtime/core; `verifier`/`reviewer`
     arrancan en watch/AFTER runtime health.
  6. `tailscale` se añade aparte con Serve privado y origen exacto; `dev` y
     `sqlx-metadata` son herramientas de desarrollo, no producto.

## 2. Onboarding de proyecto, configuración y capacidades

- **Servicios:** `core` (Office/API), opcionalmente gateway de provider para
  probes.
- **Roles:** Owner/operador y `core` determinista; ningún rol de modelo decide
  configuración.
- **Módulos:** `bin/core.rs` (`/projects`, `/projects/{id}/...`,
  `/agent-roles`, `/execution-profiles`, `/agent-policies`,
  `/settings`), `project_import.rs`, `project_files.rs`, `project_policy.rs`,
  `project_sync.rs`, `db/projects.rs`, `db/project_configs.rs`,
  `provider_settings.rs`/`db/provider_settings.rs`, `model_routing.rs`,
  `agent_capability_probe.rs`, `agent_roles.rs`, `db/agent_roles.rs`,
  `execution_profile.rs`, `db/execution_profiles.rs`, `portable_config.rs`,
  `db/portable_config.rs`; Office `Projects`, `ProjectDetail`, `ProjectFiles`,
  `AgentRoles`, `ExecutionProfiles`, `Settings`, `ProviderFundingStatus`,
  `AccessDevices`.
- **Secuencia:** importar proyecto/repositorio y definir allowed/excluded paths,
  capabilities y `qualityProfile`; configurar provider y credenciales; ejecutar
  probes verificados de provider/model; definir las 10 rutas `agents.routes`
  (provider/model/thinking y overrides de reviewer) y perfiles policy-only
  (`operations`, `progress`, `autoStart`, `reviewPolicy`); exportar/importar
  configuración portable sin work state ni skills dinámicas.
- **Errores:** `ROLE_ROUTE_MISSING`, `ROLE_CAPABILITY_UNVERIFIED`,
  `AGENT_PROVIDER_NOT_CONFIGURED`, `PORTABLE_CONFIG_INVALID`.

## 3. Intake, assessment y routing

- **Disparador:** nueva solicitud desde Office (`Home`/`Requests`/`New request`)
  o API `/intake/requests`.
- **Servicios:** `core`, provider vía gateway (egress), `model-gateway`.
- **Roles:** `triage` (`assess`, schema `factory.triage_decision.v1`), `lead`
  (`route`, schema `factory.routing_decision.v1`, sólo si el routing no es
  determinista), Core Router/Quality floors; Owner para admisiones/funding.
- **Módulos:** `intake.rs`, `issue_intake.rs`, `db/intake.rs`, `db/lead.rs`,
  `lead.rs`, `lead_model.rs`, `planning/route.rs`,
  `planning/lead_classification.rs`, `agentic.rs`, `agent_runtime/routing.rs`,
  `agent_runtime/mod.rs`, `agent_assets.rs`, `output_contracts.rs`,
  `model_gateway.rs`, `model_output.rs`, `execution_policy.rs`,
  `inference_ledger.rs`, `db/inference_ledger.rs`, `subscription_admission.rs`,
  `db/subscription_admissions.rs`, `funding_status.rs`, `bin/core.rs`.
- **Secuencia:**
  1. Se persiste la solicitud y se calculan señales deterministas
     (`TriageSignals`: archivos, dominios, riesgo, flags de contrato público,
     seguridad, schema, etc.).
  2. Core crea/usa admisión de suscripción o envelope de funding y llama al
     rol `triage` con bundle congelado; el modelo propone kind/route/assurance,
     stack, scope y unknowns.
  3. Core aplica floors deterministas (`deterministic_lane`/assurance/risk,
     stack) y nunca permite bajar route o assurance; `merge_model_decision`.
  4. `lead` sólo se invoca si hay ambigüedad; Core valida la decisión contra el
     state machine y emite el handoff siguiente.
  5. Resultado: intake request (`ASSESSING`/`PLAN_READY`/`AWAITING_APPROVAL`...),
     `LeadAssessment`/`LeadPlanProposal` y traza de usage/schema/ruta.
- **Errores:** `AGENT_OUTPUT_INVALID`, `AGENT_ROUTE_BLOCKED`,
  `LEAD_ROUTE_REQUIRED`, `AUTONOMOUS_PROFILE_REQUIRED`.

## 4. Planificación, stack, arquitectura y environment

- **Disparador:** solicitud `CHANGE`/`REPAIR` que requiere plan; `FORMAL_SPEC`
  o producción de artifacts de plan.
- **Servicios:** `core`; opcionalmente `runtime`, `environment-builder-bundle` y
  `dependency-bundle` para resolver/bindear entorno y dependencias.
- **Roles:** `planner` (`work-graph`, `plan-consistency`, `stack-architecture`,
  `environment-review`), `explorer` (`explore`, read-only) para evidencia,
  `librarian` (`research`, `source-license-review`, `skill-author`) para
  conocimiento/licencia; `spec_manager` si aplica; `lead` sólo coordina.
- **Módulos:** `lead_model.rs` (compose de bundles), `agent_runtime/mod.rs`
  (`run_planner`), `planning/mod.rs`, `planning/route.rs`,
  `planning/stack.rs`, `planning/architecture.rs`, `planning/environment.rs`,
  `planning/license_decision.rs`, `planning/license_policy.rs`,
  `planning/identity_facts.rs`, `planning/helper_facts.rs`,
  `planning/helper_exceptions.rs`, `planning/findings.rs`, `planning/dod.rs`,
  `output_contracts.rs` (`PlannerWorkGraphModel`, schemas de planner),
  `agent_assets.rs`, `agentic.rs` (`validate_work_graph`, `compile_spec`),
  `environment_builder/*`, `bin/environment_builder.rs`, `dependencies.rs`,
  `dependency_*`, `db/planning.rs`, `db/intake.rs`, `db/lead.rs`,
  `db/agent_workgraph.rs`, `bin/core.rs`.
- **Secuencia:**
  1. Planner recibe el contexto congelado y devuelve `planner/work-graph`:
     unidades, dependencias, paths, acceptance y `reviewPlan` obligatorio.
  2. Core decodifica con el contrato, valida grafo (ciclos, paths, solapes,
     scope) y valida `reviewPlan` contra `deterministic_review_floor`; si falla,
     error tipado y reparación acotada.
  3. Stack/arquitectura/environment review usan sus acciones de Planner;
     licencias/fuentes usan Librarian; la evidencia del repo puede pasar por
     Explorer.
  4. Core persiste artifacts de planning (`PLAN`, `STACK`, `ARCHITECTURE`,
     `DOCUMENTATION`, `SKILL`, `DOD`, `OPENSPEC`), plan review y, si aplica,
     EnvironmentPlan/Spec con digest y checks.
  5. `PlanReview` queda `PENDING`/aprobado por Owner o charter; no se inicia
     Campaign sin readiness.

## 5. Specification, OpenSpec y publicación de issues

- **Disparador:** `FORMAL_SPEC` o política que exige spec.
- **Servicios:** `core`, `openspec-validate` (one-shot), gateway GitHub/egress
  para issues/PRs.
- **Roles:** `spec_manager` (`specify`), determinista `spec_publisher`.
- **Módulos:** `lead_model.rs`, `agent_runtime/mod.rs` (`run_spec`),
  `output_contracts.rs` (`SpecDraftModel`), `agentic.rs` (`compile_spec`),
  `db/planning.rs`, `planning/docs.rs`, `openspec.rs`, `openspec_cli.rs`,
  `spec_publish.rs`, `issues/*`, `github.rs`, `github_sync.rs`,
  `db/issue_links.rs`, `bin/core.rs`; Office `Specs`, `RequestPlan`,
  `Director`, `Issues`.
- **Secuencia:** Spec Manager devuelve requerimientos con acceptance/negative
  cases y `workUnitId`; Core compila/numeriza y congela una `FrozenSpec`
  inmutable; se genera proyección OpenSpec; `openspec-validate` valida en
  tmpfs; `spec_publisher` crea/actualiza issues/kanban desde la spec congelada.
  Ediciones humanas no mutan la spec congelada: exigen nueva revisión.

## 6. KnowledgeGap, SkillGap y Skill Registry

- **Disparador:** Planner declara `requiredCapabilities`/`requiredSkills`, o
  `SkillResolver` no encuentra revisión utilizable.
- **Servicios:** `core`; provider vía gateway para Librarian/Explorer; gateway
  de herramientas/Context7 para fuentes autorizadas.
- **Roles:** `planner` (declara necesidad, no escribe skills), `explorer`
  (evidencia de repo), `librarian` (`research`, `skill-author`,
  `source-license-review`), deterministas `SkillResolver`,
  `KnowledgeGapDetector`, `TrustGate`.
- **Módulos:** `skill_registry.rs`, `knowledge.rs`, `planning/skills.rs`,
  `planning/skills/catalog.rs`, `planning/skill_refresh.rs`,
  `agent_runtime/discovery.rs`, `agent_runtime/mod.rs`, `agent_assets.rs`
  (DomainSkillInput/pinning), `output_contracts.rs` (`KnowledgePackOutput`,
  `SkillProposal`), `db/agentic_knowledge.rs`, `db/planning.rs`,
  `bin/core.rs` (`/agentic/requests/{id}/knowledge`, `/agentic/skills*`).
- **Secuencia:**
  1. `SkillResolver` busca revisión `ACTIVE`, compatible, fresca, licenciada,
     no revocada, en scope y no expirada; si falta emite `SkillGap` (una
     librería pinned no elimina necesariamente el SkillGap).
  2. Si existe KnowledgePack reutilizable, se usa; si no, se evalúa
     `KnowledgeGap` y Core encola una tarea acotada de Librarian `research`.
  3. Librarian devuelve `KnowledgePack`; Core valida refs/hashes/provenance/
     licencia/frescura; luego Librarian `skill-author` devuelve
     `factory.skill_proposal.v1`.
  4. Core valida bounds/secciones de `SkillPolicyRevision`, source refs exactos,
     licencia, compatibilidad, freshness y secretos; persiste una
     `SkillRevision` inmutable (`CANDIDATE`/`RUN`) y eventos append-only.
  5. TrustGate/licencia/evaluación → `ACTIVE`; cada uso se registra contra la
     revisión exacta; 2 usos verificados → `PROJECT`; `GLOBAL` exige Owner;
     revisión semanal, revocación y expiración son deterministas.
  6. Un refresh crea una nueva revisión con `supersedesRevisionId`; sesiones
     activas conservan su pin. Las skills de dominio son contexto no confiable
     y nunca conceden tools/paths/scope/budget.

## 7. Preparación y congelado de Campaign

- **Disparador:** `start`/materialización de una solicitud con readiness y
  autorización.
- **Servicios:** `core`; runtime/supervisor/worker cuando empieza ejecución.
- **Roles:** `lead` (routing/sesión), `operation_manager` (obligatorio),
  `triage`, `planner`, `spec_manager`, `implementer`/`repairer`, `reviewer`,
  `explorer`/`librarian` según necesidad.
- **Módulos:** `bin/core.rs`, `db/authorization.rs`, `db/delegations.rs`,
  `db/intake.rs`, `db/agent_runtime.rs`, `agent_handoff.rs`,
  `agent_roles.rs`, `db/agent_roles.rs`, `execution_profile.rs`,
  `planning/route.rs`, `agent_runtime/campaign.rs`,
  `agent_runtime/routing.rs`, `agent_runtime/implementation.rs`.
- **Secuencia:** Core congela `AgentCampaignFacts`/`FrozenAgentTopology`
  (revisiones de definición/ruta, runtime/supervisor policy, ActionSpec,
  environment, riesgo, assurance, paths, tool packs, budgets opcionales);
  exige rutas de `lead` y `operation_manager`; crea sesiones/principals/leases
  y handoffs; prepara roles; rechaza si falta ruta o capability con
  `LEAD_ROUTE_REQUIRED`/`ROLE_ROUTE_MISSING`/`ROLE_CAPABILITY_UNVERIFIED`.

## 8. Implementación y tool-loop del Worker

- **Disparador:** assignment `claim` de un WorkUnit de implementación o repair.
- **Servicios:** `core`, `worker`, `supervisor`, `runtime` (broker/Podman
  anidado), gateway de provider/egress.
- **Roles:** `implementer` (o `repairer`), `planner` para replan, `lead` para
  coordinación; Core/Worker deterministas.
- **Módulos:** `bin/worker.rs`, `worker_protocol.rs`, `bin/supervisor.rs`,
  `bin/runtime_broker.rs`, `runtime_broker.rs`, `execution.rs`,
  `execution_policy.rs`, `progress.rs`, `agent_assets.rs` (`compose_bundle`
  para `implementer/implement` o `repairer/repair`),
  `output_contracts.rs` (`factory.change_set.v1`), `db/mod.rs`
  (`WorkerAssignment`, `WorkerPromptBundle`, `AssignmentSkill`),
  `db/workers.rs`, `agent_tools.rs`, `tool_gateway.rs`, `mcp_client.rs`,
  `context7.rs`, `context.rs`, `provider_adapter.rs`, `provider_stream.rs`,
  `provider_patch.rs`, `provider_reliability.rs`, `provider_sandbox.rs`,
  `provider_session.rs`, `db/provider_sessions.rs`, `db/agent_tools.rs`,
  `db/tool_gateway.rs`, `bin/core.rs` (`/worker/claim`, heartbeat, report,
  candidate, provider_*).
- **Secuencia:**
  1. Worker hace claim; Core devuelve assignment con bundle congelado
     (`system_prompt`, schema exacto, protocol hash, skills con revisión/hash),
     grants de tools, checks congelados, environment y provider/model de Core.
  2. Worker abre/usa sesión de provider en sandbox; consume el bundle y el
     protocolo versionado; nunca elige ruta/modelo ni añade prompts de rol.
  3. Tool-loop: `write_file`/`run_command`/`gateway_call`/`final`; Supervisor
     materializa workspace y aplica escrituras/checks en el sandbox; runtime
     broker ejecuta contenedores/volúmenes; Core registra turnos, usage,
     grants y evidencia de tools.
  4. Context handler compacta al 70%, limpia tool results, limita
     compactaciones y hace handoff auditado con probes.
  5. Al finalizar, Worker envía candidate a Core; Core registra uso de skills
     contra revisión exacta y devuelve candidate/attempt para verificación.
  6. Rechaza output/herramienta/scope no autorizado; invalid output no muta
     estado.

## 9. Verificación determinista

- **Disparador:** candidate registrado en Core.
- **Servicios:** `core`, `verifier`, `runtime` (broker/sandbox).
- **Roles:** determinista `verifier`.
- **Módulos:** `bin/verifier.rs`, `workspace.rs`, `workspace_archive.rs`,
  `execution.rs`, `runtime_broker.rs`, `verification_contract.rs`,
  `acceptance_oracle.rs`, `quality.rs`, `db/quality.rs`,
  `bin/core.rs` (`/quality/pending`, `/quality/candidates/{id}`,
  `/quality/deterministic-receipts`), `db/stage_telemetry.rs`.
- **Secuencia:** verifier hace polling de candidatos; lee inspección congelada
  (base, commit, tree, ActionSpec, checks, oráculo); re-verifica identidad Git
  y scope; ejecuta checks congelados en worktree/sandbox limpio vía broker;
  envía receipt determinista `PASS`/`FAIL`/`NOT_TESTED` con evidencia
  ejecutada; Core persiste receipt y lo vincula al candidate/Gate.

## 10. Revisión: reviewPlan, `reviewer` COMBINED/INDEPENDENT y receipts

- **Disparador:** candidate verificado y review plan congelado en Campaign.
- **Servicios:** `core`, `reviewer`, `runtime` (si aplica ejecución de sesión).
- **Roles:** `reviewer` único (`review` o `combined-review`), con
  especialidades como skills: `functional`, `architecture`, `code_quality`,
  `security`, `testing`, `operability`; deterministas Core/Quality Gate.
- **Módulos:** `agent_runtime/review_fleet.rs`, `review_roles.rs`,
  `reviewer_identity.rs`, `agent_handoff.rs`, `agent_assets.rs`,
  `output_contracts.rs` (`ReviewReceipt`, `CombinedReviewReceipt`,
  `ReviewMode`), `db/agent_runtime.rs`, `db/quality.rs`, `bin/reviewer.rs`,
  `review.rs`, `candidate_diff.rs`, `quality.rs`, `bin/core.rs`.
- **Secuencia:**
  1. Planner ya declaró `reviewPlan` con especialidades, rationale, evidencia y
     modo; Core calculó piso determinista (`ELEVATED`/`CRITICAL`/`FORMAL_SPEC`/
     security/schema/public-contract ⇒ `INDEPENDENT`).
  2. Core compila el fleet y congela identidades/principals/sesiones/rutas;
     `COMBINED` usa una sesión/principal/modelo con todas las skills de
     especialidad; `INDEPENDENT` usa una sesión/principal/receipt por
     especialidad, con overrides opcionales de ruta/thinking.
  3. El proceso `factory-reviewer` ejecuta la inspección determinista del
     candidate y envía receipt; las sesiones de modelo del rol `reviewer` se
     ejecutan por Core con bundle congelado y schema de receipt.
  4. Receipts se validan contra candidate/spec/graph/sesión/principal/ruta/
     bundle/schema; Core registra verdicts y el Gate agregará receipts.

## 11. Quality Gate y aceptación

- **Disparador:** candidate con receipts de verifier/reviewer y estado de
  checks/evidence.
- **Servicios:** `core` (Gate determinista); lectores Office
  `CandidateEvidence`, `CampaignDetail`, `Director`, `DecisionInbox`.
- **Roles:** Quality Gate determinista; `verifier`, `reviewer`, `integrator`,
  `delivery`; Owner para excepciones reservadas.
- **Módulos:** `quality.rs`, `db/quality.rs`,
  `agent_runtime/review_fleet.rs::validate_review_gate_receipts`,
  `acceptance_oracle.rs`, `verification_contract.rs`, `execution_receipts.rs`,
  `db/execution_receipts.rs`, `bin/core.rs` (`/quality/candidates/{id}/gate`,
  evaluación de gate), `db/stage_telemetry.rs`.
- **Secuencia:** Gate exige candidate exacto, spec/plan congelados, evidencia
  `EXECUTED`, receipt de verifier y receipts de reviewer que cubran el piso;
  rechaza `COMBINED` bajo piso `INDEPENDENT`, receipts duplicados o
  principales/sesiones repetidos; aplica findings abiertos y oráculo; emite
  `ACCEPTED`/`BLOCKED`/`NOT_TESTED` con razones; nunca acepta por salida de
  modelo sin validación determinista.

## 12. Reparación (repair loop)

- **Disparador:** check fallido, finding bloqueante, `NOT_TESTED` o decisión de
  reparación sobre un candidate exacto.
- **Servicios:** `core`, `worker`, `supervisor`, `runtime`, `verifier`,
  `reviewer`.
- **Roles:** `repairer` (`repair`), `verifier`, `reviewer`; `lead`/`planner`
  para replan si corresponde; Owner si excede autonomía.
- **Módulos:** `agent_runtime/implementation.rs`, `agent_runtime/campaign.rs`,
  `db/agent_runtime.rs` (`agent_repair_packets`, leases/versiones),
  `db/quality.rs` (findings/check receipts/repair triggers), `quality.rs`,
  `progress.rs`, `execution_policy.rs`, `agent_tools.rs`,
  `worker_protocol.rs`, `bin/worker.rs`, `bin/core.rs`.
- **Secuencia:** Core crea `RepairPacket` ligado a candidate C, finding/checks
  fallidos, paths/riesgo/lease/comandos congelados; Repairer devuelve
  `factory.change_set.v1` desde C; Worker/Supervisor ejecutan y producen C+1;
  se invalidan evidencias de C y se repiten verificación/revisión/Gate; cada
  intento se registra; el no-progress breaker es determinista por delta de
  evidencia, no por reloj; R2/R3 y reservados siguen charter/owner.

## 13. Supervisión / Operation Manager

- **Disparador:** eventos de Campaign: transición de etapa, intentos fallidos,
  reparaciones, no-progress, reviewer bloqueado, cambio de riesgo, aviso de
  budget, ambigüedad de spec, fallos de provider o mensaje del Owner.
- **Servicios:** `core` (siempre activo).
- **Roles:** `operation_manager` (obligatorio, read-only, diagnóstico y
  propuesta), `lead` (no puede aplicar propuestas), Owner (decisiones
  reservadas/escalado).
- **Módulos:** `agent_runtime/supervisor.rs`, `agent_runtime/campaign.rs`,
  `agent_runtime/mod.rs` (`run_operation_manager`), `agent_roles.rs`/
  `db/agent_roles.rs` (política siempre activa sin `enabled`),
  `db/agent_runtime.rs` (eventos/findings/proposals/decisions),
  `bin/core.rs`, `agent_assets.rs` (`operation_manager/supervise`),
  `output_contracts.rs` (`factory.supervision_finding.v1`).
- **Secuencia:** Core detecta trigger determinista, registra evento y llama a
  Operation Manager si hace falta; el modelo devuelve finding y propuesta
  (`CONTINUE`/`RETRY`/`REPLAN`/`PAUSE`/`ABORT`/`ESCALATE`); Core admite/deduplica/
  aplica cooldown/límites; bajo `PROPOSAL_ONLY` sólo Owner decide, bajo
  `PROPOSAL_WITH_BOUNDED_PAUSE` Core sólo puede pausar; Lead nunca aplica;
  el hard stop de no-progress no puede limpiarse por propuesta. El proceso
  `factory-supervisor` es infraestructura de sandbox, no este rol.

## 14. Integración, entrega y efectos externos

- **Disparador:** Gate `ACCEPTED` y política de entrega/charter habilitan
  delivery.
- **Servicios:** `core`, gateway GitHub/egress (si aplica).
- **Roles:** deterministas `integrator`, `delivery`, `spec_publisher`; Owner
  para merge/riesgo reservado cuando corresponda.
- **Módulos:** `delivery.rs`, `issues/delivery.rs`,
  `db/delivery.rs`, `db/execution_receipts.rs`, `github.rs`, `github_sync.rs`,
  `spec_publish.rs`, `db/github.rs`, `candidate_diff.rs`, `git_adapter.rs`,
  `workspace.rs`, `workspace_archive.rs`, `bin/core.rs` (campañas/delivery/PR).
- **Secuencia:** Core verifica Gate/candidate exacto y autorización de entrega;
  integra el candidate (o crea PR/merge según política); registra receipt
  append-only; publica estado/issue/kanban; no hay efecto externo por output de
  modelo. Si falta merge authority o hay riesgo reservado, queda bloqueado y se
  escala al Owner.

## 15. Cancelación, recuperación y reconciliación

- **Disparador:** cancelación de Campaign/solicitud, crash de servicio, sesión
  provider ambigua, handoff/lease vencido, reintento de arranque.
- **Servicios:** `core`, `supervisor`, `worker`, `runtime`, `verifier`,
  `reviewer`.
- **Roles:** deterministas Core/Supervisor; `operation_manager` puede
  diagnosticar/proponer, Owner decide; ningún modelo limpia hard stop.
- **Módulos:** `db/workflow.rs`, `db/agent_runtime.rs`, `db/provider_sessions.rs`,
  `agent_runtime/campaign.rs`, `agent_runtime/supervisor.rs`, `recovery.rs`,
  `replay.rs`, `runtime_broker.rs`, `bin/supervisor.rs`, `bin/worker.rs`,
  `progress.rs`, `bin/core.rs` (`/campaigns/{id}/cancel`, reconciliación).
- **Secuencia:** cancelación marca estado terminal, cancela/fencea sesiones y
  leases, expira handoffs y pide cleanup de sesiones provider al runtime;
  replay usa header/idempotency/digest para no duplicar trabajo o llamadas
  pagadas; startup reconcilia sesiones/handoffs/workspaces huérfanos; estados
  `FAILED`/`BLOCKED`/`NOT_TESTED` se preservan; intervenciones de supervisor
  requieren revalidación de estado/leases.

## 16. Herramientas, MCP y grants temporales

- **Disparador:** un rol necesita leer/escribir/ejecutar o acceder a una
  capacidad MCP; también herramienta ausente en el catálogo.
- **Servicios:** `core`, `worker`, `supervisor`, `runtime`.
- **Roles:** el rol de modelo solicita; `planner` recibe replan si falta
  herramienta; `operation_manager`/Owner pueden intervenir según política;
  deterministas Core tool gateway/catálogo/grants.
- **Módulos:** `agent_tools.rs`, `tool_gateway.rs`, `db/agent_tools.rs`,
  `db/tool_gateway.rs`, `mcp_client.rs`, `context7.rs`,
  `agent_runtime/{mod,implementation,discovery}`, `bin/worker.rs`,
  `bin/core.rs` (`/agent-tools/*`, `/tool_gateway/status`,
  `/worker/tool_gateway`).
- **Secuencia:** Core compila tool pack por rol/WorkUnit; el modelo pide una
  tool; Core intersecta catálogo confiable + grants ACTIVE + scope/argv/URL +
  lease/TTL/attempt, emite/valida grant; Worker revalida el grant local antes
  de ejecutar; MCP sólo vía Core tool gateway, nunca conexión directa. Si falta
  herramienta, Core registra `REPLAN_REQUIRED`, crea request no bloqueante para
  Owner o despacha handoff acotado a Planner; nunca amplía pack por modelo o
  skill.

## 17. Identidad, acceso, Tailscale y seguridad de borde

- **Disparador:** enrollment/pairing de dispositivo, acceso Office local o
  Tailscale, revocación, CSRF/auth de operador.
- **Servicios:** `core`, Office, `tailscale` (override opcional).
- **Roles:** deterministas Core/device sessions; Owner para revocaciones y
  decisiones protegidas.
- **Módulos:** `device_pairing.rs`, `device_session.rs`, `db/device_pairing.rs`,
  `db/device_sessions.rs`, `db/access_revocation.rs`, `secrets.rs`,
  `secure_compare.rs`, `reviewer_identity.rs`, `bin/core.rs` (auth/CSRF/
  enrollment), `deploy/tailscale/serve.json`, `compose.tailscale.yaml`;
  Office `AccessDevices`, `DevicePairClaim`, `Settings`.
- **Secuencia:** enrollment code/token de operador y pairing crean sesión de
  dispositivo con cookie/CSRF y revocación auditable; escrituras sensibles
  exigen sesión de dispositivo Owner + CSRF. Tailscale publica Office por
  socket Unix/serve privado con origen exacto y sin Funnel; Office local directo
  sigue en loopback.

## 18. Observabilidad, ledger, accounting y auditoría

- **Disparador:** cada llamada de modelo, tool, worker, verifier, reviewer,
  gate, entrega, evento de runtime o configuración.
- **Servicios:** todos los servicios reportan/proyectan a Core; Office lee
  proyecciones; OTel opcional.
- **Roles:** sin autoridad de modelo; Core/telemetría determinista.
- **Módulos:** `observability.rs`, `telemetry.rs`, `trace.rs`,
  `otel_metrics.rs`, `otel_signals.rs`, `otel_sink.rs`,
  `stage_telemetry.rs`, `db/stage_telemetry.rs`, `db/accounting.rs`,
  `inference_ledger.rs`, `db/inference_ledger.rs`, `db/model_calls.rs`,
  `db/provider_sessions.rs`, `db/events.rs`, `progress.rs`, `role_usage` en
  `db/agent_runtime.rs`, `bin/core.rs`; Office `Runtime`, `CampaignDetail`,
  `Director`, `StageTelemetry`.
- **Secuencia:** Core persiste eventos append-only, usage/costo/tokens por rol
  y proveedor, reservas/settlement/replay fence del ledger, receipts de
  verificación/review/gate y trazas redactadas; telemetría nunca concede
  autoridad ni es cap de productividad; budgets son opcionales (`null` =
  ilimitado) y el no-progress se mide por delta de evidencia.

## 19. Flujos de desarrollo/pruebas (no productivos)

- **Servicios:** `dev`, `sqlx-metadata`, `git-fixture`, `model-fixture`,
  `e2e-core`, `e2e-core-stage`, bundles de imagen.
- **Roles:** ninguno de producto; fixtures deterministas.
- **Módulos/scripts:** `xtask/src/**`, `scripts/e2e/**`,
  `scripts/fixtures/compose-model-fixture.py`, `xtask/src/e2e_harness/*`,
  `native/tests/*`, `office/e2e-browser/*`, `scripts/ci/*`.
- **Secuencia:** pruebas E2E levantan Core/Worker/Supervisor/runtime con
  provider fake y Git fixture; `e2e-core*` prepara/coordina stages; `dev`
  ejecuta toolchain; `sqlx-metadata` valida queries offline contra DB
  desechable. Son harness de diagnóstico, no aceptación independiente.
