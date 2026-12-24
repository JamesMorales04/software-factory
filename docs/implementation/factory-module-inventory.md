# Inventario de módulos y componentes — Software Factory

**Estado:** árbol actual de `rework/agent-execution-cutover` (post Refactor 2).
**Alcance:** servicios Compose, binarios Rust, módulos de librería Rust, capa
de datos SQLite, componentes/vistas Office, assets de agentes, migraciones y
superficie de automatización.

## 1. Servicios y procesos (Compose)

| Servicio | Binario / imagen | Responsabilidad |
|---|---|---|
| `core` | `factory-core` + Office estática | API Core, autoridad, persistencia, scheduler, Office |
| `runtime` | `factory-runtime-broker` / runtime | Runtime privado, broker de ejecución y sesiones |
| `supervisor` | `factory-supervisor` | Proceso sandbox de workspaces/volúmenes; no es rol agente |
| `worker` | `factory-worker` | Ejecuta el intento, tool-loop, checks y reporte al Supervisor/Core |
| `verifier` | `factory-verifier` | Ejecuta checks congelados y emite evidencia |
| `reviewer` | `factory-reviewer` + sesiones Core del rol `reviewer` | El binario `factory-reviewer` es el proceso determinista de revisión final-diff (inspección y receipt determinista); el rol `reviewer` model-backed se ejecuta como sesiones/principals Core con bundles congelados, `COMBINED`/`INDEPENDENT` y skills de especialidad |
| `openspec-validate` | imagen `openspec` | Validación one-shot de proyección OpenSpec |
| `init` | `factory-compose-init` | Bootstrap de secretos, identidades, volúmenes y configuración |
| `provider-bundle` | bundle de providers | Construye/empaqueta artefactos de providers |
| `dependency-bundle` | bundle de dependencias | Construye catálogo/artefactos de dependencias |
| `environment-builder-bundle` | bundle de build de entorno | Construye builder de entornos |
| `git-fixture` | fixture Git | Servidor Git determinista para E2E |
| `model-fixture` | `factory-fixture-provider` / `factory-fixture-codex` | Provider/modelo fake para E2E |
| `e2e-core`, `e2e-core-stage` | `factory-e2e-core` | Coordinación E2E dentro de Compose |
| `tailscale` | Tailscale Serve privado | Acceso privado opcional; sin Funnel |
| `dev`, `sqlx-metadata` | `devcontainer` | Desarrollo y metadata SQLx offline (`compose.dev.yaml`) |

Redes: `factory-control`, `factory-egress`. Volúmenes: configuración de cada
servicio, `factory-data`, `factory-projects`, `factory-provider-sessions`,
`factory-image-bundle`, `factory-engine`, estados de supervisor/verifier/
reviewer, estado Tailscale y uplink.

## 2. Binarios Rust (`factory-native`)

- `factory-core` — API HTTP Core, autoridad, scheduler, tasas/ledger, Office.
- `factory-worker` — Worker de ejecución y protocolo tool-loop.
- `factory-verifier` — Verificador determinista.
- `factory-reviewer` — Proceso determinista de revisión final-diff (no implementa `codex-login`/`codex-status` ni elige provider/modelo; el rol `reviewer` model-backed se orquesta como sesiones Core con bundles congelados).
- `factory-supervisor` — Supervisor sandbox de workspaces.
- `factory-runtime-broker` — Engine/broker de runtime y Podman anidado.
- `factory-compose-init` — Inicialización de Compose/secretos/identidades.
- `factory-environment-builder` — Resolver/builder de entornos Nix/entorno.
- `factory-dependency-acquire` — Adquisición de dependencias.
- `factory-dependency-egress-proxy` — Proxy de egress de dependencias.
- `factory-provider-bridge` — Adaptador/puente raw de providers.
- `factory-egress-bridge` — Puente de egress restringido.
- `factory-fixture-provider` — Provider OpenAI-compatible fake.
- `factory-fixture-codex` — Fixture Codex fake.
- `factory-provider-probe` — Probe de providers.
- `factory-provider-smoke` — Smoke test de providers.
- `factory-policy-probe` — Probe de política (feature `test-support`).
- `factory-s4d-evaluate` — Evaluador de harness S4d.
- `factory-repo-hygiene` — Higiene/escaneo de repositorio.
- `factory-architecture-check` — Comprobación arquitectónica.
- `factory-e2e-core` — Coordinador E2E en Compose.
- `factory-browser` — Automatización de navegador.
- `factory-browser-fixture` — Servidor fixture de navegador.

## 3. Módulos Rust (`native/src`)

