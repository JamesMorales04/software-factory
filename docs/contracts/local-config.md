# Local portable configuration (`factory.local.json`)

**Status:** implemented schema `schemaVersion: 1` (W7). **Owner:** Core.
**Related:** [ADR-0051](../architecture/decisions/ADR-0051-core-configurable-kernel.md),
[ADR-0027](../architecture/decisions/ADR-0027-optional-tailscale-access.md).

## Purpose

`factory.local.json` is a portable, local-only file containing every durable
configuration value and secret needed to rebuild a single-owner Factory
installation after a volume wipe or machine change. It is **not** a backup of
work state (Campaigns, Runs, Attempts, workspaces, candidates, receipts, audit,
events, provider sessions or other ephemeral/derived state).

- Real file locations: repository-root `factory.local.json` or
  `~/.config/factory/factory.local.json`; an explicit absolute
  `FACTORY_CONFIG_FILE` wins.
- Committed example: [`factory.example.json`](../../factory.example.json) with
  every field and safe placeholders, never a real secret.
- `.gitignore` ignores `factory.local.json`, `*.local.json` and local variants.
- Legacy schema versions and unknown fields are rejected; there is no legacy
  conversion or dual-read.

## Secrets model (single local Owner)

Local Factory has **no master key, no `FACTORY_MASTER_KEY_FILE` and no
encryption-at-rest layer** for provider or GitHub secrets. Provider API keys,
GitHub tokens, optional Tailscale auth keys and MCP token material are stored
as clear local secrets in the Core SQLite configuration store and exported in
the clear only to an ignored local file. Never commit or share
`factory.local.json`.

- `./factory config export <path>` writes atomically with mode `0600`; the
  recommended file mode for manual copies is `0600`.
- Browser/API projections never return provider/GitHub secrets. Config
  `validate`/`import` responses and audit events contain counts and hashes only,
  never secret values.
- Internal Compose service tokens (Worker bootstrap, verifier, reviewer
  identities, runtime-broker owner tokens, attempt-grant/signing keys) remain
  generated and managed by `factory-compose-init` in per-service volumes. They
  are not Owner-visible and are not part of the portable configuration file.
- Migration `0121_config_state_cleanup.sql` removes the legacy ciphertext/nonce
  columns (clearing legacy material and disabling affected connections so the
  Owner re-enters credentials without legacy ciphertext decode).

## Schema (`schemaVersion: 1`)

Top-level keys are `schemaVersion`, `runtime`, `access`, `providers`, `agents`,
`supervisorPolicy`, `executionProfiles`, `executionProfileDefaults`, `projects`,
`tools` and `integrations`; every nested object rejects unknown fields.
Validation fails closed on
missing required sections, invalid/oversized tokens, unknown provider adapters,
unknown references, duplicate ids/names, invalid project paths, invalid
licensing/quality/planning policy, invalid Tailscale configuration or unsafe
project sources.

### `runtime`

| Field | Meaning |
|---|---|
| `officePort` | Local Office publication port, `1..=65535`; default `8893`. |
| `environmentBuilder` | `{ image, digest, defaultPlatform, platforms[], defaultNixpkgs }`. `defaultPlatform` must be listed in `platforms` (default `x86_64-linux`); platform tokens are bounded `<arch>-<os>` Nix systems; `digest` is empty or `sha256:<64 hex>`; `defaultNixpkgs` is empty or `github:NixOS/nixpkgs/<40-hex commit>`. This configures target Nix builds, not Windows host support (W9). |
| `storage` | `eventPageSize` (200), `projectTreePageSize` (500), `projectRefPageSize` (200), `traceEventLimit` (200), `stageTelemetryLimit` (500), `maxPayloadBytes` (1048576), `retentionDays` (`null` = unlimited/no cleanup). Technical bounds: pages `1..=5000`, payload `256..=64 MiB`, retention `null` or `1..=36500` days. Retention only prunes rebuildable ephemeral caches (`project_discoveries`, `github_issue_page_etags`), never evidence/config/audit. |
| `progress` | Evidence-delta no-progress policy: `enabled` (default true), `identicalFailureThreshold` (3), `noDeltaThreshold` (4), `action` (`DIAGNOSE`/`ESCALATE`/`PAUSE`), optional `autonomy`. No wall-clock timeout or heartbeat resets/triggers it; only verified evidence delta resets stagnation. |

### `access`

`mode`: `local` (default) or `tailscale`. `tailscale`:
`{ enabled, hostname, trustedOrigin, authKey }`; `authKey` is optional and
bounded. `remoteAccessToken` is optional and not required.

