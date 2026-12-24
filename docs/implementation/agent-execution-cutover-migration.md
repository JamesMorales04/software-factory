# Migración del cutover de ejecución de agentes (0123–0128)

**Estado:** implementado en `rework/agent-execution-cutover` — 2026-12-24.
Migraciones `0123`–`0128` aplicadas sobre la baseline pre-cutover `0114`
(no existen archivos `0115`–`0122` en este árbol), con tests deterministas de
schema fresh/upgrade y verificación registrada en el
[reporte de verificación del cutover](agent-execution-cutover-verification-report.md)
y el [reporte de Refactor 2](refactor-2-verification-report.md). La ejecución
real Compose/Podman, navegador/Playwright y la aceptación independiente siguen
`NOT_TESTED`/`BLOCKED`; este documento no claim aceptación.
Autoridad: [ADR-0052](../architecture/decisions/ADR-0052-agent-execution-cutover.md)
y [agent execution cutover contract](../contracts/agent-execution-cutover.md).
Ver también [prompts, skills y outputs](../contracts/agent-prompts-skills-outputs.md)
y la [guía de operador de Skills/agentes](../operations/skills-registry-and-agents.md).

No se permite compatibility shim, alias, dual-read reader ni decoder legacy. Las
filas existentes se migran una sola vez a las entidades canónicas con
procedencia auditable; las filas históricas no se decodifican en silencio con el
schema nuevo.

## 1. Migración 0123 — topología canónica, rutas, perfiles y metadata

Ownership de implementación: SA-3 (`migrations/0123_*`,
`native/src/agent_roles.rs`, `db/agent_roles.rs`, `execution_profile.rs`,
`db/execution_profiles.rs`, `portable_config.rs`, `db/portable_config.rs`,
`factory.example.json`, probes de capability y tests de migración/config).

Alcance:

1. **Diez role definitions canónicas** con acciones, autoridad, tool pack y
   output schema code-owned:
   `lead`, `triage`, `planner`, `spec_manager`, `explorer`, `librarian`,
   `implementer`, `repairer`, `reviewer`, `operation_manager`.
2. **Eliminar roles legacy** de filas activas y vocabulario: `semantic_reviewer`,
   `semanticReviewer`, `reviewer_functional`, `reviewer_architecture`,
   `reviewer_code_quality`, `reviewer_security`, `reviewer_testing`,
   `reviewer_operability` y el agente `supervisor`. Seed/rename
   `operation_manager` (sin tocar el nombre del proceso `factory-supervisor`).
3. **Supervisión siempre activa:** eliminar la columna y la lógica `enabled` de
   la política de supervisión en Rust, SQL, JSON, TypeScript y UI; no existe
   `supervisorPolicy.enabled`. Migrar `enabled=false` existentes a política
   activa con la misma configuración de triggers/límites y auditoría de la
   normalización.
4. **Rutas canónicas:** `agents.routes` es la única fuente de rutas. Almacenar
   rutas canónicas y overrides opcionales por especialización de reviewer
   (`functional`, `architecture`, `code_quality`, `security`, `testing`,
   `operability`). `lead` y `operation_manager` son rutas obligatorias; una ruta
   requerida ausente/deshabilitada falla cerrado con `ROLE_ROUTE_MISSING`,
   `ROLE_ROUTE_DISABLED` o `ROLE_CAPABILITY_UNVERIFIED`; nunca se reutiliza en
   silencio la ruta de otro rol.
5. **Execution profiles solo-política:** conservar únicamente `name`,
   `description`, `category`, `operations`, `progress`, `autoStart` y
   `reviewPolicy`; eliminar `roles` y `semanticReviewer`. Las preferencias de
   modelo/ruta viven solo en `agents.routes`.
6. **Metadata de sesión/verdict/usage/ledger:** añadir columnas para
   role-definition revision, route revision, prompt-bundle revision/hash,
   skill revision/hash list, output schema id/hash y reviewer
   mode/specialization. Las filas existentes conservan identidad y valores
   migrados explícitamente; no se inventan hashes de bundles/schemas.
7. **Backfill y preservación:** las filas existentes se transforman con
   procedencia registrada. Si una ruta concreta no puede sustanciarse con la
   configuración actual, el rol queda sin ruta ejecutable y falla cerrado; la
   migración no inventa modelos ni defaults ocultos.

## 2. Migración 0124 — Skill Registry inmutable

Ownership de implementación: SA-4 (`native/src/skill_registry.rs`,
`native/src/knowledge.rs`, `native/src/planning/skills*.rs`,
`db/agentic_knowledge.rs`, `migrations/0124_*` y tests de skills).

Alcance:

- Modelo de revisiones inmutables/append-only: `revisionId`, `skillId`,
  `status` (`CANDIDATE`, `ACTIVE`, `REVOKED`, `EXPIRED`), `scope` (`RUN`,
  `PROJECT`, `GLOBAL`), content, `contentSha256`, `sourceRefs`, `provenance`,
  `license`, `compatibility`, `reviewAfter`, `createdAt`,
  `supersedesRevisionId`.
- `skill_uses` ligados a la revisión exacta; `knowledge_gaps`, `skill_gaps` y
  `skill_policy_revisions` (bounds/secciones versionadas).
- Migrar `agentic_skills` y los `skill_packs` de planning a revisiones
  iniciales de `CANDIDATE`/`ACTIVE` según estado real, registrando procedencia y
  hash canónico; nunca inventar licencia/freshness faltantes (quedan `UNKNOWN`
  y bloquean la resolución hasta revisión).
- Un refresh crea una nueva revisión con `supersedesRevisionId`; las revisiones
  viejas y los pins de sesiones activas no se mutan. El estado del registry
  (`SkillGap`) exige revisión `ACTIVE`, compatible, fresca, licenciada, no
  revocada y dentro de scope. Una dependencia fijada en lockfile no elimina el
  SkillGap.
- `factory.skill_proposal.v1` es estricto (`deny_unknown_fields`) y no incluye
  tools, authority, `scopeGrant`, commands, budget, merge ni approve; propuestas
  inválidas fallan con `SKILL_PROPOSAL_INVALID`, `SKILL_SOURCE_MISMATCH` o
  `SKILL_LICENSE_DENIED` sin persistir revisión activa.

## 3. Configuración portable y `factory.example.json`

Forma canónica en `factory.example.json` (contrato de cutover §2):

```json
{
  "agents": {
    "routes": {
      "lead": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "triage": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "planner": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "spec_manager": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "explorer": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "librarian": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "implementer": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "repairer": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "reviewer": {
        "provider": "opencode-go",
        "model": "deepseek-v4.1-flash",
        "thinking": "medium",
        "specializationOverrides": {
          "security": { "provider": "codex", "model": "gpt-6-luna", "thinking": "high" }
        }
      },
      "operation_manager": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" }
    }
  },
  "executionProfiles": []
}
```

- Precedencia: `env > config > defaults`; los overrides de entorno aceptan
  `provider/model` o `provider/model/thinking`.
- Cada ruta portable incluye `provider`, `model` y `thinking` (`default`, `low`,
  `medium`, `high`); la migración 0125 añade `thinking` a los overrides de
  reviewer.
- Las capabilities salen de hechos configurados de provider/model y probes
  reales, nunca de un seed estático.
- Export/import portable round-trips la forma canónica y nunca importa estado de
  trabajo ni skills dinámicas.
- Un override de especialización ausente hereda la ruta base `reviewer`.

## 4. Pruebas de upgrade y estado de verificación

Implementadas y verificadas de forma determinista en `rework/agent-execution-cutover`:

- Partir de la baseline pre-cutover `0114` (equivalente 0122 en este árbol, que
  no contiene migraciones `0115`–`0122`) y ejecutar la ruta fresh y la de
  upgrade `0123`–`0128`.
- Afirmar que no sobrevive ningún rol legacy activo y que ninguna fila existente
  se pierde en silencio; comprobar provenance/auditoría.
- Probar que `agents.routes` round-trip portable conserva las diez rutas y los
  overrides, y que un perfil con `roles`/`semanticReviewer` es rechazado.
- Probar fail-closed de ruta faltante/deshabilitada/capability no verificada y
  ausencia total de `supervisorPolicy.enabled` en DB/JSON/TS/UI.
- Probar 0124/0127: revisiones inmutables, `supersedesRevisionId`, usos ligados
  a revisión exacta con dedupe, stale/revoked/expired generan `SkillGap`,
  propuesta inválida no persiste activo, pins de sesión no cambian y la cola de
  refresh transiciona `QUEUED`/`CLAIMED`/`DONE`/`FAILED`.
- Probar 0125: `thinking` en overrides de reviewer con default y CHECK;
  0126: remapeo de ledger y vínculo `gate_decision_role_verdicts`; 0128:
  integridad de DB/planning y ausencia de `factory_settings`.

La evidencia de comandos registrada está en los reportes de verificación
enlazados arriba. Lo que sigue `NOT_TESTED`/`BLOCKED` es la ejecución real
Compose/Podman, navegador/Playwright y aceptación independiente; no se afirma
aceptación de producto.

## 5. Fuera de alcance

Sin cambios: Office local directo y el boundary de Tailscale Serve privado
(origin/socket). Quedan fuera de alcance: `SEC-01`/aislamiento extendido,
encryption-at-rest/master-key, y soporte Windows/Nix/Podman adicional. No se
añade shim ni ruta dual para conservar comportamiento legacy.