### 3.1 Runtime de agentes, roles y prompts

`agent_runtime/mod.rs`, `agent_runtime/api.rs`, `agent_runtime/campaign.rs`,
`agent_runtime/discovery.rs`, `agent_runtime/implementation.rs`,
`agent_runtime/provider.rs`, `agent_runtime/review_fleet.rs`,
`agent_runtime/routing.rs`, `agent_runtime/supervisor.rs`,
`agent_assets.rs`, `agent_handoff.rs`, `agent_roles.rs`, `agentic.rs`,
`office_api.rs` (contrato DTO de Office exportado a `office/src/generated/officeApi.ts` por ts-rs),
`output_contracts.rs`, `model_gateway.rs`, `model_output.rs`,
`model_routing.rs`, `worker_protocol.rs`, `review_roles.rs`,
`reviewer_identity.rs`, `review.rs`, `quality.rs`, `skill_registry.rs`,
`knowledge.rs`, `agent_capability_probe.rs`, `agent_tools.rs`,
`attempt_grant.rs`, `subscription_admission.rs`.

### 3.2 Intake, planning y dominio de tareas

`intake.rs`, `issue_intake.rs`, `lead.rs`, `lead_model.rs`, `autonomy.rs`,
`autonomy_charter.rs`, `project_policy.rs`, `project_import.rs`,
`project_files.rs`, `project_sync.rs`, `progress.rs`, `workflow.rs`,
`verification_contract.rs`, `acceptance_oracle.rs`, `evaluation.rs`,
`cheap_ops.rs`, `candidate_diff.rs`, `spec_publish.rs`, `delivery.rs`,
`delivery_tests.rs`, `recovery.rs`, `replay.rs`.

Submódulos de planificación: `planning/mod.rs`, `planning/architecture.rs`,
`planning/docs.rs`, `planning/dod.rs`, `planning/environment.rs`,
`planning/findings.rs`, `planning/helper_exceptions.rs`,
`planning/helper_facts.rs`, `planning/identity_facts.rs`,
`planning/lead_classification.rs`, `planning/license_decision.rs`,
`planning/license_decision/tests.rs`, `planning/license_policy.rs`,
`planning/route.rs`, `planning/skill_refresh.rs`, `planning/skills.rs`,
`planning/skills/catalog.rs`, `planning/stack.rs`.
(`planning/prompts.rs` fue retirado.)

### 3.3 Ejecución, providers, sandbox, herramientas y entorno

`execution.rs`, `execution_policy.rs`, `execution_profile.rs`,
`provider_adapter.rs`, `provider_catalog.rs`, `provider_egress.rs`,
`provider_lifecycle.rs`, `provider_patch.rs`, `provider_reliability.rs`,
`provider_sandbox.rs`, `provider_secrets.rs`, `provider_session.rs`,
`provider_stream.rs`, `sandbox.rs`, `podman_adapter.rs`, `runtime.rs`,
`runtime_broker.rs`, `service_network.rs`, `workspace.rs`,
`workspace_archive.rs`, `repository.rs`, `git_adapter.rs`, `github.rs`,
`github_sync.rs`, `dependencies.rs`, `dependency_broker.rs`,
`dependency_egress.rs`, `dependency_service.rs`, `tool_gateway.rs`,
`mcp_client.rs`, `context.rs`, `context7.rs`, `browser.rs`, `protocol.rs`,
`sse.rs`, `codex_auth.rs`, `codex_review.rs`.

Submódulos `environment_builder/`: `mod.rs`, `cli.rs`, `closure.rs`,
`commands.rs`, `disk.rs`, `metadata.rs`, `nix.rs`, `path.rs`, `policy.rs`,
`process.rs`, `receipt.rs`, `request.rs`, `sbom.rs`, `util.rs`.

Submódulos `issues/`: `mod.rs`, `delivery.rs`, `delivery_tests.rs`.

### 3.4 Persistencia SQLite (`native/src/db`)

