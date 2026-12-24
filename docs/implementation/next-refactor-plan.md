# Inventario de módulos y plan del siguiente refactor

**Fecha:** 2026-12-23.
**Base:** rama `rework/agent-execution-cutover`.
**Estado:** documento histórico de planificación de Refactor 2. Refactor 2 y el
cutover de ejecución de agentes ya están implementados e integrados en la rama
(R2-1, R2-2, R2-3, R2-4, R2-5, R2-1b/R2-4b y migraciones `0123`–`0128`);
evidencia determinista en
[refactor-2-verification-report.md](refactor-2-verification-report.md) y
[agent-execution-cutover-verification-report.md](agent-execution-cutover-verification-report.md).
Las pruebas reales/Compose/browser siguen `NOT_TESTED`/`BLOCKED`. Las secciones
de "próximo refactor" se conservan como procedencia del plan, no como trabajo
pendiente.
**Criterio:** `REWORKED`/`TOUCHED` = archivo modificado en el cutover de ejecución de
agentes (cambio de contrato, wiring, migración, fixtures o formato). `PENDING` =
sin cambios en este cutover; no implica que sea legacy ni que esté roto.

## 1. Módulos Rust reworkeados / tocados en el cutover

### Runtime, roles y contratos

`agent_assets.rs`, `agent_handoff.rs`, `agent_roles.rs`, `agentic.rs`,
`agent_runtime/campaign.rs`, `agent_runtime/discovery.rs`,
`agent_runtime/implementation.rs`, `agent_runtime/mod.rs`,
`agent_runtime/provider.rs`, `agent_runtime/review_fleet.rs`,
`agent_runtime/routing.rs`, `agent_runtime/supervisor.rs`, `execution_policy.rs`,
`execution_profile.rs`, `model_gateway.rs`, `model_output.rs`,
`model_routing.rs`, `output_contracts.rs`, `planning/mod.rs`,
`planning/prompts.rs` (vaciado de constructores libres), `planning/route.rs`,
`portable_config.rs`, `review_roles.rs`, `reviewer_identity.rs`,
`skill_registry.rs`, `worker_protocol.rs`, `knowledge.rs`,
`inference_ledger.rs`, `subscription_admission.rs`, `lib.rs`.

### Skills y planificación

`planning/skills.rs`, `planning/skills/catalog.rs`,
`planning/skill_refresh.rs`, `knowledge.rs`, `skill_registry.rs`,
`planning/route.rs`, `planning/mod.rs`.

### Persistencia

`db/agentic_knowledge.rs`, `db/agent_roles.rs`, `db/agent_runtime.rs`,
`db/agent_tools.rs`, `db/agent_workgraph.rs`, `db/execution_profiles.rs`,
`db/inference_ledger.rs`, `db/intake.rs`, `db/issue_intake.rs`,
`db/issue_intake_tests.rs`, `db/lead.rs`, `db/model_calls.rs`, `db/mod.rs`,
`db/planning.rs`, `db/portable_config.rs`, `db/provider_sessions.rs`,
`db/provider_settings.rs`, `db/quality.rs`, `db/stage_telemetry.rs`,
`db/tests.rs`, `db/wave12_fixture.rs`, `db/workers.rs`.

### Binarios y procesos

`bin/compose_init.rs`, `bin/core.rs`, `bin/e2e_coordinator.rs`,
`bin/reviewer.rs`, `bin/verifier.rs`, `bin/worker.rs`.

### Pruebas de integración

`native/tests/agent_execution_cutover.rs`, `native/tests/migration_skill_refresh.rs`,
`native/tests/e2e_fixture_dispatch.rs`.

### Assets, migraciones, Compose y scripts

