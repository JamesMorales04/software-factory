# Reporte de verificación — Refactor 2 (R2-5)

**Estado final vigente (2026-12-24, rama integrada `rework/agent-execution-cutover`):**
Refactor 2 (R2-1..R2-5 y R2-1b/R2-4b) está integrado y verificado de forma
determinista: `refactor_2_gate_quality` 7/7 PASS, `factory-core` 172/172 PASS,
Office `vitest` 66 archivos / 624 tests PASS, `audit-refactor-2.py
--quiet-exclusions` `findings=0` PASS y `audit-agent-execution-cutover.py
--quiet-exclusions` `findings=0` PASS. La suite completa `cargo test -p
factory-native --lib` y las pruebas reales Compose/Podman/provider/Office
Chromium/Tailscale/Windows siguen `NOT_TESTED`/`BLOCKED`. El detalle final
está en §8. **Las secciones 1–7 son el checkpoint histórico pre-integración**
(base `cc32bb75` en `rework/r2-5-verification`, sin R2-1..R2-4) y no describen
el estado actual.

**Fecha original del checkpoint:** 2026-12-23
**Rama/worktree del checkpoint:** `rework/r2-5-verification` en
`/home/james/.cache/opencode/sf-r2-5`
**Alcance del checkpoint:** auditoría determinista nueva, tests de integración
nuevos y evidencia ejecutada localmente. No es verificación independiente ni
aceptación del producto; los estados tempranos de "60 hallazgos" y "dos tests
`#[ignore]`" corresponden a la base anterior a la integración y quedan
superseded por §8.

## 1. Resumen ejecutivo (checkpoint histórico pre-integración — superado por §8)

> **Histórico:** este resumen describe la base `cc32bb75` antes de integrar
> R2-1..R2-4. El estado final vigente está en §8 y en la cabecera.

- Se creó `scripts/ci/audit-refactor-2.py`, que detecta:
  - `semantic_review_enabled` / `semanticReviewEnabled` activos;
  - `SemanticReviewer` / `SEMANTIC_REVIEWER` activos;
  - la ruta legacy no canónica `/quality/receipts`;
  - prompts libres de rol en `native/src/lead_model.rs`,
    `native/src/planning/prompts.rs` y `native/src/bin/core.rs`
    (`You are the bounded`, `system_prompt = format!`, `prompt: format!`,
    funciones builder `*_prompt(...) -> String`, constructores públicos en
    `planning/prompts.rs`);
  - edición de overrides de reviewer en Office con `<input>` / `<textarea>` /
    `contentEditable` en lugar de `<Select>`, y editores con controles de
    edición pero sin `<Select>`.
- El scanner tiene exclusiones explícitas y acotadas (13 reglas), reporta cada
  exclusión con path:línea/tipo/razón y permite ejecutarse antes y después de
  integrar R2.
- Se creó `scripts/ci/test_audit_refactor_2.py` (6 tests unitarios del scanner).
- Se creó `native/tests/refactor_2_gate_quality.rs` con 7 tests:
  - 5 pasan en la base;
  - 2 quedan `#[ignore]` (R2-1 y R2-2) con el motivo exacto y fallan hoy de
    forma esperada al ejecutarlos con `--ignored` (evidencia de que el contrato
    aún no está integrado).
- Se ejecutó `scripts/ci/audit-agent-execution-cutover.py` y pasa
  (`findings=0 exclusions=439`, exit 0): los artefactos nuevos no introducen
  falsos positivos en el audit de cutover.
- `cargo fmt --all -- --check` y
  `cargo check -p factory-native --all-targets --features test-support` pasan.
- La auditoría R2 devuelve exit 1 con **60 hallazgos activos** (34
  `semantic_review_toggle`, 12 `quality_receipts_legacy_route`, 7
  `free_role_prompt_builder`, 7 `free_role_prompt_literal`) y **109
  exclusiones** reportadas. Todos son de implementación/fixtures fuera del
  ownership de R2-5 o deuda que R2-1/R2-2 deben retirar al integrar.

## 2. Comandos ejecutados y resultados exactos (checkpoint histórico pre-integración)

Todos los comandos Rust se ejecutaron con:

```sh
cd /home/james/.cache/opencode/sf-r2-5
CARGO_TARGET_DIR=/home/james/.cache/opencode/sf-r2-5-target
TMPDIR=/home/james/.cache/opencode/sf-r2-5-tmp
```

### 2.1 Tests Rust

| Comando | Resultado exacto |
|---|---|
| `cargo test -p factory-native --test refactor_2_gate_quality` | `test result: ok. 5 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 6.08s` |
| `cargo test -p factory-native --test refactor_2_gate_quality -- --ignored` | `test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 5 filtered out; finished in 0.00s` — fallos esperados: `refactor_2_gate_quality.rs:900` `assertion failed: !runtime_settings.contains("semantic_review_enabled")` y `refactor_2_gate_quality.rs:936` `assertion failed: !lead_model.contains("You are the bounded")` |
| `cargo test -p factory-native --test agent_execution_cutover --test migration_skill_refresh` | `agent_execution_cutover`: `test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 8.09s`; `migration_skill_refresh`: `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.16s` |
| `cargo check -p factory-native --all-targets --features test-support` | `Finished dev profile [unoptimized + debuginfo] target(s) in 0.64s` (sin errores) |
| `cargo fmt --all -- --check` | exit 0 (sin salida) |

### 2.2 Python / auditorías

| Comando | Resultado exacto |
|---|---|
| `python3 -m py_compile scripts/ci/audit-refactor-2.py scripts/ci/test_audit_refactor_2.py` | exit 0 (`PY_COMPILE_OK`, sin salida adicional) |
| `python3 -m unittest scripts.ci.test_audit_refactor_2 -v` | `Ran 6 tests in 0.006s` / `OK` |
| `python3 scripts/ci/audit-refactor-2.py --quiet-exclusions` | `refactor-2 audit: root=/home/james/.cache/opencode/sf-r2-5 findings=60 exclusions=109` — exit **1** (`FAIL: 60 active Refactor 2 finding(s) remain`) |
| `python3 scripts/ci/audit-agent-execution-cutover.py --quiet-exclusions` | `agent-execution-cutover audit: root=/home/james/.cache/opencode/sf-r2-5 findings=0 exclusions=439` — exit **0** (`PASS: no active legacy execution-cutover findings`) |
| `node --check` / `bash -n` | `NOT_APPLICABLE`: esta entrega solo añade scripts Python y Rust; no se tocaron `.mjs`/`.js`/`.sh` |

## 3. Auditoría R2 (`scripts/ci/audit-refactor-2.py`) — checkpoint histórico pre-integración

### 3.1 Exclusiones explícitas (109 coincidencias, 13 reglas)

El comando completo imprime cada match excluido con path:línea, tipo y razón.
Resumen de reglas y conteos actuales:

| Conteo | Exclusión / razón |
|---:|---|
| 23 | `docs/evidence/**` — archivo histórico (procedencia; no vocabulario activo) |
| 42 | `docs/implementation/**` — plan/reportes (incluido este reporte) describen el toggle, ruta y prompts retirados |
| 3 | `docs/contracts/**` — contratos normativos definen el vocabulario retirado y su ausencia |
| 3 | `docs/architecture/decisions/**` — ADRs documentan el vocabulario superado y la decisión |
| 1 | `docs/product/**` — documentación de producto/paridad registra el vocabulario objetivo |
| 8 | `migrations/**` — SQL que añade/elimina/mapea columnas, roles y rutas legacy explícitamente |
| 3 | `.sqlx/**` — caché offline generada por sqlx; no ejecutable y se refresca con las queries |
| 4 | `scripts/ci/audit-refactor-2.py` — definiciones de patrones/reglas del propio scanner |
| 10 | `scripts/ci/test_audit_refactor_2.py` — fixtures del self-test con los patrones bajo prueba |
| 3 | `scripts/ci/audit-agent-execution-cutover.py` — patrones del scanner de cutover para el rol retirado (`legacy_reviewer_role_active`) |
| 1 | `native/src/agent_runtime/review_fleet.rs` línea que hace `assert!(serde_json::from_str::<ReviewerRole>("SEMANTIC_REVIEWER").is_err())` — test negativo que afirma que el enum rechaza el rol retirado |
| 7 | `native/tests/refactor_2_gate_quality.rs` — test nuevo que afirma ausencia/rechazo de símbolos, ruta y prompts retirados |
| 1 | `native/src/bin/core.rs` `.route("/quality/receipts", any(office_route_not_found))` — fallback 404 explícito que no sirve receipts |