`mod.rs`, `accounting.rs`, `access_revocation.rs`, `agent_roles.rs`,
`agent_runtime.rs`, `agent_tools.rs`, `agent_workgraph.rs`,
`agentic_assessments.rs`, `agentic_charter.rs`, `agentic_knowledge.rs`,
`agentic_operations.rs`, `agentic_participants.rs`, `agentic_plans.rs`,
`authorization.rs`, `delegations.rs`, `delivery.rs`, `device_pairing.rs`,
`device_sessions.rs`, `environment.rs`, `events.rs`, `execution_profiles.rs`,
`execution_receipts.rs`, `github.rs`, `inference_ledger.rs`, `intake.rs`,
`issue_intake.rs`, `issue_intake_tests.rs`, `issue_links.rs`, `lead.rs`,
`license_decisions.rs`, `license_decisions/tests.rs`, `lifecycle.rs`,
`model_calls.rs`, `participants.rs`, `planning.rs`, `portable_config.rs`,
`project_configs.rs`, `projects.rs`, `provider_extra_usage.rs`,
`provider_sessions.rs`, `provider_settings.rs`, `quality.rs`,
`stage_telemetry.rs`, `subscription_admissions.rs`,
`tests.rs`, `tool_gateway.rs`, `upgrade_subscription_turn_cost.rs`,
`wave0_contracts.rs`, `wave12_fixture.rs`, `workers.rs`, `workflow.rs`,
`acceptance_oracle.rs`.

### 3.5 Configuración, seguridad, identidad y observabilidad

`portable_config.rs`, `execution_profile.rs`, `toml_config.rs`,
`device_pairing.rs`, `device_pairing_code_tests.rs`, `device_session.rs`,
`secrets.rs`, `secure_compare.rs`, `observability.rs`, `otel_metrics.rs`,
`otel_signals.rs`, `otel_sink.rs`, `telemetry.rs`, `trace.rs`,
`stage_telemetry.rs`, `funding_status.rs`, `openspec.rs`, `openspec_cli.rs`,
`lib.rs`.

### 3.6 Binarios y soporte (`native/src/bin`)

`core.rs`, `core_support/wave12_support.rs`, `worker.rs`, `reviewer.rs`,
`verifier.rs`, `supervisor.rs`, `runtime_broker.rs`, `compose_init.rs`,
`environment_builder.rs`, `dependency_acquire.rs`,
`dependency_egress_proxy.rs`, `provider_bridge.rs`, `egress_bridge.rs`,
`fixture_provider.rs`, `fixture_codex.rs`, `provider_probe.rs`,
`provider_smoke.rs`, `policy_probe.rs`, `s4d_evaluate.rs`, `repo_hygiene.rs`,
`architecture_check.rs`, `e2e_coordinator.rs`, `browser.rs`,
`browser_fixture_server.rs`, `factory-tool-gateway.rs`.

## 4. Office (React/TypeScript)

### 4.1 Vistas (`office/src/views`)

`Home.tsx`, `HomeThread.tsx`, `Requests.tsx`, `RequestWorkspace.tsx`,
`RequestAssessment.tsx`, `RequestPlan.tsx`, `RequestState.tsx`,
`RequestTrace.tsx`, `Projects.tsx`, `ProjectDetail.tsx`, `ProjectFiles.tsx`,
`Campaigns.tsx`, `CampaignDetail.tsx`, `Director.tsx`, `AgentOffice.tsx`,
`AgentRoles.tsx`, `Runtime.tsx`, `ExecutionProfiles.tsx`, `Skills.tsx`,
`KnowledgePanel.tsx`, `EnvironmentPanel.tsx`, `Specs.tsx`,
`DecisionInbox.tsx`, `Charter.tsx`, `ToolGrants.tsx`, `Issues.tsx`,
`LicenseDecisions.tsx`, `FundingReadiness.tsx`, `ProviderFundingStatus.tsx`,
`Settings.tsx`, `AccessDevices.tsx`, `DevicePairClaim.tsx`.

### 4.2 Componentes (`office/src/components`)

- **agent-roles**: `AgentRoleMatrix.tsx`, `AgentRoleEditor.tsx`,
  `AgentPolicyEditors.tsx`, `AgentRoleBadges.tsx`, `CapabilityProbePanel.tsx`,
  `ReviewerOverrides.tsx`, `agentRoleDraft.ts`, `agentPolicyDraft.ts`.
- **agent-runtime**: `CampaignAgentRuntime.tsx`, `AgentRuntimePreparation.tsx`,
  `AgentRuntimeFacts.tsx`, `AgentRuntimeHandoffs.tsx`,
  `AgentRuntimePlanPaths.tsx`, `AgentRuntimePolicy.tsx`,
  `AgentRuntimeSupervision.tsx`, `AgentRuntimeUsage.tsx`,
  `agentRuntimeFormat.ts`.
- **agent-tools**: `AgentRuntimeToolGrants.tsx`, `ToolCatalogPanel.tsx`,
  `ToolGrantList.tsx`, `ToolGrantPolicyEditor.tsx`, `ToolRequestList.tsx`,
  `ToolOwnerRequestList.tsx`, `ToolScope.tsx`, `toolGrantDraft.ts`,
  `toolGrantResolution.ts`.