`agents/prompts/**`, `agents/skills/**`, `migrations/0123_agent_execution_topology.sql`,
`migrations/0124_skill_registry.sql`,
`migrations/0125_agent_reviewer_override_thinking.sql`, `factory.example.json`,
`compose.yaml`, `compose.e2e.yaml`, `deploy/Containerfile`,
`deploy/Containerfile.verifier`, `deploy/Containerfile.worker`, `deploy/README.md`,
`scripts/ci/audit-agent-execution-cutover.py`, `scripts/e2e/**` (fixtures de
recuperación/intake), `scripts/real-provider-uat.mjs`,
`scripts/compose-product-browser-uat.mjs`, `xtask/src/e2e_harness/{bind,host,provision}.rs`,
`.github/scripts/check-compose-policy.py` y su test.

## 2. Módulos Rust todavía NO reworkeados en este cutover

### Runtime / dominio

- `lead.rs`, `lead_model.rs`, `intake.rs`, `issue_intake.rs`, `quality.rs`,
  `review.rs`, `evaluation.rs`, `progress.rs`, `workflow.rs`, `runtime.rs`,
  `execution.rs`, `funding_status.rs`, `acceptance_oracle.rs`,
  `verification_contract.rs`, `autonomy.rs`, `autonomy_charter.rs`,
  `cheap_ops.rs`, `stage_telemetry.rs`, `delivery.rs`.
- `agent_runtime/api.rs` (DTO/proyección de metadata pendiente de exponer
  campos nuevos de sesión/usage/reviewer), `agent_capability_probe.rs`,
  `agent_tools.rs`, `attempt_grant.rs`.

### Planning todavía no migrado a sesiones de rol

`planning/architecture.rs`, `planning/docs.rs`, `planning/dod.rs`,
`planning/environment.rs`, `planning/findings.rs`,
`planning/helper_exceptions.rs`, `planning/helper_facts.rs`,
`planning/identity_facts.rs`, `planning/lead_classification.rs`,
`planning/license_decision.rs`, `planning/license_decision/tests.rs`,
`planning/license_policy.rs`, `planning/stack.rs`.

### DB no tocada

`db/acceptance_oracle.rs`, `db/access_revocation.rs`, `db/accounting.rs`,
`db/agentic_assessments.rs`, `db/agentic_charter.rs`, `db/agentic_operations.rs`,
`db/agentic_participants.rs`, `db/agentic_plans.rs`, `db/authorization.rs`,
`db/delegations.rs`, `db/delivery.rs`, `db/device_pairing.rs`,
`db/device_sessions.rs`, `db/environment.rs`, `db/events.rs`,
`db/execution_receipts.rs`, `db/github.rs`, `db/issue_links.rs`,
`db/license_decisions.rs`, `db/license_decisions/tests.rs`, `db/lifecycle.rs`,
`db/participants.rs`, `db/project_configs.rs`, `db/projects.rs`,
`db/provider_extra_usage.rs`, `db/runtime_settings.rs`,
`db/subscription_admissions.rs`, `db/tool_gateway.rs`,
`db/upgrade_subscription_turn_cost.rs`, `db/wave0_contracts.rs`, `db/workflow.rs`.

### Providers, sandbox, tools y delivery

`provider_adapter.rs`, `provider_catalog.rs`, `provider_egress.rs`,
`provider_lifecycle.rs`, `provider_patch.rs`, `provider_reliability.rs`,
`provider_sandbox.rs`, `provider_secrets.rs`, `provider_session.rs`,
`provider_stream.rs`, `sandbox.rs`, `podman_adapter.rs`, `runtime_broker.rs`,
`service_network.rs`, `tool_gateway.rs`, `mcp_client.rs`, `context.rs`,
`context7.rs`, `browser.rs`, `protocol.rs`, `sse.rs`, `workspace.rs`,
`workspace_archive.rs`, `repository.rs`, `project_import.rs`,
`project_files.rs`, `project_policy.rs`, `project_sync.rs`, `git_adapter.rs`,
`github.rs`, `github_sync.rs`, `delivery.rs`, `delivery_tests.rs`,
`issues/delivery.rs`, `issues/mod.rs`, `issues/delivery_tests.rs`,
`spec_publish.rs`, `dependencies.rs`, `dependency_broker.rs`,
`dependency_egress.rs`, `dependency_service.rs`, `environment_builder/**`
(todos sus submódulos).

### Bins y soporte no tocados