No existen exclusiones silenciosas ni por directorio de código de producción
completo; cada exclusión se imprime con su path:línea.

### 3.2 Hallazgos activos actuales (60)

Salida real del comando (resumida por archivo:línea; el comando completo imprime
cada línea y su texto):

#### `semantic_review_toggle` (34)

- `native/src/bin/core.rs`: 3006, 3039, 32804, 40693
- `native/src/bin/e2e_coordinator.rs`: 951
- `native/src/db/runtime_settings.rs`: 8, 22, 29, 35, 44, 53
- `native/src/db/tests.rs`: 1376, 3142, 6039, 6044, 6049, 6055
- `office/e2e-browser/intake-journey.mjs`: 895
- `office/e2e-browser/office-home-fixture.mjs`: 350
- `office/e2e-browser/one-prompt-autonomy.mjs`: 447
- `office/src/coreApi.ts`: 3873, 3878
- `office/src/i18n/owned-views.es.test.tsx`: 80, 432
- `office/src/views/Runtime.test.tsx`: 92
- `office/src/views/Runtime.tsx`: 958, 961
- `office/src/views/Settings.test.tsx`: 96, 100
- `scripts/compose-product-browser-uat.mjs`: 333
- `scripts/e2e/compose_intake.py`: 712
- `scripts/real-provider-uat.mjs`: 1256, 1294
- `scripts/real-provider-uat.test.mjs`: 776

#### `quality_receipts_legacy_route` (12)

- `native/README.md`: 20
- `native/src/bin/core.rs`: 2120 (ruta POST activa), 29749, 29764, 29818, 29828, 31858, 31862, 47731, 47741, 47751
- `native/tests/e2e_dispatch_negative.rs`: 959

#### `free_role_prompt_builder` (7)

- `native/src/bin/core.rs`: 16676 (`stack_selection_system_prompt`), 17825, 20483, 22996 (`let system_prompt = format!`)
- `native/src/lead_model.rs`: 36 (`assessment_prompt`), 256 (`environment_review_prompt`), 348 (`license_evidence_review_prompt`)

#### `free_role_prompt_literal` (7)

- `native/src/bin/core.rs`: 16678, 17826, 20484, 22997 (`You are the bounded ...`)
- `native/src/lead_model.rs`: 137, 258, 397 (`You are the bounded ...`)

#### Overrides de reviewer (0 actualmente)

No hay hallazgos `reviewer_override_free_text_input` ni
`reviewer_override_missing_select` en la base: `ReviewerOverrides.tsx` es
actualmente solo lectura. Tras R2-3 el editor debe usar `<Select>` para
proveedor/modelo/thinking; el audit fallará si introduce `<input>`/`<textarea>`
o controles de edición sin `<Select>`.

### 3.3 Estado esperado tras integrar R2

- **R2-1:** deben desaparecer los 34 hallazgos `semantic_review_toggle` de
  `db/runtime_settings.rs`, `bin/core.rs`, `e2e_coordinator.rs`, `db/tests.rs` y
  los consumidores Office/scripts, y los 12 hallazgos de `/quality/receipts`
  (ruta POST/handler en `bin/core.rs`, test `e2e_dispatch_negative.rs`,
  `native/README.md`). El test `r2_1_...` (ignorado) debe activarse y pasar:
  `runtime_settings.rs` y `bin/core.rs` sin toggle, sin ruta/handler
  `quality_receipt`, y `db/quality.rs` usando
  `validate_review_gate_receipts` sin `SEMANTIC_REVIEWER`/`SemanticReviewer`.
- **R2-2:** deben desaparecer los 14 hallazgos `free_role_prompt_*` de
  `lead_model.rs` y `bin/core.rs`; `planning/prompts.rs` debe seguir sin
  constructores públicos. El test `r2_2_...` (ignorado) debe activarse y pasar.
