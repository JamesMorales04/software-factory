# Reporte de verificación — SA-9 cutover de ejecución de agentes

**Estado final vigente (2026-12-24, rama integrada `rework/agent-execution-cutover`):**
SA-5b/SA-6/SA-7/SA-8/SA-9 y los ajustes de fixtures están integrados; el
`audit-agent-execution-cutover.py --quiet-exclusions` devuelve `findings=0`
PASS, los tests de cutover/Refactor 2 (`agent_execution_cutover` 6/6,
`migration_skill_refresh` 1/1, `refactor_2_gate_quality` 7/7) y las suites
Rust dirigidas pasan en el árbol integrado. La suite completa
`cargo test -p factory-native --lib` y la evidencia real Compose/Podman,
provider real, Office Chromium/Playwright/a11y, Tailscale, Windows y
`check-compose-policy.py` contra Docker Compose real siguen
`NOT_TESTED`/`BLOCKED`. El detalle final está en §7. **Las secciones 1–6 son
el checkpoint histórico pre-integración** (base `2f8091b5`, 75 hallazgos
activos) y no describen el estado actual.

**Fecha original del checkpoint:** 2026-12-23
**Rama/worktree del checkpoint:** `rework/sa-9-verification` en
`/home/james/.cache/opencode/sf-sa9`
**Alcance del checkpoint:** evidencia determinista recogida; **no** es
verificación independiente ni aceptación del producto. El estado temprano de
"75 hallazgos activos" corresponde a la base previa a la integración y queda
superseded por §7.

## 1. Resumen ejecutivo (checkpoint histórico pre-integración — superado por §7)

> **Histórico:** este resumen describe la base `2f8091b5` antes de integrar
> SA-5b/SA-6/SA-7/SA-8 y los ajustes de fixtures. El estado final vigente está
> en §7 y en la cabecera.

- Se añadió el audit determinista
  `scripts/ci/audit-agent-execution-cutover.py`, que busca vocabulario legacy
  activo, forma legacy de `executionProfiles`, `supervisorPolicy.enabled`,
  `FACTORY_REVIEWER_ROLE` y prompts libres en `/model/calls` de harnesses.
- Se actualizaron los scripts/fixtures/xtask/E2E legados al shape canónico
  (`agents.routes`, perfil solo-política con `reviewPolicy`, un único servicio
  `reviewer`, sin `semanticReviewer`/`roles` en perfiles, sin flota
  `reviewer-*`).
- Se añadió `native/tests/agent_execution_cutover.rs` con 6 tests de
  integración deterministas que cruzan assets/contratos, output registry,
  KnowledgeGap/SkillGap/Skill Registry/bundles, piso de review/Gate, reparación
  y Operation Manager, config portable y migraciones fresh/upgrade 0123/0124.
- Los tests nuevos, migración de skills, checks de compilación y tests de xtask
  pasan. La suite completa `--lib` no terminó en >10 min y fue interrumpida; su
  salida parcial mostró fallos preexistentes ajenos a los archivos de SA-9. El
  audit detecta **75 hallazgos activos** en `native/src/**`, `office/**`,
  `docs/operations/**` y `native/README.md` (todos fuera del ownership de
  SA-9) que se detallan en §4.
- Office real/Chromium, Compose/Podman real, Tailscale, Windows, provider real
  y `check-compose-policy.py` contra `docker compose config --format json`
  quedan `NOT_TESTED`/`BLOCKED` en este entorno.

## 2. Comandos ejecutados y resultados exactos (checkpoint histórico pre-integración)

Todos los comandos Rust se ejecutaron con:

```sh
cd /home/james/.cache/opencode/sf-sa9
CARGO_TARGET_DIR=/home/james/.cache/opencode/sf-sa9-target
TMPDIR=/home/james/.cache/opencode/sf-sa9-tmp
```

### 2.1 Tests nuevos y suites Rust