`bin/architecture_check.rs`, `bin/browser.rs`, `bin/browser_fixture_server.rs`,
`bin/core_support/wave12_support.rs`, `bin/dependency_acquire.rs`,
`bin/dependency_egress_proxy.rs`, `bin/egress_bridge.rs`,
`bin/environment_builder.rs`, `bin/factory-tool-gateway.rs`,
`bin/fixture_codex.rs`, `bin/fixture_provider.rs`, `bin/policy_probe.rs`,
`bin/provider_bridge.rs`, `bin/provider_probe.rs`, `bin/provider_smoke.rs`,
`bin/repo_hygiene.rs`, `bin/runtime_broker.rs`, `bin/s4d_evaluate.rs`,
`bin/supervisor.rs` (proceso `factory-supervisor`, no es el rol agente).

### Observabilidad, seguridad y utilidades

`observability.rs`, `otel_metrics.rs`, `otel_signals.rs`, `otel_sink.rs`,
`telemetry.rs`, `trace.rs`, `secrets.rs`, `secure_compare.rs`,
`device_pairing.rs`, `device_session.rs`, `device_pairing_code_tests.rs`,
`recovery.rs`, `replay.rs`, `candidate_diff.rs`, `codex_auth.rs`,
`codex_review.rs`, `openspec.rs`, `openspec_cli.rs`, `toml_config.rs`.

## 3. Office / UI

### Vistas y componentes reworkeados

- `views/AgentRoles.tsx`, `views/ExecutionProfiles.tsx`, `views/Runtime.tsx`,
  `views/Skills.tsx`, `views/KnowledgePanel.tsx`, `views/Home.tsx`.
- `components/agent-roles/{AgentRoleEditor,ReviewerOverrides,AgentPolicyEditors}.tsx`,
  `components/agent-roles/agentPolicyDraft.ts`.
- `components/agent-runtime/{AgentRuntimeFacts,AgentRuntimeHandoffs,AgentRuntimeUsage}.tsx`.
- `coreApi.ts`, `generated/{agentRoles,agentRuntime}.ts`, `i18n/catalog.{en,es}.ts`,
  fixtures/tests y e2e-browser relacionados.
- `components/agent-roles/ReviewerOverrides.tsx` sigue siendo solo lectura; la
  edición con dropdowns está pendiente.

### Vistas/componentes todavía no reworkeados

`views/AccessDevices.tsx`, `AgentOffice.tsx`, `CampaignDetail.tsx`,
`Campaigns.tsx`, `Charter.tsx`, `DecisionInbox.tsx`, `DevicePairClaim.tsx`,
`Director.tsx` (solo fixture/test), `EnvironmentPanel.tsx`,
`FundingReadiness.tsx`, `HomeThread.tsx`, `Issues.tsx`,
`LicenseDecisions.tsx`, `ProjectDetail.tsx`, `ProjectFiles.tsx`, `Projects.tsx`,
`ProviderFundingStatus.tsx`, `RequestAssessment.tsx`, `RequestPlan.tsx`,
`RequestState.tsx`, `Requests.tsx`, `RequestTrace.tsx`, `RequestWorkspace.tsx`,
`Settings.tsx`, `Specs.tsx`, `ToolGrants.tsx`; componentes `agent-tools/**`,
`office/**` (AgentOffice, Candidate*, Campaign*, DirectorTableRegion,
Participant*, StageTelemetry, WorkGraph, DeliveryPolicy, etc.),
`ui/**`, `AppShell.tsx`, `CommandPalette.tsx`, `HealthBadge.tsx`, `Markdown.tsx`.

## 4. Próximo refactor propuesto (Refactor 2)

### Objetivo

Cerrar la dualidad que queda fuera del alcance de este cutover:

1. **Quality Gate y receipts**: eliminar el camino legacy de
   `quality.rs`/`db/quality.rs`/`/quality/receipts` que aún valida reservas
   `SEMANTIC_REVIEWER`/modelos de forma propia y conectar
   `validate_review_gate_receipts` al Gate canónico; retirar
   `semantic_review_enabled` de `db/runtime_settings.rs`/config/UI; remapear
   filas históricas del ledger con una migración nueva (`0126_*`) o documentar
   una política de lectura histórica fail-closed.
