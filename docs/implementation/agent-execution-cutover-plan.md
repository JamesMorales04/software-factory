# Plan de ejecución — cutover de ejecución de agentes

**Estado:** EN_PROGRESO (Ola 0 completada; Ola 1 en ejecución).
**Contrato:** [agent-execution-cutover.md](../contracts/agent-execution-cutover.md).
**ADR:** [ADR-0051](../architecture/decisions/ADR-0051-agent-execution-cutover.md).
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
| SA-4 Skill Registry/KnowledgeGap/SkillGap/0124 | Ola 1 | INTEGRADO (`15d87337`, fixtures `93f11aef`) | `skill_registry` 8/8, `knowledge` 11/11, `planning::skills` 11/11, `planning::skill_refresh` 6/6, `db::agentic_knowledge` 5/5; `bin/core.rs` pendiente de SA-5 |
| SA-5 Agent Runtime/reviewer único/Core wiring | SA-1..SA-4 | INTEGRADO (`627b8bad`, `8857d226`, `2f1cc09b`, `e5e3fb31`) | `cargo check --lib --bin factory-core --bin factory-reviewer` PASS; SA-5 reportó `agent_runtime` 146/146, `review_calls`/review tests 171/171 en `factory-core` test-support y `factory-reviewer` 1/1; `migration_skill_refresh` actualizado en `1013b95b`; huecos abiertos: metadata ledger, `ReviewReceipt` sin mode/route/schema, `reviewPlan` fuera del schema visible de Planner, Gate legacy no conectado a `validate_review_gate_receipts` |
| SA-6 Worker cutover | SA-2, SA-5 | INTEGRADO (`298b65cb`, `6dcad598`) | En rama integrada: `cargo check --lib --bin factory-core --bin factory-worker --bin factory-reviewer` PASS y `cargo test --bin factory-worker` 60/60; reportado por SA-6: `worker_protocol` 6/6, `db::workers` 4/4; `db::agent_workgraph` 30/31 con fallo `REVIEW_PLAN_INCOMPLETE` que cierra SA-5b |
| SA-5b cierre contratos (receipt independiente, reviewPlan en schema, metadata ledger) | SA-5 | EN_EJECUCION (`/home/james/.cache/opencode/sf-sa5b`, `rework/sa-5b-contracts`) |
| SA-7 Office/UI/tipos/fixtures | SA-3, SA-5 | INTEGRADO (`1d95789e`) | `npm run typecheck` PASS en rama integrada; SA-7 reportó `lint:typed` PASS, `lint` PASS y `npx vitest run` 614/614 con `Home.test.tsx` flaky intermitente; browser/a11y/Playwright `NOT_TESTED`; pendientes DTO/endpoints de SA-5 |
| SA-8 Documentación/contratos | contrato Ola 0 | INTEGRADO (`0cee0045`) |

## Ola 3 — verificación

| Gate | Comando | Resultado |
|---|---|---|
| Rust format | `cargo fmt --all -- --check` | PENDIENTE |
| Rust checks | `cargo check -p factory-native --all-targets` | PENDIENTE |
| Rust tests | `cargo test -p factory-native --lib` y suites afectadas | PENDIENTE |
| Office typecheck | `npm run typecheck` (en `office/`) | PENDIENTE |
| Office tests | `npm run test` (en `office/`) | PENDIENTE |
| E2E/auditoría cutover | `SA-9` (`/home/james/.cache/opencode/sf-sa9`, `rework/sa-9-verification`) — EN_EJECUCION | PENDIENTE |
| Compose policy/scripts | `bash scripts/ci/quality-harness.sh` u equivalente aplicable | PENDIENTE |
| Auditoría legacy | búsqueda de `semantic_reviewer`, `semanticReviewer`, `reviewer_*`, `supervisorPolicy.enabled`, prompts hardcodeados | PENDIENTE |

## Riesgos y elementos fuera de alcance

- `SEC-01`/aislamiento extendido, master-key/encryption-at-rest y soporte real
  Windows/Nix/Podman quedan fuera salvo que una prueba existente bloquee.
- Provider real/Podman/Windows/Tailscale real quedan `NOT_TESTED`/`BLOCKED` si
  el entorno no está disponible; los evals usan provider fake como mínimo.
- Cualquier contradicción de contrato o seguridad se escala antes de elegir una
  interpretación permisiva.
