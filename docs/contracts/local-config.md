# Local portable configuration (`factory.local.json`)

**Status:** Contract for W0/W1; schema `version 1` implemented in W7. W1
wires provider registry/adapter/funding and local/Tailscale access fields into
runtime data; provider secrets still use the existing local `master_key`
encryption until the W7 portable-config implementation removes it.
**Owner:** Core. **Related:** [ADR-0051](../architecture/decisions/ADR-0051-core-configurable-kernel.md).

## Purpose

`factory.local.json` is a portable, local-only file containing every durable
configuration value and secret needed to rebuild a single-owner Factory
installation after a volume wipe or machine change. It is **not** a backup of
work state (Campaigns, workspaces, candidates, receipts, audit log, sessions).

- Real file: `factory.local.json` at repository root or `~/.config/factory/factory.local.json`.
- Committed example: [`factory.example.json`](../../factory.example.json) with
  placeholders and every field.
- `.gitignore` must ignore `factory.local.json`, `*.local.json` and variants.
- Target state: no master key or encryption-at-rest layer exists for this
  local product; the file contains secrets in clear text locally. Recommended
  permissions `0600`. W1 still retains the existing provider-secret encryption
  path until W7 replaces it.
- Runtime config lives in the JSON; environment variables override it with
  precedence `env > config > defaults`.
- Import accepts only the current `schemaVersion`; no legacy conversion.
- Export/import are atomic: validate the whole file, refuse unknown fields,
  apply all sections or none, and require Core idle or a fresh volume.

## Schema (`schemaVersion: 1`, initial shape)

Field names are finalised by W7; every new Core setting in W1–W6 must be added
here and to `factory.example.json` in the same wave.

### `runtime`

| Field | Meaning |
|---|---|
| `officePort` | Local Office publication port |
| `defaultExecutionProfile` | Profile id used when a request does not choose one |
| `environmentBuilder` | `image`, `digest`, `defaultPlatform`, `platforms[]`, `defaultNixpkgs` |
| `storage` | retention/pagination/artifact thresholds (technical, no productivity caps) |
| `progress` | evidence-delta no-progress policy (`enabled`, thresholds, action) |

### `providers[]`

`id` (any bounded identifier, e.g. `acme-local`), `adapter` (implemented adapter
id: `openai-chat-completions` or `codex-app-server`), `displayName`, `baseUrl`,
`apiKey`/token, `authMode`, `defaultModel`, `models[]`, `enabled`, `isDefault`,
`pricing { inputMicrosPerMillion, outputMicrosPerMillion }`, `funding`:
`{ billable, subscription, extraUsage: NOT_APPLICABLE|OWNER_CONTROLLED,
subscriptionRoute?, canonicalBaseUrl? }`, `catalog`:
`{ kind: PROVIDER_BASE_URL }` or `{ kind: SIBLING_CATALOG, stripSuffix,
appendSuffix, requiresCredential }` or `{ kind: UNSUPPORTED }`. Provider/model
values are data; no provider-name policy branches. A billable connection
without `subscription: true` is metered against technical safety ceilings only
(no subscription admission or pre-authorized monetary envelope required);
`subscription: true` connections require the request-scoped Owner admission.

### `access`

`mode`: `local` (default; direct loopback, no login/enrollment/session/cookie/
recovery) or `tailscale` (private Serve boundary, exact origin, no Funnel).
`tailscale`: `{ enabled, hostname, trustedOrigin, authKey? }`;
`remoteAccessToken` remains optional and not required by default. Tailscale
identity headers are never trusted.

### `executionProfiles[]`

`id`, `name`, `description`, `roles` (`lead`, `implementer`, `semanticReviewer`
and future role ids from the registry), `reasoning`, `operations` (technical),
`progress` overrides, `autoStart` risk classes.

### `agentRoles[]` (when persisted configurable)

Role id/purpose, route/provider/model override, fallback policy, capabilities,
tool pack references, skills. Minimal routing config exists in W1; full agent
role refactor is tracked separately in `docs/implementation/core-program-tracker.md`.

### `projects[]`

- `name`, `source` (`kind: git`, `url`, `defaultBranch`, optional `baseCommit`),
  optional `repository`.
- `allowedPaths[]` (optional outer scope; empty or `["."]` means allow-all:
  the whole repository minus exclusions and hard-excluded secret/credential
  paths. Still only the outer boundary; the Planner selects each work unit's
  exact paths) and `exclusions[]` (allow-all minus exclusions), optional
  hard-exclusion exceptions with audit rationale.
- `capabilities[]` (optional open tokens; Core validates bounded identifier
  tokens but does not require a closed set or require the Owner to fill them).
