# Plan de ejecución — cutover de ejecución de agentes

**Estado:** CUTOVER IMPLEMENTADO E INTEGRADO — verificación determinista registrada; acceptance real/Compose/browser permanece `NOT_TESTED`/`BLOCKED`.
**Contrato:** [agent-execution-cutover.md](../contracts/agent-execution-cutover.md).
**ADR:** [ADR-0052](../architecture/decisions/ADR-0052-agent-execution-cutover.md).
**Base:** `main` (`39e969eb`) + rama de integración
`rework/agent-execution-cutover`.

## Regla de integración

- Cada paquete trabaja en un worktree/rama con ownership disjunto.
- `native/src/bin/core.rs` se toca en una sola ola y por un solo package
  (SA-5) para evitar conflictos.
- Ningún paquete declara `PASS` sin comando ejecutado y salida registrada.
- No se añaden shims, alias, dual-read ni decoders de versión anterior.
- Las pruebas flaky de Office (`Settings.test.tsx`/`Home.test.tsx`) se
  estabilizan aparte salvo que bloqueen esta suite.

## Ola 0 — contrato y ownership

- [x] Lectura de contratos/código actuales (`agent-roles.md`,
  `agent_roles.rs`, `execution_profile.rs`, `agent_runtime/**`,
  `model_gateway.rs`, `model_output.rs`, `review_roles.rs`,
  `review_fleet.rs`, `worker.rs`, `reviewer.rs`, `knowledge.rs`,
  `planning/skills.rs`, `db/agentic_knowledge.rs`, Compose/deploy).
- [x] ADR-0051 y contrato de cutover.
- [x] Mapa de ownership y creación de worktrees SA-1/SA-2/SA-3.
- [x] Módulos base declarados en `native/src/lib.rs` por el orquestador:
  `agent_assets`, `output_contracts`, `portable_config`, `skill_registry`.

## Ola 1 — paralelo (sin `bin/core.rs`)

| Package | Rama/worktree | Estado | Evidencia |
|---|---|---|---|
| SA-1 prompts/skills code-owned | `rework/sa-1-prompts` / `/tmp/opencode/sf-sa1` | INTEGRADO (`c012d02d`) | `cargo test -p factory-native --lib agent_assets` → `15 passed; 0 failed` |
| SA-2 output contracts/gateway | `rework/sa-2-outputs` / `/tmp/opencode/sf-sa2` | INTEGRADO (`267dec97`) | `output_contracts` 12/12, `model_gateway` 19/19, `model_output` 19/19 |
| SA-3 topología/DB/config portable/0123 | `rework/sa-3-topology` / `/tmp/opencode/sf-sa3` | INTEGRADO (`8f3d637a`) | `agent_roles` 35/35, `execution_profile` 12/12, `portable_config` 8/8, `db::agent_roles` 15/15, `db::execution_profiles` 5/5; `bin/core.rs` pendiente de SA-5 |

## Ola 2 — integración secuencial

| Package | Depende de | Estado |
|---|---|---|
| SA-4 Skill Registry/KnowledgeGap/SkillGap/0124 | Ola 1 | INTEGRADO (`15d87337`, fixtures `93f11aef`) | `skill_registry` 8/8, `knowledge` 11/11, `planning::skills` 11/11, `planning::skill_refresh` 6/6, `db::agentic_knowledge` 5/5 |
| SA-5 Agent Runtime/reviewer único/Core wiring | SA-1..SA-4 | INTEGRADO (`627b8bad`, `8857d226`, `2f1cc09b`, `e5e3fb31`) | `agent_runtime` 147/147, `factory-core --features test-support` 171/171, `factory-reviewer` 1/1; huecos cerrados por SA-5b |
| SA-6 Worker cutover | SA-2, SA-5 | INTEGRADO (`298b65cb`, `6dcad598`) | `cargo check --lib --bin factory-core --bin factory-worker --bin factory-reviewer` PASS; `factory-worker` 60/60; `worker_protocol` 6/6; `db::workers` 4/4 |
| SA-5b cierre contratos (receipt independiente, reviewPlan en schema, metadata ledger) | SA-5 | INTEGRADO (`b4232413`) | `output_contracts` 14/14, `model_output` 16/16, `model_gateway` 19/19, `planning::route` 18/18, `db::model_calls` 14/14, `db::inference_ledger` 26/26, `inference_ledger` 32/32, `execution_policy` 20/20, `model_routing` 4/4 |
| SA-7 Office/UI/tipos/fixtures | SA-3, SA-5 | INTEGRADO (`1d95789e`, fixtures activos `e86f629f`) | `npm run typecheck` PASS; `npx vitest run` 65 archivos / 614 tests PASS en la rama integrada; browser/a11y/Playwright `NOT_TESTED` |
| SA-8 Documentación/contratos | contrato Ola 0 | INTEGRADO (`0cee0045`, activo ajustado en `e86f629f`) |
| SA-9 E2E/auditoría/verificación | SA-1..SA-8 | INTEGRADO (`ce3c0795`) | `agent_execution_cutover` 6/6, `migration_skill_refresh` 1/1, `--all-targets --features test-support` PASS, `xtask --all-targets` PASS; detalle en el reporte de verificación |