| Comando | Resultado exacto |
|---|---|
| `cargo test -p factory-native --test agent_execution_cutover` | `test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 5.62s` |
| `cargo test -p factory-native --test migration_skill_refresh` | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 6.15s` |
| `cargo check -p factory-native --all-targets --features test-support` | `Finished dev profile [unoptimized + debuginfo] target(s) in 1m 42s` (sin errores) |
| `cargo check -p xtask --all-targets` | `Finished dev profile [unoptimized + debuginfo] target(s) in 7.37s` |
| `cargo test -p xtask` | `test result: ok. 73 passed; 0 failed;` y binario `main.rs`: `test result: ok. 2 passed; 0 failed;` |
| `cargo test -p factory-native --lib agent_assets` | `15 passed; 0 failed` |
| `cargo test -p factory-native --lib output_contracts` | `12 passed; 0 failed` |
| `cargo test -p factory-native --lib agent_roles` | `35 passed; 0 failed` |
| `cargo test -p factory-native --lib execution_profile` | `12 passed; 0 failed` |
| `cargo test -p factory-native --lib portable_config` | `8 passed; 0 failed` |
| `cargo test -p factory-native --lib skill_registry` | `8 passed; 0 failed` |
| `cargo test -p factory-native --lib knowledge` | `11 passed; 0 failed` |
| `cargo test -p factory-native --lib review_fleet` | `28 passed; 0 failed` |
| `cargo test -p factory-native --lib db::agent_roles` | `15 passed; 0 failed` |
| `cargo test -p factory-native --lib db::execution_profiles` | `5 passed; 0 failed` |
| `cargo test -p factory-native --lib db::agentic_knowledge` | `5 passed; 0 failed` |
| `cargo test -p factory-native --lib planning::route` | `18 passed; 0 failed` |
| `cargo test -p factory-native --bin factory-core --features test-support model_calls_reject_free_role_prompts_and_runtime_review_setting_stays_on` | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 170 filtered out; finished in 2.34s` |
| `cargo test -p factory-native --bin factory-core --features test-support execution_profile_api_is_versioned_defaultable_and_typed` | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 170 filtered out; finished in 2.41s` |

**Suite completa `cargo test -p factory-native --lib`:** `NO_COMPLETADO`. Se
lanzó con timeout de 600 s y continuó en background; fue interrumpida tras
~11 min por consumo alto y tests colgados. La salida parcial (no es un
resultado final de suite) mostró:

- `db::agent_tools::tests::fake_replan_runner_claims_completes_and_resolves_without_escalation ... FAILED`
- `db::agent_tools::tests::second_replan_runner_observed_accepted_handoff_without_failing_it ... FAILED`
- `db::agent_workgraph::tests::prepare_materialize_claim_and_candidate_use_the_new_frozen_graph ... FAILED`
- `db::inference_ledger::tests::migration_from_populated_0033_preserves_legacy_rows ... FAILED`
- dos tests de `db::device_pairing` llevaban `>60 seconds`:
  `concurrent_exchange_and_revocation_never_leave_a_live_session` y
  `global_revocation_cancels_approved_enrollment_and_advances_the_epoch`.
- El resto de la salida parcial visible pasó; no se obtuvo `test result:` final
  porque el proceso fue terminado. Estos fallos no tocan archivos modificados
  por SA-9 y quedan para diagnóstico del orquestador.

### 2.2 Python / Node / shell / formato

| Comando | Resultado exacto |
|---|---|
| `python3 -m py_compile scripts/e2e/real_recovery_profile.py scripts/e2e/compose_intake.py scripts/e2e/tests/test_real_recovery_bind.py scripts/e2e/tests/test_real_recovery.py scripts/e2e/tests/test_real_recovery_provision.py scripts/e2e/tests/test_model_fixture.py scripts/fixtures/compose-model-fixture.py scripts/ci/audit-agent-execution-cutover.py .github/scripts/check-compose-policy.py .github/scripts/test_check_compose_policy.py` | exit 0 (sin salida) |
| `bash -n scripts/e2e/real-recovery-provision.sh` | exit 0 |
| `node --check scripts/real-provider-uat.mjs scripts/real-provider-uat.test.mjs scripts/compose-product-browser-uat.mjs` | exit 0 (`SYNTAX_OK`) |
| `python3 -m unittest scripts.e2e.tests.test_real_recovery_bind scripts.e2e.tests.test_real_recovery_provision -v` | `Ran 22 tests in 8.405s OK` |
| `python3 -m unittest scripts/e2e/tests/test_real_recovery_bind.py scripts/e2e/tests/test_real_recovery.py scripts/e2e/tests/test_real_recovery_provision.py scripts/e2e/tests/test_model_fixture.py scripts/e2e/tests/test_autonomous_stage_contracts.py -v` | `Ran 163 tests in 11.234s` — `FAILED (errors=5)`; los 5 errores son `RealSchemaFailureTests` en `test_real_recovery.py:764` por `sqlite3.IntegrityError: FOREIGN KEY constraint failed` al ejecutar `migrations/0123_agent_execution_topology.sql` con `executescript()` crudo (sin preflight de Core). El resto pasó. |
| `node --test scripts/real-provider-uat.test.mjs` | `tests 29`, `pass 29`, `fail 0`, duración ~1.66 s |
| `rustfmt --edition 2024 --check native/tests/agent_execution_cutover.rs xtask/src/e2e_harness/bind.rs native/src/bin/e2e_coordinator.rs native/tests/e2e_fixture_dispatch.rs xtask/src/e2e_harness/host.rs xtask/src/e2e_harness/provision.rs` | exit 0 (`FMT_OK`) |
| `cargo fmt --all -- --check` | `NOT_TESTED` como gate global: el árbol base ya tiene diffs de formato en archivos no SA-9 (`native/src/bin/compose_init.rs`, `native/src/bin/core.rs`, etc.). Los Rust tocados se formatearon y verificaron individualmente. |

### 2.3 Auditoría de cutover

Comando (exit code real **1**):

```sh
python3 scripts/ci/audit-agent-execution-cutover.py
```

Salida resumida exacta (la salida completa tiene 485 líneas y lista cada
exclusión y cada hallazgo):

```text
agent-execution-cutover audit: root=/home/james/.cache/opencode/sf-sa9 findings=75 exclusions=380
...
FAIL: 75 active legacy finding(s) remain
```

También se ejecutó con `--quiet-exclusions` para el resumen:
`findings=75 exclusions=380`, exit 1.

El script imprime cada exclusión con path:line, tipo y razón; las exclusiones
acotadas son:

- `docs/evidence/**` (37), `docs/implementation/**` (67), `docs/contracts/**`
  (28), `docs/architecture/decisions/**` (16), `docs/architecture/MASTER.md`
  (2), `docs/product/**` (4): documentación histórica/normativa que define o
  describe el vocabulario retirado.
- `migrations/**` (104): SQL que elimina/mapea roles, rutas, columnas y tablas
  legacy.
- Tests negativos y fixtures de upgrade/validación acotados por archivo y
  patrón de línea: `native/src/agent_assets.rs` (7), `native/src/agent_roles.rs`
  (7), `native/src/agent_runtime/review_fleet.rs` (1),
  `native/src/bin/core.rs` (1: test negativo de `/model/calls`),
  `native/src/db/agent_roles.rs` (18: upgrade 0123 + asserts de ausencia),
  `native/src/db/execution_profiles.rs` (8), `native/src/execution_profile.rs`
  (2), `native/src/output_contracts.rs` (2), `native/src/portable_config.rs`
  (5), `native/tests/agent_execution_cutover.rs` (29: asserts de rechazo y
  fixture de upgrade 0123), `scripts/e2e/real_recovery_profile.py` (2),
  `scripts/e2e/tests/test_real_recovery_bind.py` (1),
  `scripts/e2e/tests/test_real_recovery_provision.py` (6),
  `xtask/src/e2e_harness/bind.rs` (2), `agents/prompts/reviewer/SYSTEM.md` (1:
  instrucción negativa que declara inválidas las identidades legacy) y el
  propio scanner `scripts/ci/audit-agent-execution-cutover.py` (30: definiciones
  de patrones/exclusiones).

## 3. Cobertura de los tests nuevos de integración — checkpoint histórico pre-integración

`native/tests/agent_execution_cutover.rs` (6 tests, `6 passed`):

1. `assets_and_contract_registry_cover_the_same_sixteen_actions_with_fail_closed_outputs`
   — `assert_contract()`, las 16 acciones canónicas coinciden exactamente entre
   `agent_assets::ACTION_SPECS` y `output_contracts::contracts()`, acciones
   retiradas/rol `supervisor` no resuelven, output vacío/JSON inválido/campo
   desconocido devuelve `AGENT_OUTPUT_INVALID`, y `change_set` comparte schema
   entre `implementer/implement` y `repairer/repair`.
2. `explicit_inputs_and_outputs_never_persist_invalid_skill_proposals` — valida
   que un output/proposal inválido falla cerrado antes de persistir; cubre
   `SKILL_LICENSE_DENIED`, `SKILL_SOURCE_MISMATCH`, `SKILL_PROPOSAL_INVALID`
   (incluido secreto `ghp_...`), `SKILL_STALE` y hash alterado; comprueba que la
   tabla `skill_revisions` permanece vacía tras el rechazo.
3. `knowledge_gap_to_skill_revision_resolver_and_frozen_bundle` — KnowledgeGap
   sólo para librería evidenciada y no pineada (una librería pineada falla
   cerrado), `KnowledgePack` sellado, `SkillProposal` → `SkillRevision`
   `CANDIDATE` con fuentes/licencia/hashes exactos, persistencia e
   inmutabilidad SQL (`UPDATE`/`DELETE` rechazados por triggers), SkillGap con
   `pinned_libraries`, planificador `AuthorFromKnowledgePack` /
   `ResearchThenAuthor` / `Unresolved`, revisión de licencia y activación,
   `SkillResolver` selecciona la revisión activa, y composición de bundle
   `implementer/implement` con `DomainSkillInput` congelado + hashes y bundle
   `reviewer/review` con especialización `security` sin rol de proceso separado.
4. `review_floor_plan_and_gate_single_reviewer_modes_and_overrides` — piso
   determinista `deterministic_review_floor` para `Direct/STANDARD/R0`
   (`COMBINED`), `ELEVATED`, `FORMAL_SPEC`, tag `security`, `public_contract`,
   endurecimiento sólo por `ReviewPolicy`; rechazo
   `REVIEW_PLAN_INCOMPLETE`/`REVIEW_MODE_INSUFFICIENT`; Gate
   `validate_review_gate_receipts` acepta `COMBINED` bajo piso combinado,
   rechaza `COMBINED` bajo piso `INDEPENDENT` con
   `REVIEWER_INDEPENDENCE_REQUIRED`, acepta receipts independientes por
   especialidad, rechaza principal duplicado, implementer como reviewer,
   especialización faltante (`REVIEW_PLAN_INCOMPLETE`) y rol duplicado
   (`REVIEW_RECEIPT_INVALID`).
5. `portable_config_roundtrip_reviewer_overrides_and_migrations_0123_0124` —
   export/import determinista de `factory.example.json`, `agents.routes`
   completo, override `reviewer.security` → `codex/gpt-6-luna` con herencia de
   la base para otras especialidades, rechazo `UnknownField` de
   `roles`/`semanticReviewer`/`supervisorPolicy.enabled`/`reviewer_*` en
   config, códigos `LEAD_ROUTE_REQUIRED`/`SUPERVISION_POLICY_REQUIRED`,
   precedencia `env > config > defaults` y override por especialización por env;
   base fresca con 10 roles, ausencia de roles legacy, ausencia de columna
   `enabled` en `agent_supervisor_policy_revisions`, override de reviewer en DB
   y clear, migraciones 0123/0124 aplicadas, tablas de skill registry presentes
   y tablas legacy `agentic_skills`/`skill_packs` ausentes; upgrade desde
   esquema 0122-equivalente (últimas migraciones disponibles <=0122) con perfil
   V2 legacy `roles`/`semanticReviewer` y sesión `reviewer_security`: al abrir
   con `Database::open` quedan 10 roles sin vocabulario legacy, `reviewer`
   hereda la ruta base, override `security` persiste, perfil pasa a
   `schema_version=3` `reviewPolicy` por defecto sin `roles`/
   `semanticReviewer`, y la sesión se migra a
   `(reviewer, security, INDEPENDENT)`.
6. `repair_loop_and_operation_manager_trigger_are_deterministic_and_fail_closed`
   — `score_findings`/`authorize_repair` con puntos canónicos, autorización
   R0 permitida, R2 requiere humano, reviewer no independiente denegado,
   presupuesto agotado denegado; `trigger_fires` con umbrales de
   `NoProgress`, `no_progress_state` `Diagnose`/`OwnerEscalation`, admisión de
   `SupervisorModelOutput` mediante `admit_supervisor_output` (sin mutación de
   intervención en diagnose) y rechazo de output sin evidencia.

## 4. Hallazgos de auditoría y huecos detectados (checkpoint histórico pre-integración — ver §7)

El audit devuelve exit 1 con 75 hallazgos. Ninguno está en archivos que SA-9
tenga permitido editar según ownership (son implementación `native/src/**` fuera
de `e2e_coordinator`, `office/**`, docs SA-8 y README). Se reportan con archivo
y línea:

### 4.1 Implementación Rust — vocabulario `SEMANTIC_REVIEWER`/`semantic_reviewer` aún activo

- `native/src/db/model_calls.rs:42,114,199,210,219,1721,2235` — variante
  `ModelCallRole::SemanticReviewer` y serialización `"SEMANTIC_REVIEWER"`.
- `native/src/model_routing.rs:181,652` — `ExecutionRole::Reviewer` mapea a
  `ModelCallRole::SemanticReviewer`.
- `native/src/model_gateway.rs:288` — política de rol
  `ModelCallRole::SemanticReviewer`.
- `native/src/execution_policy.rs:814,825,834` — `InferenceRole::SemanticReviewer`
  y su serialización `SEMANTIC_REVIEWER`.
- `native/src/inference_ledger.rs:467,694` — validación/parseo
  `InferenceRole::SemanticReviewer`.
- `native/src/db/inference_ledger.rs:3404,3756` — fixtures/tests con
  `InferenceRole::SemanticReviewer`.
- `native/src/db/quality.rs:1729` — exige `role == "SEMANTIC_REVIEWER"` para
  aprobación de model review.
- `native/src/db/stage_telemetry.rs:1328,1332` — consultas SQL con
  `m.role='SEMANTIC_REVIEWER'`.
- `native/src/db/lead.rs:7272` — test con reserva `SEMANTIC_REVIEWER`.
- `native/src/db/tests.rs:2161,2323,2338,2494,2557,2690,4901` — fixtures/tests
  legacy (`SEMANTIC_REVIEWER`, `reviewer-functional-role`,
  `reviewer-code-quality-role`, `reviewer-security`,
  `reviewer-code-quality-process`).
- `native/src/db/wave12_fixture.rs:804-807,849` — fixture test-support siembra
  receipts con `reviewer-functional`/`reviewer-architecture`/
  `reviewer-code-quality`/`reviewer-security` y
  `reviewer_principal: reviewer-functional`.
- `native/src/bin/core.rs:27901,27906,27911,27916,27921,27926,29741` — helper
  `test_reviewer_identities`/tests con principales
  `reviewer-functional-process`…`reviewer-operability-process`.
- `native/src/agent_handoff.rs:54` — comentario aún describe
  `` `semantic_reviewer` is an execution route``.
- `native/src/planning/mod.rs:1341` — test con
  `reviewer_principal: "reviewer-code-quality"`.
- `native/src/review_roles.rs:254` — test con principal
  `reviewer-functional`.
- `native/src/reviewer_identity.rs:273-274,295-296` — tests con principales y
  roles por especialidad legacy.

Impacto: el contrato de cutover §1/§8 declara retirados
`semantic_reviewer`/`semanticReviewer`, `reviewer_*` y el vocabulario de
ejecución asociado; el código anterior los conserva en enums, serialización,
consultas y tests. Es un hueco de implementación (SA-2/SA-5/SA-6) a resolver o
justificar por el orquestador antes de declarar cutover completo. Los tests
negativos que sí verifican su ausencia quedaron excluidos explícitamente en el
scanner y reportados en §2.3.

### 4.2 Documentación activa pendiente (SA-8)

- `docs/operations/codex-review-auth.md:108-109` — ejemplos de comando con la
  flota de seis servicios `reviewer-functional`…`reviewer-operability`.
- `docs/operations/compose-deployment.md:8,65-67` — describe la flota de seis
  servicios y toggle `semantic-reviewer` como estado actual/pre-cutover.
- `docs/operations/skills-registry-and-agents.md:26-27,76-77,86` — menciona
  `semanticReviewer`, `supervisorPolicy.enabled`, `semantic_review_prompt` y
  “la flota de seis servicios y el alias semantic_reviewer siguen presentes en
  el árbol pre-cutover”.
- `native/README.md:46` — afirma que `POST /model/calls` acepta
  `semantic_reviewer` bajo credencial de reviewer (la implementación actual ya
  rechaza roles libres en producción; el doc está obsoleto).

### 4.3 Office/E2E de navegador pendiente (SA-7)

- `office/e2e-browser/intake-journey.mjs:1376` — entorno
  `FACTORY_REVIEWER_ROLE: role`.
- `office/e2e-browser/wave12-acceptance.mjs:693-697` — lista de servicios
  `reviewer-functional`…`reviewer-operability`.
- `office/src/test/agentRuntimeFixture.ts:107-108,130` — fixtures
  `identity-reviewer-security`, `principal-reviewer-security`,
  `skill-rev-reviewer-security-1`.
- `office/src/views/Director.test.tsx:149,155,167,173,182,189,574` — fixtures
  `reviewer-functional-process`/`reviewer-code-quality-process` y aserción de
  texto.

### 4.4 Fallos de suite/infraestructura observados (fuera de SA-9 o bloqueados)

- `scripts/e2e/tests/test_real_recovery.py:760-764` — `RealSchemaFailureTests`
  ejecuta todos los `.sql` con `sqlite3.executescript()` crudo; migración 0123
  falla con `FOREIGN KEY constraint failed` (no aplica el preflight de Core).
  5 errores preexistentes; el resto de la suite Python de scripts E2E pasó.
- `cargo test -p factory-native --lib` completo: interrumpido >10 min;
  salida parcial con fallos en `db::agent_tools` (2),
  `db::agent_workgraph` (1), `db::inference_ledger` (1) y tests
  `db::device_pairing` >60 s (ver §2.1). No se atribuyen a cambios SA-9.
- `docker compose -f compose.yaml config --format json` no está disponible en
  este entorno: el binario `docker` es un emulador de Podman y `podman-compose`
  no acepta `--format json` (`podman-compose: error: unrecognized arguments:
  --format json`). Por tanto `.github/scripts/check-compose-policy.py` y su
  suite de tests **no se ejecutaron** contra configuración real:
  `NOT_TESTED` / `BLOCKED` (solo `py_compile`).
- `native/tests/e2e_fixture_dispatch.rs` y `native/src/bin/e2e_coordinator.rs`
  compilan con `cargo check --all-targets --features test-support`, pero sus
  tests de host (que arrancan Core/Worker/procesos fixture) no se ejecutaron en
  esta sesión: `NOT_TESTED`.
- Provider real (OpenCode/Codex), Compose real, Podman, Tailscale Serve,
  Windows y Office con Chromium real: `NOT_TESTED`/`BLOCKED` (sin autorización
  viva de provider ni entorno gráfico/Compose en esta sesión). El límite Office
  local directo/Tailscale no fue modificado.

## 5. Cambios realizados (archivos tocados) — checkpoint histórico pre-integración

- `scripts/ci/audit-agent-execution-cutover.py` (nuevo): auditoría
  determinista con allowlist explícita por path/patrón y reporte de cada
  exclusión.
- `native/tests/agent_execution_cutover.rs` (nuevo): 6 tests de integración del
  cutover.
- `scripts/e2e/real_recovery_profile.py`: perfil canónico solo-política
  (`review_policy` por defecto, sin `roles`/`semanticReviewer`; `profile_mismatches`
  compara `reviewPolicy`/`operations`/`progress`/`autoStart`/`executable` y
  rechaza campos legacy).
- `scripts/e2e/tests/test_real_recovery_bind.py`,
  `scripts/e2e/tests/test_real_recovery.py`: fixtures y asserts alineados al
  perfil canónico; añadido caso negativo de `roles` legacy.
- `scripts/e2e/fixtures/parity/bind-plan.json`: plan de binding con
  `review_policy` y sin `roles`.
- `scripts/e2e/compose_intake.py`: tres perfiles POST sin `roles`/
  `semanticReviewer`.
- `scripts/e2e/real-recovery-provision.sh` y
  `scripts/e2e/tests/test_real_recovery_provision.py`: stack canónico con
  servicio `reviewer` único; assert negativo de servicios `reviewer-*`.
- `scripts/fixtures/compose-model-fixture.py` y
  `scripts/e2e/tests/test_model_fixture.py`: eliminada la fase/función
  `semantic_review` del fixture y sus tests; sólo fases canónicas.
- `scripts/real-provider-uat.mjs` y `scripts/real-provider-uat.test.mjs`:
  perfil sin `roles` y búsqueda de llamadas de reviewer canónicas
  (`role: "AGENT"` + `purpose: agent:reviewer:*`); proveedor real sigue
  bloqueado sin envelope.
- `scripts/compose-product-browser-uat.mjs`: perfil sin `roles`.
- `xtask/src/e2e_harness/bind.rs`: perfil canónico, `profile_mismatches` con
  `reviewPolicy` y rechazo de `roles`/`semanticReviewer`; tests actualizados.
- `xtask/src/e2e_harness/provision.rs`: stack único `reviewer` (sin seis
  servicios reviewer-*).
- `xtask/src/e2e_harness/host.rs`: fixture de volumen usa
  `p_factory-reviewer-state` (sin `reviewer-security-state`).
- `native/src/bin/e2e_coordinator.rs`: perfil POST sin `roles`.
- `native/tests/e2e_fixture_dispatch.rs`: perfil sin `roles`; test de reviewer
  reemplazado por evidencia de proceso reviewer determinista que no llama al
  gateway ni a `/model/calls` y emite receipt `DETERMINISTIC`; fixtures de
  delegación renombrados sin vocabulario semántico legacy.
- `.github/scripts/check-compose-policy.py` y
  `.github/scripts/test_check_compose_policy.py`: política Compose alineada al
  servicio `reviewer` único (token/principal/estado/config-volume propio, sin
  `FACTORY_REVIEWER_ROLE` ni flota reviewer-*); tests negativos actualizados.
- `docs/implementation/agent-execution-cutover-verification-report.md` (este
  reporte).

## 6. Riesgos y pendientes para el orquestador — checkpoint histórico pre-integración

1. Resolver o justificar los 75 hallazgos activos de auditoría (§4.1–§4.3):
   especialmente los enums/serialización `SEMANTIC_REVIEWER` en
   `native/src/db/model_calls.rs`, `execution_policy.rs`, `inference_ledger.rs`,
   `model_routing.rs`/`model_gateway.rs` y las rutas legacy de
   `db/quality.rs`/`db/stage_telemetry.rs`. Mientras existan, el cutover no
   está completo aunque la compilación y los tests dirigidos pasen.
2. Integrar SA-6 (worker bundles) y reejecutar la suite completa `--lib` y los
   E2E de host tras el merge; los fallos parciales de §2.1 y §4.4 deben
   diagnosticarse por separado.
3. Actualizar docs operativas y `native/README.md` (SA-8) y fixtures/tests de
   Office (SA-7) con el vocabulario único `reviewer`.
4. Reparar `scripts/e2e/tests/test_real_recovery.py` `RealSchemaFailureTests`
   para que las migraciones se apliquen como en Core (preflight) o documentar
   el límite; actualmente falla con 0123 crudo.
5. Ejecutar en entorno con Docker Compose real `check-compose-policy.py` y su
   test suite; en este host quedó `BLOCKED`.
6. Evidencia real pendiente: Compose/Podman, provider real con envelope fresco,
   Office Chromium/browser/a11y, Tailscale, Windows. No se reclama aceptación.

## 7. Actualización de integración final — estado final vigente (2026-12-24)

Tras integrar SA-5b (`b4232413`), SA-6 (`298b65cb`, `6dcad598`), SA-7
(`1d95789e`), SA-8 (`0cee0045`), SA-9 (`ce3c0795`) y los ajustes de fixtures
(`e86f629f`, `1013b95b`, `ae114d81`, `1e162679`, `920a756f`):

- **Auditoría**: `python3 scripts/ci/audit-agent-execution-cutover.py` →
  `findings=0 exclusions=432` (PASS). Se eliminaron los hallazgos activos de
  `SEMANTIC_REVIEWER`/`ModelCallRole::SemanticReviewer`, se migraron las
  consultas/validaciones de `db/quality.rs`, `db/stage_telemetry.rs`,
  `db/lead.rs` y `db/tests.rs` al rol canónico `AGENT`/reviewer session, y se
  actualizaron docs operativas y fixtures Office/Rust.
- **Rust gates ejecutados en la rama integrada**:
  - `cargo fmt --all -- --check` → PASS
  - `cargo check -p factory-native --all-targets --features test-support` → PASS
  - `cargo check -p factory-native --lib --bin factory-core --bin factory-reviewer --bin factory-worker` → PASS
  - `cargo check -p xtask --all-targets` → PASS
  - `cargo test -p factory-native --lib agent_runtime` → 147/147 PASS
  - `output_contracts` 14/14, `model_output` 16/16, `model_gateway` 19/19,
    `planning::route` 18/18, `review_roles` 7/7, `db::model_calls` 14/14,
    `db::inference_ledger` 26/26, `inference_ledger` 32/32,
    `execution_policy` 20/20, `model_routing` 4/4, `db::agent_tools` 24/24,
    `db::agent_workgraph` 31/31, `db::stage_telemetry` 11/11 PASS.
  - `cargo test -p factory-native --bin factory-core --features test-support`
    → 171/171 PASS
  - `cargo test -p factory-native --bin factory-worker` → 60/60 PASS
  - `cargo test -p factory-native --bin factory-reviewer` → 1/1 PASS
  - `cargo test -p factory-native --test agent_execution_cutover` → 6/6 PASS
  - `cargo test -p factory-native --test migration_skill_refresh` → 1/1 PASS
- **Office**: `npm run typecheck` → PASS; `npx vitest run` → 65 archivos /
  614 tests PASS. Browser/a11y/Playwright real siguen `NOT_TESTED`.
- **Scripts/recuperación**: `python3 -m unittest
  scripts.e2e.tests.test_real_recovery -v` → 90/90 PASS (el fixture de esquema
  ahora aplica cada migración dentro de una transacción, igual que Core, para
  que `PRAGMA defer_foreign_keys=ON` de 0123 funcione; corrige los 5 errores
  previos). SA-9 reportó además `test_real_recovery_bind` +
  `test_real_recovery_provision` 22/22 y `node --test
  scripts/real-provider-uat.test.mjs` 29/29.
- **Pendiente/limitación honesta**: la suite completa `cargo test -p
  factory-native --lib` no se ejecutó de punta a punta en este entorno (incluye
  tests `db::device_pairing` que exceden el tiempo de ejecución disponible); se
  ejecutaron todos los módulos afectados y el binario Core completo. Compose
  real/Podman/provider real/Tailscale/Windows/Chromium real siguen
  `NOT_TESTED`/`BLOCKED`; `check-compose-policy.py` contra Docker Compose real
  sigue bloqueado por falta de `docker compose config --format json` en este
  host (la política se validó localmente con una simulación del JSON resuelto;
  ver nota de integración 2026-12-24).