- **R2-3:** `ReviewerOverrides.tsx` debe usar `<Select>` para
  proveedor/modelo/thinking y persistir `thinking`; el audit debe seguir en 0
  para esa categoría. Los 34 `semantic_review_toggle` de Office/e2e/scripts
  también deben limpiarse como parte de la integración R2 (R2-1 no posee
  `office/**` ni `scripts/e2e/**`; requiere coordinación del orquestador).
- **R2-4:** no está cubierto por patrones estáticos de este scanner (DTOs de
  runtime/paridad Office) más allá de que no reintroduzca el vocabulario
  retirado; la verificación de DTOs corresponde a sus tests/browser.
- **Nota `.sqlx`:** al cambiar la query de `factory_settings`, la caché offline
  `.sqlx/query-537b6b...json` y `.sqlx/query-e8edd5...json` debe refrescarse
  (hoy están excluidas explícitamente por ser caché generada; si no se
  refrescan, `SQLX_OFFLINE` podría quedar obsoleto).

## 4. Tests nuevos (`native/tests/refactor_2_gate_quality.rs`) — checkpoint histórico pre-integración

1. `canonical_gate_receipts_combined_independent_and_legacy_combinations_fail_closed`
   — **pasa**. Ejercita `validate_review_gate_receipts` con piso determinista
   `deterministic_review_floor` y `ReviewPolicy`: sin receipts
   (`REVIEW_RECEIPT_NOT_PERSISTED`), `CombinedReviewReceipt` admitido solo bajo
   piso `COMBINED`, rechazo de mezclar combinado + independientes
   (`REVIEW_RECEIPT_INVALID`), receipt combinado con modo incorrecto o
   especializaciones duplicadas rechazado por el contrato estricto
   (`REVIEW_RECEIPT_INVALID`), plan incompleto/extra
   (`REVIEW_PLAN_INCOMPLETE`), auto-review combinado e independiente
   (`REVIEWER_INDEPENDENCE_REQUIRED`), receipts independientes aceptados bajo
   piso combinado (`Independent, true`), receipt con modo incorrecto
   (`REVIEW_RECEIPT_INVALID`), receipt id duplicado y especialización no
   requerida (`REVIEW_RECEIPT_INVALID`), piso endurecido por `ReviewPolicy`
   que rechaza combinado (`REVIEWER_INDEPENDENCE_REQUIRED`), sesión duplicada
   (`REVIEWER_INDEPENDENCE_REQUIRED`) y `ReviewPolicy::harden_with` monotónico.
2. `quality_gate_receipt_types_reject_legacy_fields`
   — **pasa**. `ReviewReceipt`, `CombinedReviewReceipt` y
   `quality::ReviewerReceipt` rechazan campos legacy/desconocidos
   (`semanticReviewer`, `mechanism`, `modelReservationId`, `approval`,
   `unexpected`) por `deny_unknown_fields`; constantes de schema de review
   combinado coinciden con el contrato registrado.
3. `portable_config_thinking_roundtrip_and_reviewer_overrides`
   — **pasa**. `factory.example.json` tiene `thinking` explícito en las 9 rutas
   de rol y en `reviewer` (base `medium`), override `reviewer.security`
   (`codex`/`gpt-6-luna`/`high`) y herencia `medium` para las otras cinco
   especializaciones; export canónico contiene `thinking`; roundtrip
   byte-a-byte; rechazo de `thinking` ausente o inválido en ruta base y en
   override.
4. `migration_0125_fresh_and_upgrade_preserve_reviewer_override_thinking`
   — **pasa**. Base fresca: migraciones 0123/0124/0125 aplicadas, columna
   `thinking` `NOT NULL` con default `DEFAULT` y CHECK que rechaza `EXTREME`,
   overrides `Security=High` y `Functional=Low` persisten tras reabrir, clear y
   reapertura; upgrade desde esquema 0124 con override existente: 0125 se
   aplica y la fila conserva proveedor/modelo con `thinking=DEFAULT`.