- **office**: `AgentOfficeFloor.tsx`, `AgentOfficeIsometric.tsx`,
  `CampaignDelivery.tsx`, `CampaignProgressHolds.tsx`, `CampaignPulse.tsx`,
  `CandidateDiff.tsx`, `CandidateEvidence.tsx`, `CandidatePullRequest.tsx`,
  `CheapOpsPanel.tsx`, `DecisionCard.tsx`, `DeliveryPolicyEditor.tsx`,
  `DirectorTableRegion.tsx`, `LinkedIssues.tsx`, `ModelCallResolution.tsx`,
  `OfficeAvatarFigure.tsx`, `OfficeAvatar.tsx`, `OfficeRoomBackdrop.tsx`,
  `OfficeRoomFurniture.tsx`, `OfficeStudioShell.tsx`,
  `ParticipantInspector.tsx`, `ParticipantSessionList.tsx`,
  `StageTelemetry.tsx`, `StageTelemetryPanel.tsx`, `StatusBadge.tsx`,
  `WorkGraph.tsx`, `officeAvatarAppearance.ts`, `officeSceneLayout.ts`,
  `participantLabels.ts`, `workGraphLayout.ts`.
- **ui**: `Badge.tsx`, `Button.tsx`, `Field.tsx`, `Surface.tsx`, `Tabs.tsx`,
  `Tooltip.tsx`, `cn.ts`.
- **shell/shared**: `AppShell.tsx`, `CommandPalette.tsx`, `HealthBadge.tsx`,
  `Markdown.tsx`.

### 4.3 Soporte Office (`office/src`)

`App.tsx`, `main.tsx`, `coreApi.ts`, `executionDefaults.ts`, `format.ts`,
`navigation.ts`, `theme.tsx`, `workspace.ts`, `leadDelegations.ts`,
`stageTelemetryValidation.ts`, `legacyCredentials.ts`, `visual-harness.tsx`,
`generated/{agentRoles,agentRuntime,agentTools,stageTelemetry}.ts`,
`i18n/{index,catalog,catalog.en,catalog.es,translate,types,I18nProvider,LanguageSwitcher}.ts(x)`,
`test/*` fixtures y `e2e-browser/*` journeys.

## 5. Assets de agentes, migraciones y automatización

- **Prompts code-owned** (`agents/prompts`): `common/{policy,authority-boundaries,output-contract,evidence-contract,untrusted-data,tool-and-scope-rules}.md`;
  `SYSTEM.md` por rol (lead, triage, planner, spec-manager, explorer,
  librarian, implementer, repairer, reviewer, operation-manager) y acciones
  `actions/*.md` (route, assess, work-graph, plan-consistency,
  stack-architecture, environment-review, specify, explore, research,
  skill-author, source-license-review, implement, repair, review,
  combined-review, supervise).
- **Skills code-owned** (`agents/skills`): `factory-core-protocol`,
  `factory-self-maintenance`, `factory-repo-operations`, `role/<rol>/SKILL.md`
  y `role/reviewer/{base,functional,architecture,code-quality,security,testing,operability}/SKILL.md`.
- **Migraciones relevantes del cutover**: baseline pre-cutover
  `0114_quality_oracle_enforcement.sql` (no existen archivos `0115`–`0122` en el
  árbol), rango real `0001`–`0114` y `0123`–`0128`:
  `0123_agent_execution_topology.sql`, `0124_skill_registry.sql`,
  `0125_agent_reviewer_override_thinking.sql`,
  `0126_quality_gate_canonical_receipts.sql`,
  `0127_skill_registry_integrity.sql` (sin tablas nuevas) y
  `0128_db_planning_integrity.sql` (integridad DB/planning, elimina
  `factory_settings`). Ver la [migración del cutover](agent-execution-cutover-migration.md).
- **Automatización**: `scripts/ci/audit-agent-execution-cutover.py`,
  `scripts/ci/audit-refactor-2.py`, `scripts/ci/*`, `scripts/e2e/**`,
  `scripts/compose-*.mjs`, `scripts/fixtures/**`, `xtask/src/**`,
  `.github/scripts/check-compose-policy.py`, `.github/workflows/**`.
- **Contratos/ADR**: `docs/contracts/{agent-roles,agent-execution-cutover,agent-prompts-skills-outputs,agentic-flow,...}.md`,
  `docs/architecture/decisions/ADR-0051-*`, `docs/implementation/refactor-2-ownership.md`,
  `docs/implementation/refactor-2-verification-report.md`,
  `docs/implementation/next-refactor-plan.md`.