- Local direct mode: no Factory enrollment, login, session cookie, CSRF,
  recovery code or device pairing.
- `mode: "tailscale"` requires `tailscale.enabled: true`, a valid MagicDNS
  hostname and an exact HTTPS Serve origin whose host is `hostname` or a
  subdomain of it, with no path/query/fragment/userinfo/loopback. Tailscale
  identity headers (`tailscale-user-*`, etc.) are never trusted.
- The Tailscale overlay (`compose.tailscale.yaml` + `deploy/tailscale/serve.json`)
  must keep private Serve over the isolated Office Unix socket, no host port,
  no Funnel (`AllowFunnel: false`) and no Core/control network access.
  `integrations.tailscale` must equal `access.tailscale`.

### `providers[]`

Required fields: `id` (any bounded connection id, e.g. `acme-local`), `adapter`
(implemented adapter id: `openai-chat-completions` or `codex-app-server`;
`fixture` is a test seam), `displayName`, `baseUrl`, `apiKey` (clear local
secret; required for an enabled connection), `authMode`, `defaultModel`,
`models[]`, `enabled`, `isDefault`, `maxTurns`, `maxInputTokens`,
`maxOutputTokens`, `maxCostMicros`, `pricing { inputMicrosPerMillion,
outputMicrosPerMillion }`, `funding`: `{ billable, subscription, extraUsage:
NOT_APPLICABLE|OWNER_CONTROLLED, subscriptionRoute?, canonicalBaseUrl? }`,
`catalog`: `{ kind: PROVIDER_BASE_URL }` or `{ kind: SIBLING_CATALOG,
stripSuffix, appendSuffix, requiresCredential }` or `{ kind: UNSUPPORTED }`.

Provider/model values are data; no provider-name policy branch exists. At most
one provider may be `isDefault`. A billable connection without `subscription:
true` is `METERED` against technical safety ceilings only; `subscription: true`
connections still require the request-scoped Owner admission.

### `agents`

`agents.routes` is the only model-route source. It requires one route for each
of the ten canonical roles (`lead`, `triage`, `planner`, `spec_manager`,
`explorer`, `librarian`, `implementer`, `repairer`, `reviewer`,
`operation_manager`), each `{ provider, model, thinking }`; `reviewer` also
supports `specializationOverrides` keyed by reviewer specialization. Provider
ids must reference configured connections.

### `executionProfiles[]` and `executionProfileDefaults`

`executionProfiles[]` are policy-only: `id`, `name`, `description`, `category`
(`BUDGET`/`BALANCED`/`QUALITY`/`CUSTOM`, default `BALANCED`), technical
`operations` (`modelRequestTimeoutSecs`, `toolCallTimeoutSecs`,
`maxRequestBytes`, `maxResponseBytes`, `maxGenerationTokens`,
`maxInFlightOperations`), `progress` (same policy as runtime),
`autoStart { enabled, riskClasses[] }` and `reviewPolicy { minimumMode,
requiredSpecializations[] }`. Profiles never carry model routes or role
fields. `executionProfileDefaults { global?, projects? }` binds profile names
as the global and per-project defaults. No mandatory numeric
attempt/session/turn/cost/wall-clock productivity cap exists; optional budgets
use `null` for unlimited.

### `projects[]`

- `id` (optional stable durable id preserved on restore; generated if absent),
  `name`, `source` (`kind: local|git|github`, `url`, optional `defaultBranch`,
  optional `baseCommit` 40-hex), optional absolute `repository` path (managed
  path or pre-existing approved worktree), and `allowedPaths[]`.
- `excludedPaths[]` (allow-all minus exclusions), `capabilities[]` (open
  bounded tokens), `qualityProfile { requiredKinds[], requiredTags[] }` (open
  check-kind/tag tokens; `negative` is a convention, not a closed enum).
- `licensePolicy { allowed[], denied[], allowUnfree }` (default allowed `MIT`,
  `Apache-2.0`, `BSD-3-Clause`; denied takes precedence).
- `documentationBaseline`: `"none"` (default), `"minimal"`, `"standard"`, or
  custom `{ documents: [{ path, purpose }] }`. No AGENTS.md/OpenSpec mandate is
  hardcoded.
- `platforms[]` target Nix systems (empty inherits runtime builder defaults).
- `planning { openspecRequired, requiredArtifacts[], requiredReviewers[],
  maxPlanRepairAttempts: null }`.
- `dependencies { mode, adapters[], excludedAdapters[], manifestPaths[],
  ignoredPaths[], registries[], egressHosts[] }`; `mode` is `AUTO`,
  `NIX_PROVIDED`, `VENDOR_CACHE` or `BROKERED_FETCH`; adapters are bounded ids
  from the shared manifest registry.