5. `intake_and_planning_actions_compose_frozen_bundles_without_free_prompt_constructors`
   — **pasa**. Las 10 acciones de intake/planning (`triage/assess`,
   `planner/work-graph`, `planner/plan-consistency`,
   `planner/stack-architecture`, `planner/environment-review`,
   `spec_manager/specify`, `explorer/explore`, `librarian/research`,
   `librarian/skill-author`, `librarian/source-license-review`) tienen
   `ActionSpec` y contrato, componen bundle congelado con
   `compose_bundle`/`verify_frozen`, schema/hash exactos, sin
   `You are the bounded`; `planning/prompts.rs` sigue sin constructor libre
   público ni `format!`.
6. `r2_1_removes_semantic_toggle_legacy_route_and_gate_uses_canonical_validation`
   — **ignorado**, motivo: `pending R2-1 integration: semantic_review_enabled and
   /quality/receipts legacy route still exist`. Verifica ausencia de toggle en
   `db/runtime_settings.rs`/`bin/core.rs`, ausencia de `POST quality_receipt` y
   handler, ausencia de `SEMANTIC_REVIEWER`/`SemanticReviewer` en
   `db/quality.rs` y presencia de `validate_review_gate_receipts` en el Gate.
7. `r2_2_lead_model_core_and_planning_prompts_have_no_free_role_prompts`
   — **ignorado**, motivo: `pending R2-2 integration: lead_model.rs and
   bin/core.rs still build free role prompts`. Verifica ausencia de
   `You are the bounded`, `system_prompt = format!`, `system_prompt: format!`,
   `prompt: format!` y builders `assessment_prompt`/
   `environment_review_prompt`/`license_evidence_review_prompt`/
   `stack_selection_system_prompt`; `planning/prompts.rs` sin constructores.

## 5. Hallazgos de implementación / observaciones para el orquestador — checkpoint histórico pre-integración

No se editó implementación de producción (`native/src/**`, `office/**`,
`scripts/e2e/**`, docs existentes). Observaciones con archivo/línea exacta:

1. **`validate_review_gate_receipts` ignora las especializaciones del piso**
   (`native/src/agent_runtime/review_fleet.rs:2470-2480`, `2511`, `2554`):
   recibe `floor: &ReviewPolicy` pero solo usa `floor.minimum_mode ==
   Independent`; no verifica que `required.required` cubra
   `floor.required_specializations`. Si R2-1 lo conecta como única validación
   del Gate y el llamador pasa un `ReviewerPlan` más débil que el piso, las
   especializaciones obligatorias del piso podrían omitirse. R2-1 debe
   endurecer/validar el plan contra `floor` o garantizar el chequeo en el
   llamador.
2. **Códigos de error de receipts combinados**: el contrato estricto
   `combined-review` (`native/src/output_contracts.rs:1384-1396`) rechaza modo
   incorrecto y especializaciones duplicadas antes de que
   `validate_review_gate_receipts` alcance sus ramas explícitas
   `REVIEW_MODE_INSUFFICIENT` (`review_fleet.rs:2505-2510`) y
   `REVIEW_PLAN_INCOMPLETE` (`review_fleet.rs:2517-2523`), devolviendo
   `REVIEW_RECEIPT_INVALID`. Similarmente `ReviewReceipt::validate()`
   (`review_fleet.rs:335-355`) hace inalcanzable el chequeo posterior de modo
   (`review_fleet.rs:2543-2547`). No bloquea, pero conviene alinear expectativas
   de códigos/tests.
3. **`native/tests/e2e_dispatch_negative.rs:959`** sigue enviando `POST
   /quality/receipts`; queda fuera del ownership de R2-5 y debe actualizarse al
   retirar la ruta en R2-1/integración.
4. **`native/README.md:20`** documenta `POST /quality/receipts`; doc existente
   no editable por R2-5, requiere follow-up documental.
5. **Office/e2e/scripts** aún envían `semanticReviewEnabled` (`office/src/coreApi.ts:3873,3878`,
   `office/src/views/Runtime.tsx:958,961`, tests/fixtures y
   `scripts/e2e/compose_intake.py:712`, `scripts/real-provider-uat.mjs:1256,1294`,
   `scripts/compose-product-browser-uat.mjs:333`); coordinación requerida entre
   R2-1 y los paquetes/integración que poseen esos archivos.
6. **Tests legacy de `db/tests.rs`** (`1376`, `3142`, `6039`, `6044`, `6049`,
   `6055`) siguen ejerciendo `semantic_review_enabled`; R2-1 debe retirarlos o
   reemplazarlos por tests negativos acotados.