## Ola 3 — verificación

| Gate | Comando | Resultado |
|---|---|---|
| Rust format | `cargo fmt --all -- --check` | PASS (`920a756f`) |
| Rust checks | `cargo check -p factory-native --all-targets --features test-support` | PASS |
| Rust checks | `cargo check -p factory-native --lib --bin factory-core --bin factory-reviewer --bin factory-worker` | PASS |
| Rust lib tests | módulos del cutover y afectados (`agent_assets` 15, `output_contracts` 14, `model_output` 16, `model_gateway` 19, `agent_roles` 35, `execution_profile` 12, `portable_config` 8, `skill_registry` 8, `knowledge` 11, `planning::skills` 11, `planning::skill_refresh` 6, `planning::route` 18, `agent_runtime` 147, `review_roles` 7, `agent_handoff` 17, `db::agent_roles` 15, `db::execution_profiles` 5, `db::agentic_knowledge` 5, `db::agent_tools` 24, `db::agent_workgraph` 31, `db::inference_ledger` 26, `db::model_calls` 14, `db::stage_telemetry` 11, `db::lead` relevantes, `execution_policy` 20, `model_routing` 4) | PASS |
| Rust lib suite completa | `cargo test -p factory-native --lib` | `NOT_TESTED` completo (la suite incluye `db::device_pairing` que excede el tiempo del entorno; se ejecutaron todos los módulos afectados y el binario Core completo) |
| Core tests | `cargo test -p factory-native --bin factory-core --features test-support` | 171/171 PASS |
| Worker/Reviewer tests | `cargo test -p factory-native --bin factory-worker`; `--bin factory-reviewer` | 60/60 y 1/1 PASS |
| Integración/E2E | `cargo test -p factory-native --test agent_execution_cutover`; `--test migration_skill_refresh` | 6/6 y 1/1 PASS |
| Office typecheck | `npm run typecheck` (en `office/`) | PASS |
| Office tests | `npx vitest run` (en `office/`) | 65 archivos / 614 tests PASS |
| xtask | `cargo check -p xtask --all-targets`; `cargo test -p xtask` (SA-9) | check PASS; tests 73+2 PASS |
| Auditoría legacy | `python3 scripts/ci/audit-agent-execution-cutover.py` | PASS: `findings=0 exclusions=432` |
| Scripts/recuperación | `python3 -m unittest scripts.e2e.tests.test_real_recovery -v`; `python3 -m unittest scripts.e2e.tests.test_real_recovery_bind scripts.e2e.tests.test_real_recovery_provision` (SA-9); `node --test scripts/real-provider-uat.test.mjs` (SA-9) | 90/90 PASS; 22/22 PASS; 29/29 PASS |
| Compose policy/scripts | `check-compose-policy.py` contra Compose real | `BLOCKED`: `docker compose config --format json` no disponible con Podman de este entorno; tests unitarios de la política ejecutados por SA-9 |
| Browser/a11y/real | Playwright/Chromium real, Compose/Podman real, provider real, Tailscale, Windows | `NOT_TESTED`/`BLOCKED` |

## Riesgos y elementos fuera de alcance

- `SEC-01`/aislamiento extendido, master-key/encryption-at-rest y soporte real
  Windows/Nix/Podman quedan fuera salvo que una prueba existente bloquee.
- Provider real/Podman/Windows/Tailscale real quedan `NOT_TESTED`/`BLOCKED` si
  el entorno no está disponible; los evals usan provider fake como mínimo.
- Cualquier contradicción de contrato o seguridad se escala antes de elegir una
  interpretación permisiva.