- `environment { dynamicTools: { enabled, autoInstall, licensePolicy,
  maxToolInstalls } }` (defaults true/true/`"project"`/`null`); explicit
  license snapshots may narrow but never widen the frozen project policy.
- `charter { scopeSummary, excludedPaths[], allowedExternalEffects[],
  reservedActions[], budgets { maxCostMicros, maxWallClockSecs,
  maxRepairCycles, maxToolInstalls } }`, with `null` budgets = unlimited.

On import, each project source/repository is resolved and revalidated before
any database mutation: local/existing worktrees must be Git repositories and a
pinned `baseCommit` must match `HEAD`; remote Git/GitHub projects are imported
into the managed `FACTORY_PROJECTS_ROOT` (requiring the imported GitHub token
for GitHub) and the pinned base commit is verified. A missing local path or
mismatched base commit fails atomically with a typed error.

### `tools`

- `acquisitionPolicy`: `AgentToolAcquisitionPolicy` (`enabled`, `trustedSources`,
  `autoGrantClasses`, `ownerGrantClasses`, optional nullable
  `maxGrantsPerAttempt`/`maxReplansBeforeEscalation`, required technical
  `grantTtlSecs`/`maxTtlSecs`, `onMissingTool`). `NETWORK`, `SECRETS` and
  `EXECUTE_ARBITRARY` remain Owner-granted and every class needs one disposition.
- `catalogSources[]`: `{ sourceId, sourceKind: CORE|ADAPTER|MCP_SERVER,
  displayName, sourceUri?, trusted, reason? }`.
- `catalogOverrides[]`: full validated tool catalog entries
  `{ toolId, sourceId, capabilityClass, readOnly, sideEffects, toolKind,
  scopeRequirement, schema, defaultScope, roles[], enabled }`.
- `mcpServers[]`: `{ id, transport: http|stdio, endpoint?, command[], env?,
  tokenEnv?, token?, allowLoopbackHttp?, enabled }`. HTTP endpoints must be
  HTTPS (loopback HTTP only with explicit `allowLoopbackHttp`); tokens are
  bounded clear local secrets or an environment variable name, never logged.
  Built-in gateway identities remain code-owned and restricted.

### `integrations`

- `github`: `{ token, defaultBranch, login, scopes[], scopesReported, enabled }`.
  Token is a bounded clear local secret; enabled requires a token. Tokens are
  verified against GitHub before interactive save and never returned to Office.
- `tailscale`: identical to `access.tailscale` (validated equality).

Capability probe evidence is not portable configuration: a restored
`agentRoles[]` route (with restored provider/credential) is executable only
after a fresh Core capability probe verifies the restored route. The W8
fresh-volume config restore E2E exercises export via `./factory config export`,
validation/import on a fresh database, restores runtime/access/providers/
profiles/agent roles/projects/charters/policies, proves work-state tables are
absent, and re-probes the restored planner route.

## Included vs excluded

**Included:** all durable configuration and device-local secrets: runtime,
access/Tailscale, providers and credentials, execution profiles/default,
agent role route overrides, project registrations/configs/charters, tool policy
and catalog, MCP servers/token material, GitHub connection/token.

**Excluded:** Campaigns, Runs, Attempts, work graphs/units, leases, candidates,
receipts, Gate decisions, events/audit, workspaces/containers/volumes,
provider/model-call sessions and reservations, issue intake batches/queues,
GitHub sync caches, environment plans/specs/receipts/history, idempotency,
project discoveries/sync caches, telemetry and retired auth/session tables.

## Resolution precedence

One validated loader/resolver is shared by Core, CLI and runtime:

`environment > factory.local.json (configured layer) > persisted config/defaults`