## 6. `NOT_TESTED` / `BLOCKED` (checkpoint histórico — ver §8 para el estado final)

> **Histórico:** las limitaciones de R2-1..R2-4 no integrados y los dos tests
> `#[ignore]` quedaron resueltos al integrar; ver §8.

- **R2-1..R2-4 no integrados:** no se pudo ejecutar la auditoría R2 ni los
  tests `r2_1`/`r2_2` contra ramas integradas; en la base estos dos tests
  fallan al forzar `--ignored` como se documenta en §2.1. `BLOCKED` hasta
  integrar.
- **Suite completa `cargo test -p factory-native --lib`:** `NOT_TESTED` en esta
  entrega (fuera de alcance/timeout; no se lanzó).
- **Compose/Podman real, provider real, Office Chromium/Playwright/browser/a11y,
  Tailscale, Windows:** `NOT_TESTED` (sin autorización viva ni entorno
  Compose/gráfico en esta sesión).
- **R2-4 DTOs de runtime/paridad Office:** `NOT_TESTED` aquí (su verificación
  requiere los cambios y tests de R2-4/browser).
- `npm`/Office no ejecutado: `NOT_APPLICABLE` para esta entrega (no se tocó
  `office/**`).
- `node --check`/`bash -n`: `NOT_APPLICABLE` (solo scripts Python/Rust nuevos).

## 7. Archivos nuevos de esta entrega — checkpoint histórico pre-integración

- `scripts/ci/audit-refactor-2.py`
- `scripts/ci/test_audit_refactor_2.py`
- `native/tests/refactor_2_gate_quality.rs`
- `docs/implementation/refactor-2-verification-report.md` (este reporte)

No se modificaron archivos existentes de implementación, Office, scripts E2E
existentes ni documentación existente.

## 8. Actualización de integración final R2 — estado final vigente (2026-12-24)

Tras integrar R2-1 (`65dd4b00`), R2-2 (`f5831f92`), R2-3 (`47b05574`), R2-4
(`5bf848dd`), R2-5 (`537338e7`), R2-4b (`317b6752`) y R2-1b (`0e7db04e`):

- **Hallazgos §5 resueltos**: `validate_review_gate_receipts` valida las
  especializaciones del piso; R2-1 retiró `semantic_review_enabled` y
  `/quality/receipts` (reemplazado por `/quality/deterministic-receipts`);
  `bin/core.rs` usa bundles canónicos para stack/planner/spec/triage; los 3
  scripts/Office/e2e-browser sin `semanticReviewEnabled`; los tests legacy de
  `db/tests.rs` fueron migrados/retirados; `lead_model.rs` ya no contiene
  constructores libres. `native/tests/e2e_dispatch_negative.rs` usa la ruta
  determinista; `native/README.md` quedó actualizado por R2-1.
- **Verificación final en rama integrada**:
  - `cargo fmt --all -- --check` → PASS
  - `cargo check -p factory-native --all-targets --features test-support` → PASS
  - `cargo test -p factory-native --test refactor_2_gate_quality` → **7/7 PASS**
  - `cargo test -p factory-native --bin factory-core --features test-support`
    → **172/172 PASS** (R2-1b)
  - `cargo test -p factory-native --lib --features test-support agent_roles`
    → 35/35; `lead_model` 14/14; `planning` 205/205; `db::lead` 54/54 (R2-1b)
  - Office: `npm run typecheck` PASS; `npx vitest run` → **66 archivos / 624
    tests PASS**
  - `python3 scripts/ci/audit-refactor-2.py --quiet-exclusions` → **findings=0
    PASS**
  - `python3 scripts/ci/audit-agent-execution-cutover.py --quiet-exclusions`
    → **findings=0 PASS**
- **Pendiente/limitación honesta**: suite completa `cargo test -p
  factory-native --lib` y pruebas reales Compose/Podman/provider/Office
  Chromium/Tailscale/Windows siguen `NOT_TESTED`/`BLOCKED` en este entorno.
  El botón de refresh/supersession de Skills se retira de Office porque no
  existe endpoint para crear una revisión sucesora concreta; refresh/supersession
  queda `PENDIENTE` explícito.