2. **Intake/Planning sin llamadas Lead libres**: migrar los flujos legacy de
   `bin/core.rs`/`lead_model.rs`/`db/intake.rs`/`db/lead.rs` que aún arman
   prompts/decisiones fuera de `agent_runtime` a sesiones de rol con
   `agent_assets`/`output_contracts` (Triage, Planner, Spec Manager, Explorador,
   Librarian). Retirar `planning/prompts.rs` y los helpers de prompt libres;
   dejar un único camino productivo por acción.
3. **Superficies de configuración**: exponer endpoints HTTP y edición UI de
   `reviewer` overrides por especialidad con dropdowns proveedor/modelo/thinking;
   regenerar bindings TS sin el bloque manual; añadir a la UI de perfiles o roles
   la selección explícita de suscripción/fuente de financiación cuando el
   contrato la defina (hoy el perfil es policy-only y la suscripción es admisión
   por request).
4. **Office y observabilidad**: completar DTOs de runtime (`reviewerMode`,
   independencia, bundle/schema/skill metadata), pulir vistas no reworkeadas y
   actualizar matriz de paridad/roadmap con evidencia de navegador real.
5. **Cierre de deuda**: ejecutar suite `--lib` completa (resolver o aislar el
   hang de `db::device_pairing`), Compose real con `check-compose-policy.py`,
   provider real con envelope fresco, Tailscale/Windows/Chromium real.

### Orden de ejecución sugerido

| Fase | Alcance | Módulos principales | Criterio de salida |
|---|---|---|---|
| R2-0 | Contrato y ownership | `docs/contracts/*`, ADR nuevo | matriz de acciones legacy → sesión canónica aprobada |
| R2-1 | Gate/quality cutover | `quality.rs`, `db/quality.rs`, `db/runtime_settings.rs`, `bin/core.rs`, `agent_runtime/review_fleet.rs`, migración `0126` | Gate rechaza receipts no canónicos; no existe toggle semántico; tests de upgrade/replay |
| R2-2 | Intake/Planning sessions | `lead_model.rs`, `intake.rs`, `issue_intake.rs`, `db/intake.rs`, `db/lead.rs`, `planning/*`, `bin/core.rs` | 0 prompts libres de rol; todos los flujos usan bundles/contratos; E2E fake de intake→plan→spec |
| R2-3 | Config/overrides UI | `db/agent_roles.rs`, `bin/core.rs`, `office/src/components/agent-roles/ReviewerOverrides.tsx`, `coreApi.ts`, generated TS | endpoints + dropdowns editables + roundtrip portable thinking/overrides |
| R2-4 | Runtime DTO/Office parity | `agent_runtime/api.rs`, `office/src/views/*`, `office/src/components/office/*` | metadata visible, matriz de paridad actualizada, browser tests |
| R2-5 | Verificación real | scripts/xtask/Compose | Compose real, provider real opcional con envelope, Tailscale boundary y Windows `NOT_TESTED`/`BLOCKED` explícitos |

### Criterios de aceptación del siguiente refactor

- Un único camino productivo por acción; sin endpoints o helpers legacy que
  ejecuten roles con prompts libres o acepten receipts no canónicos.
- `semantic_review_enabled`, `SemanticReviewer` y cualquier remapeo histórico
  quedan eliminados o migrados con evidencia; no quedan flags de desactivación de
  supervisión/reviewer.
- `agents.routes` y `factory.example.json` incluyen `thinking` y los overrides de
  reviewer se editan desde Office con dropdowns; sin inputs libres para
  proveedor/modelo/thinking.
- `cargo fmt`, `cargo check --all-targets --features test-support`, suites Rust
  afectadas, `factory-core`/`worker`/`reviewer`, Office y auditoría de cutover
  verdes; `Compose/real/browser` con estado honesto `NOT_TESTED`/`BLOCKED`.
