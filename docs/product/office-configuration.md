# Office-first configuration

**Status:** implemented developer-preview UX, author-run. Model/provider
inference requires a configured provider and explicit work authorization.

Office is served by Core at the single published loopback endpoint. It is a
projection/client of typed Core APIs; it is never an authorization bypass.

## Onboarding

- Factory Office is a local single-Owner product. Core serves Office directly on
  the configured loopback endpoint; `./factory open` waits for Core health and
  opens it. There is no Factory enrollment, login, browser session cookie,
  CSRF token, recovery code or device pairing flow.
- Worker, Verifier, Reviewer, Supervisor and runtime-broker calls continue to
  use internal service tokens managed by Compose/init. They are never exposed
  to Office.
- `GET /access/status` is an unauthenticated read-only projection of local and
  optional private Tailscale configuration (`access.mode`, hostname, exact
  endpoint; `funnel: false`, `trustedIdentityHeaders: false`). It grants no
  work authority and never accepts Tailscale identity headers. Tailscale
  config lives in `factory.local.json` and requires private Serve over the
  isolated Office socket without Funnel or a host port.
- Optional private remote access uses the Tailscale Serve overlay documented in
  `docs/operations/compose-deployment.md`: exact HTTPS origin, isolated Office
  socket, `AllowFunnel: false`, no trusted Tailscale identity headers, and no
  Factory login. Tailnet membership is the remote-access boundary.

## Settings → Providers & Models

Providers are data in the provider registry, not closed Core branches:

- Each configured connection has a custom or registered provider id, an
  implemented adapter id (`openai-chat-completions` or `codex-app-server`; the
  deterministic `fixture` adapter is a test-only seam), base URL, API
  key/token, default model and model list, enabled/default flags, optional
  pricing, funding metadata (`billable`, `subscription`, `extraUsage`,
  optional `subscriptionRoute`/`canonicalBaseUrl`) and a catalog strategy
  (`PROVIDER_BASE_URL`, `SIBLING_CATALOG` or `UNSUPPORTED`).
- Provider/model values are configuration data. Core does not branch on a
  closed list of provider names, models or routes.
- Each provider card exposes installed/configured status, enabled/default route
  and current model; a searchable model selector from current, default and
  discovered models; explicit advanced base URL, manual model id, connection
  details, token bounds and per-million rates; test connection (model list
  only), configuration revision and audit; credential replacement/revocation.
- Secrets are sent only on save and never returned to Office. Local
  single-owner configuration has no master key or encryption-at-rest layer:
  provider, GitHub and optional MCP/Tailscale secrets are clear local secrets
  in the private Core store and in an ignored `0600` `factory.local.json`
  export. `./factory config export|validate|import` restores configuration
  atomically (never work state). Internal Compose service tokens remain
  generated and managed by `factory-compose-init`, invisible to Office.
  Saving or testing does not start inference.
- The base Compose stack defaults to the `openai-chat-completions` adapter for
  the OpenCode route and fails closed without matching provider settings; the
  deterministic fixture is enabled only by the explicit E2E override, never as
  a silent fallback. A custom provider id can be configured through the same
  API/registry.

## Execution profiles

Execution profiles keep the normal path readable: name, description, one
provider/model/reasoning route each for Lead, Implementer and Semantic Reviewer
(extensible by the provider registry), explicit `autoStart.enabled` and
`autoStart.riskClasses` for autonomous intake, and optional technical
per-operation limits. Unified intake has one `AUTONOMOUS` mode: an executable
profile with auto-start risk classes lets the Owner grant an autonomous
execution policy for its exact revision; Core owns assessment, plan freeze and
start. There is no manual `REVIEW_PLAN` mode or request-level plan approval.

## Review & runtime policy

Semantic Reviewer model calls are **off by default**. Enabling the policy
allows bounded Core-owned model calls for each candidate review, and Core
rejects semantic model calls or MODEL receipts while it is disabled. The
verifier's frozen-check execution is always independent and deterministic. The
reviewer binary runs its deterministic pre-review before model review; Core
enforces the policy and budget but cannot prove that internal ordering against
a compromised reviewer token. A model `approve` alone does not create the
verifier receipt required by the gate.

## Settings → Access status

Settings shows Core's read-only access status: local loopback access and optional
private Tailscale Serve configuration. There are no Factory device sessions,
cookies, recovery codes or pairing flows; the Tailscale overlay keeps its
private exact-origin / isolated-socket / no-Funnel boundary. The PWA service
worker is network-only: it does not cache Core responses, campaign data,
credentials or authorization state.

## Projects

Register HTTP(S) Git URLs; Core imports them into managed storage. Office shows
the managed repository, base commit, identity digest, config revision/hash.
Configure:

- allowed repository paths and exclusions (allow-all minus exclusions; empty
  allowedPaths normalizes to the whole repository);
- optional capability tokens (`repository-edit`, `generic-toolchain`,
  `node-toolchain`, `browser` are examples, not a closed set);
- quality profile object `{ requiredKinds, requiredTags }` of open check-kind
  and check-tag tokens;
- project license policy `{ allowed, denied, allowUnfree }` inherited and frozen
  into environment plans/specs (defaults: MIT, Apache-2.0, BSD-3-Clause; no
  unfree packages);
- optional `environment.dynamicTools` `{ enabled, autoInstall, licensePolicy,
  maxToolInstalls }` (defaults `true`, `true`, `"project"`, `null`/unlimited).
  An explicit `licensePolicy` object may narrow the frozen project policy but
  never widen it; the active charter's optional `maxToolInstalls` also bounds
  installations;
- active state.

The environment panel shows the active mutable revision (sequence and canonical
SHA-256), installed dynamic tools with version/license and the effective
dynamic-tools policy; stale Gate evidence is flagged explicitly.

Arbitrary host folders are not mounted.

## Actions

An Action freezes the objective, route, allowed paths and checks. The editor
supports format, lint, build, test, functional, negative and browser kinds, with
command previews, expected exit codes and timeouts. At least one executable
check is required for an independent PASS.

## Execution policy

For each Project and exact execution-profile revision, the Owner grants an
execution policy once from Home. The grant binds the profile revision/hash,
project config hash, implementer route, explicit risk classes and technical
operation limits; autonomous start is explicit and provider-agnostic. Project
scope is allow-all minus configured exclusions; capabilities are optional.
There are no fixed attempts/sessions/requests wall-clock caps in the new grant
model; optional Owner charter budgets are represented as `null` (unlimited)
until configured.

## Lead, Campaigns and evidence

- Lead requests use the configured Core model gateway. Assessment, proposal
  and plan are visible and hash-bound.
- Starting a Campaign requires an explicit Office authorization under a valid
  Core-owned delegation and budget.
- Campaign detail shows Runs/Attempts, provider sessions, candidate diff,
  verifier/reviewer receipts, gate, cost and cleanup.
- Cancel/revocation remains Core-audited.

## Known UX gaps

- Historical V1/V2 profile and delegation rows remain read-only evidence; new
  grants use the autonomous execution-policy path.
- Project source URL is displayed as its managed repository path; a separate
  source-label revision is planned.
- Semantic review is controlled by a global policy toggle, not per-project.
- Live Codex configuration is visible; containerized Codex stdio inference remains blocked.
- Browser onboarding and the deterministic full journey are author-run; an
  independent browser acceptance remains open.
- The simplified Home and Execution Profiles surfaces have component and
  fixture-Chromium evidence only; real Core/Compose browser acceptance remains
  not tested.