- `qualityProfile` object `{ "requiredKinds": string[], "requiredTags": string[] }`
  (open check-kind and check-tag tokens; no preset string or closed enum.
  `negative` is a convention: a check is negative when its kind is `negative`
  or it carries the `negative` tag).
- `licensePolicy` object
  `{ "allowed": string[], "denied": string[], "allowUnfree": boolean }`
  (default allowed `MIT`, `Apache-2.0`, `BSD-3-Clause`; denied identifiers are
  validated and take precedence).
- `documentationBaseline` (`none`/preset/custom), `platforms[]`.
- `charter`: `scopeSummary`, `excludedPaths`, `allowedExternalEffects`,
  `reservedActions`, `budgets` with `null` = unlimited, optionally visible in UI.
- `environment.dynamicTools`: validated deep partial object with defaults
  `{ "enabled": true, "autoInstall": true, "licensePolicy": "project",
  "maxToolInstalls": null }` (`null` = unlimited). `enabled=false` disables
  `install_tool`; `autoInstall=false` allows the tool call to be reported but
  Core refuses automatic installation with `DYNAMIC_TOOL_AUTO_INSTALL_DISABLED`.
  `licensePolicy` is `"project"` (inherit the exact frozen base spec snapshot)
  or an explicit `{ "allowed": string[], "denied": string[], "allowUnfree":
  boolean }` snapshot; an explicit snapshot may narrow but never widen the
  frozen project policy (`DYNAMIC_TOOL_POLICY_WIDENED`), and every identifier
  is validated with the project license-policy rules. `maxToolInstalls` is an
  optional non-negative count of successful installations per Campaign; the
  more restrictive of this value and the active autonomy charter's optional
  `maxToolInstalls` budget is enforced, while absent values are unlimited.
  The field is covered by the project config hash and persisted in migration
  `0119_environment_revisions.sql`.
- `dependencies`: validated project dependency/knowledge policy
  `{ "mode": "AUTO", "adapters": [], "excludedAdapters": [], "manifestPaths": [], "ignoredPaths": [], "registries": [], "egressHosts": [] }`.
  `mode` is `AUTO` (default), `NIX_PROVIDED`, `VENDOR_CACHE` or
  `BROKERED_FETCH`; `adapters`/`excludedAdapters` select bounded adapter ids
  from the shared registry (`cargo`, `npm`, `pnpm`, `yarn`, `bun`,
  `python-uv`, `python-poetry`, `python-pip`, `python-pipenv`, `go`, `nix`,
  `generic`); `manifestPaths`/`ignoredPaths` are safe repository-relative
  prefixes/globs; `registries` are bounded registry URLs/refs (empty means the
  selected adapter's default registries, never a Cargo-only default);
  `egressHosts` are bounded `host:port` allowlist entries. Defaults are
  Nix-first/generic: Nix/devenv conventions select `NIX_PROVIDED` with no
  broker fetch, manifests select their own adapter, committed vendor/cache
  selects `VENDOR_CACHE` only when evidence exists, and unknown/unsupported
  manifests produce explicit `UNSUPPORTED` generic evidence rather than
  silently claiming no dependencies. See
  [dependencies and knowledge](dependencies-knowledge.md).

### `tools`

Tool acquisition policy, catalog overrides/entries (including handler kind and
scope requirement), tool packs, MCP server definitions with
transport/url/token, temporary grants excluded (state, not configuration).
See [tool capabilities](tool-capabilities.md) for the validated registry/pack
data model and workspace read sandbox contract.

### `integrations`

- `github`: token/credential, default branch, sync/delivery configuration as
  applicable.
- `tailscale`: see `access.tailscale`.

## Included vs excluded

**Included:** all durable user/project/profile/provider/integration/tool
configuration and secrets; runtime/portable settings; no ephemeral work.

**Excluded:** active/terminal campaigns, work graphs, attempts, leases,
candidates, receipts, evidence, events/audit log, workspaces/containers, device
sessions (removed mostly), bootstrap/recovery codes (removed), caches/models.
Providers requiring interactive OAuth/device login may carry a marker and need
re-authentication after restore.

## Commands (W7)

```sh
./factory config export ./factory.local.json
./factory config validate ./factory.local.json
./factory config import ./factory.local.json
```

Core endpoints: `GET /config/export`, `POST /config/validate`,
`POST /config/import` (owner/local process authentication). Import on a fresh
volume creates providers/profiles/projects/etc., writes secrets, and returns a
ready state; Office opens without enrollment. If imported over existing data,
Core must be idle and the import replaces configuration sections atomically.

## Tests required

- Example file schema validation and unknown-field rejection.
- Export → import on fresh volume → projects/providers/charters restored.
- Provider token and Tailscale config round-trip; project re-clone/registration.
- No work-state rows exported; no secrets in logs/events.
- Env override precedence and atomic failure without partial writes.