For runtime settings the effective order is `env > factory.local.json runtime >
/settings/runtime persisted > defaults`. Documented environment overrides:
`FACTORY_OFFICE_PORT`/`FACTORY_PORT`,
`FACTORY_DEFAULT_EXECUTION_PROFILE`,
`FACTORY_STORAGE_EVENT_PAGE_SIZE`, `FACTORY_STORAGE_PROJECT_TREE_PAGE_SIZE`,
`FACTORY_STORAGE_PROJECT_REF_PAGE_SIZE`, `FACTORY_STORAGE_TRACE_EVENT_LIMIT`,
`FACTORY_STORAGE_STAGE_TELEMETRY_LIMIT`, `FACTORY_STORAGE_MAX_PAYLOAD_BYTES`,
`FACTORY_STORAGE_RETENTION_DAYS`, `FACTORY_PROGRESS_ENABLED`,
`FACTORY_PROGRESS_IDENTICAL_FAILURE_THRESHOLD`,
`FACTORY_PROGRESS_NO_DELTA_THRESHOLD`, `FACTORY_PROGRESS_ACTION`,
`FACTORY_ENVIRONMENT_BUILDER_IMAGE`, `FACTORY_ENVIRONMENT_BUILDER_DIGEST`,
`FACTORY_ENVIRONMENT_BUILDER_DEFAULT_PLATFORM`/
`FACTORY_ENVIRONMENT_BUILDER_PLATFORM`,
`FACTORY_ENVIRONMENT_BUILDER_PLATFORMS`, `FACTORY_ENVIRONMENT_DEFAULT_NIXPKGS`.
Access/Tailscale overrides: `FACTORY_ACCESS_MODE`,
`FACTORY_TAILSCALE_ENABLED`, `FACTORY_TAILSCALE_HOSTNAME`,
`FACTORY_TAILSCALE_ORIGIN` (or the first exact `FACTORY_TRUSTED_ORIGINS`
entry). `GET/PUT /settings/runtime` projects and persists runtime settings.
Invalid file fields or invalid env overrides fail closed.

## Atomic import/export and restore

1. **Validate first:** parse the whole JSON, require `schemaVersion: 1`, reject
   unknown/missing/invalid fields and invalid cross-references, and validate
   project repository/base-commit resolution before mutation.
2. **Idle guard:** refuse with `409`/typed conflict while any active Campaign,
   Run or Worker lease exists, or when existing work-state rows reference
   projects/config that cannot be replaced atomically.
3. **One transaction:** replace runtime/access, providers, profiles/default,
   projects/configs/charters, tool policy/catalog/MCP definitions, agent role
   routes and GitHub integration in one SQLite write transaction. Work-state
   tables are never modified. Any failure rolls back all sections.
4. **Audit/redaction:** append a `config.imported` event and one
   `config_imports` bookkeeping row containing only the schema version, source,
   content SHA-256, counts and actor — never secrets. `config.exported` audit
   records counts and digest only.
5. **File mode:** export writes a temporary file in the destination directory,
   fsyncs, sets `0600`, and atomically renames it; symlink targets are refused.

Core endpoints (local single-owner boundary; no enrollment/session/cookie):

- `GET /config/export` — full schema JSON for the local Owner file export.
- `POST /config/validate` — validates body and returns `{ valid, schemaVersion,
  summary }` with counts only; applies nothing.
- `POST /config/import` — validates and atomically imports; returns
  `{ imported, importId, schemaVersion, contentSha256, summary }`.

## Commands

```sh
./factory config export ./factory.local.json
./factory config validate ./factory.local.json
./factory config import ./factory.local.json
```

Commands target the local Core endpoint (`FACTORY_CORE_URL` or
`http://127.0.0.1:${FACTORY_PORT:-8893}`). `export` atomically writes mode
`0600`. Restore on a fresh volume imports the file and Office opens directly
with no enrollment/login. Import only restores configuration, never in-flight
work.

## Tailscale operating boundary

Selecting Tailscale requires all of:

- Core `access.mode = "tailscale"` and `access.tailscale.enabled = true`;
- exact private HTTPS Serve origin matching the node hostname; no Funnel;
- `compose.tailscale.yaml` + `deploy/tailscale/serve.json`: isolated Office
  Unix socket, no host port, no shared network with Core, Tailscale identity
  headers never trusted;
- optional `authKey`/`remoteAccessToken` when provisioned, never logged.

Example exact commands are in
[Compose deployment](../operations/compose-deployment.md#optional-private-tailscale-access).
Live remote Tailscale device verification remains host-dependent and is
recorded as `NOT_TESTED` unless an operator records evidence.

## Tests required

- `factory.example.json` schema validation, unknown-field/schema/partial
  rejection, unstable base-commit rejection and atomic rollback.
- Runtime precedence/defaults/validation, evidence-delta progress and platform
  selection.
- Export → fresh-volume import round-trip of every section (providers/secrets,
  profiles/default, projects/configs/charters, tools catalog/MCP, agent roles,
  GitHub, Tailscale), work-state tables absent and unmodified.
- Active-work refusal, secret redaction in validate/import/summary/audit,
  `0600` atomic file replacement and symlink refusal.
- Migration `0121` cleanup (no legacy ciphertext/nonce columns; bookkeeping
  tables exist), reset-test-data classifications and Compose/Tailscale policy.

## Operation supervision policy

`supervisorPolicy` configures triggers and bounded interventions for the
always-active `operation_manager` role; it has no on/off flag.
