# Compose deployment and first-run onboarding

**Status:** developer-preview Linux implementation, author-run. Not a
production, Windows or SEC-01 isolation claim. Only the rootless
`TRUSTED_LOCAL` boundary is offered.

## Host prerequisites

- A working **rootless** Podman 6.x installation. The runtime entrypoint and
  broker reject an initial (rootful) outer user namespace before starting the
  engine.
- A supported Compose provider reachable through `podman compose`:
  - `podman-compose` (tested), or
  - Docker Compose with the rootless Podman socket enabled.
- A browser.
- Normal user namespaces, cgroup v2 and container kernel facilities.

On the tested CachyOS host, `podman compose` selected Docker Compose and the
rootless socket was disabled, so the tested command is:

```sh
PODMAN_COMPOSE_PROVIDER=/usr/bin/podman-compose podman compose up -d --build
```

If Docker Compose is the configured provider, enable the socket first:

```sh
systemctl --user enable --now podman.socket
podman compose up -d --build
```

Only `podman-compose` was exercised on the tested host. The Docker Compose
through rootless-Podman-socket path is advertised but **NOT_TESTED**.

Do not mount the host Podman socket into any service. The product uses its own
nested engine.

## Start

From a clean checkout:

```sh
podman compose up -d --build
```

This builds the images (the first build compiles all binaries once), creates
the private networks and durable volumes, generates per-service secrets,
imports the provider image into the dedicated engine, starts Core/Office,
Supervisor, Worker, verifier, the six-service reviewer fleet and the runtime
broker, and waits for the Core, Supervisor, Worker and runtime health checks.
The verifier and reviewer services are started after the runtime is healthy but
have no Compose healthcheck.

The reviewer fleet is `reviewer-functional`, `reviewer-architecture`,
`reviewer-code-quality`, `reviewer-security`, `reviewer-testing` and
`reviewer-operability`. Each service has its own token file, principal, role
and state volume. `factory-compose-init` writes one token per identity into the
matching service volume and into Core's `/config`, plus
`/config/reviewer-identities.json`, which Core reads through
`FACTORY_REVIEWER_IDENTITIES_FILE`. No reviewer token is shared across roles and
no token is printed. Reviewer independence is identity/process based; the same
provider/model may serve every role.

Codex ChatGPT authentication and native review are opt-in. The reviewer image
contains the pinned Codex App Server, and the dedicated `factory-codex-home`
volume is mounted into every reviewer role and the one-shot `codex-auth` /
`codex-status` services. See
[Codex ChatGPT authentication and native review](codex-review-auth.md) for the
device-code login and `FACTORY_ENABLE_CODEX_REVIEW=1` activation steps.

Office is published only on loopback:

```text
http://127.0.0.1:8893
```

Set `FACTORY_PORT` to change the host port. No other service publishes a port.

### Runtime-broker owner credentials

`factory-compose-init` generates four distinct runtime-broker tokens and
places each caller's token in its own config volume:

| Caller | Token file |
|---|---|
| Supervisor | `runtime-broker-supervisor.token` |
| Verifier | `runtime-broker-verifier.token` |
| Worker/provider | `runtime-broker-provider.token` |
| Core/environment | `runtime-broker-environment.token` |

The Core environment token is stored in Core's own config volume and is used
only by `RuntimeBrokerEnvironmentBuilder`. The runtime service receives all four
files under `/config` and derives the caller's `ResourceOwner` from the bearer
token. The broker rejects a missing or
unknown token and applies the derived owner to create, import, export, execute,
delete, reset and inspect operations. Never replace these with one shared
token, and never accept an owner from the request body or query string. Tokens
are read from files, never passed in argv or logged.

### First build time

The unified `deploy/Containerfile` compiles Core, compose-init, Supervisor,
Worker, verifier, reviewer, runtime broker, provider bridges and the fixture
provider in one shared builder stage. A cold build is several minutes; later
builds reuse the cache. The provider image contains pinned OpenCode/Codex
executables and Node, so its bundle is large (about 1.5 GiB on the tested host).

## Dependency acquisition

The `dependency` target is a separate credential-free Rust acquisition image.
`dependency-bundle` exports its rootfs to the shared image-bundle volume and the
runtime entrypoint waits for the bundle marker before starting the broker. The
broker imports it into the dedicated engine, pins the imported image ID and
re-verifies that exact ID before every acquisition. It exposes only
`POST /v1/dependencies/acquire`.

Acquisition runs on a dedicated internal Podman network with no external route.
The runtime broker runs a deny-by-default HTTPS CONNECT proxy on that network's
gateway; the acquisition container receives only the proxy URL and can reach no
other destination. Cargo's `HTTPS_PROXY`/`HTTP_PROXY`/`ALL_PROXY` and
`CARGO_HTTP_PROXY` are fixed to the proxy, and the proxy allows only the
configured crates.io/GitHub hosts (`FACTORY_RUNTIME_DEPENDENCY_EGRESS_ALLOW`).
Direct egress and non-allowlisted CONNECT destinations are refused.

Dependency acquisition is optional and never blocks the runtime broker. At
startup the broker attempts the dependency bundle import, exact image-ID pin,
network inspection and proxy bind. Any failure is logged once as a bounded
warning, only the acquisition endpoint is disabled, and the broker continues to
serve health, volumes, checks and provider sessions. `/health` reports
`dependencyAcquisition: { "enabled": false, "code": "...", "reason": "..." }`;
an authenticated acquisition request to the disabled endpoint fails closed with
`503` and `DEPENDENCY_EGRESS_UNAVAILABLE` or
`DEPENDENCY_RUNTIME_UNAVAILABLE`. There is no direct-egress fallback and the
owner-token and workspace-lock checks are unchanged.

Rootless nested Podman creates a bridge network interface only when a container
attaches. The runtime entrypoint therefore makes the container-local `/proc/sys`
mount writable so netavark can apply namespaced bridge sysctls, and the broker
binds the configured gateway when it exists. If the gateway address is not
present yet, it binds a wildcard listener and accepts connections only from the
configured dependency subnet; the acquisition container is still
sent the fixed gateway proxy URL and has no other route. An existing
`factory-deps-egress` network is accepted only when it is still marked
`internal` and carries the `io.software-factory.managed=true` label; a
non-internal or unmanaged network is refused and disables only the dependency
endpoint.

The planning route attaches a frozen dependency plan to the ActionSpec before
plan review and Campaign authorization; the spec is immutable after Campaign
start. Core and the Worker refuse dependency-requiring work when the plan is
missing. The Worker acquires after provider writes and before offline
checks/finalization. A failed acquisition, a missing plan or invalid evidence
blocks the candidate and is persisted as a terminal blocker reason.
Vendor-cache plans are enforced by the offline checks. The check container
remains `--network=none` and `--offline`.

## Environment builder bundle

The `environment-builder-bundle` one-shot service exports the generic
Nix/devenv builder rootfs and a SHA-256 content digest to the shared
`factory-image-bundle` volume. The runtime entrypoint waits for
`environment-builder-rootfs.tar.ready`; the broker imports the rootfs into the
private nested engine under the dedicated image/digest label and runs it only by
immutable image ID. Core reads the same digest file and installs the runtime
broker environment builder when its image/digest, broker URL and environment
owner token are present. An absent or failed bundle keeps the builder
`UNAVAILABLE`; generated environments stay blocked.

The builder bundle is large (the Nix/devenv image is several GiB), so the first
Compose build/start is slower than later starts. The builder joins no
credential network; its fetch phase gets a per-operation internal network and
the plan's allowlist proxy. Build runs with network disabled.

The producer is deterministic for the same builder image: members are sorted,
mtimes are fixed (mtime is not functional metadata for this rootfs), the GNU
format is explicit, and runtime-generated `/etc/hosts`, `/etc/hostname` and
`/etc/resolv.conf` are excluded because the container runtime supplies its own.
The `/cache` mountpoint mode is pinned to `0755` because a volume provides it,
not the image; without that, a historical or differently-umasked volume would
change the digest. Ownership, modes and symlinks are otherwise preserved; do
not flatten them to root. The resulting digest is the plan's builder identity,
so a producer or image change still requires a new plan revision, environment
review and licence binding through the normal path. Never rewrite a digest or
rebind an approved plan.

The Supervisor mounts the same bundle read-only only to read the exact builder
digest. `FACTORY_SUPERVISOR_ENVIRONMENT_BUILDER_IMAGE` and
`FACTORY_SUPERVISOR_ENVIRONMENT_BUILDER_DIGEST_FILE` pin the image identity it
will proxy for Worker checks. A missing digest file or mismatch fails the
`/v1/workspaces/{workspace_id}/environment-check` request closed; the Supervisor
never accepts an image, plan, argv or workspace volume from the client.

## OpenSpec validation job (profile-gated)

The pinned OpenSpec CLI is not a host dependency. A one-shot Compose service
validates the latest Core-rendered projection:

```sh
podman compose --profile openspec-validation build openspec-validate
FACTORY_OPENSPEC_REQUEST_ID=<request-id> \
  podman compose --profile openspec-validation run --rm --no-deps openspec-validate
```

`openspec-validate` is not part of the default steady-state stack. It:

- builds from [`deploy/openspec/Dockerfile`](../../deploy/openspec/Dockerfile)
  with the official `@fission-ai/openspec@1.16.1` package on Node 22.23.2;
- uses the local direct-access boundary to Core on the private control network
  (no Factory operator token, session cookie or recovery code);
- joins only `factory-control`, calls
  `GET /agentic/requests/{id}/openspec` on Core, and has no egress network;
- writes `openspec/changes/<change-id>/...` into a private tmpfs workspace,
  verifies every file against the Core manifest hash, runs
  `openspec validate <change-id> --strict`, and removes the workspace;
- mounts no project source, no Core database and no host path;
- prints exactly one bounded JSON result and exits non-zero on failure.

The result carries `status` (`PASS`/`FAIL`), `changeId`, `revision`,
`openspecVersion`, `artifactHashes`, the validation `exitCode`, bounded
stdout/stderr and a typed failure `code`. A `PASS` is validation evidence for
plan review: it does not accept a candidate, close a finding or grant delivery
authority. Core remains authoritative.

If Core has no persisted projection, the job reports
`OPENSPEC_NOT_FOUND`. If the stored projection and artifact disagree, Core
returns `OPENSPEC_PROJECTION_STALE` and the job fails closed. Keep the
`FACTORY_OPENSPEC_REQUEST_ID` value in the operator environment; it is not a
secret.

### Archive and drift

Core exposes `POST /agentic/requests/{id}/openspec/archive` for the exact
projection read by the job. The request binds `changeId`, `revision` and
`artifactContentSha256`. Core recomputes the stored artifact JSON digest,
verifies the projection and manifest hashes, and only then moves the durable
projection to `archived: true`:

- replaying the same binding is idempotent and returns
  `alreadyArchived: true` without changing the row;
- a changed artifact, stale revision/hash, superseded revision, or different
  archive binding is rejected as drift/immutability, never silently repaired;
- the revision must remain the latest for the request when Core checks and
  updates it under the same write transaction;
- the response carries `archivePath` (`openspec/changes/archive/<change-id>`)
  and the exact projection hashes.

Archiving is a projection transition only. It never accepts a candidate, closes
a finding or grants delivery authority. A drift failure is surfaced to the
operator; Core does not rewrite the stored artifact or archive it.

## Start and local access

Start and open Office with the host launcher:

```sh
./factory open
```

The launcher selects the installed `podman-compose` provider when the Podman
Compose wrapper would otherwise choose an unavailable Docker-socket provider,
waits for Core health, and opens the local Office endpoint directly. There is
no Factory enrollment, login, browser session cookie, CSRF token, recovery code
or device pairing flow. Worker, Verifier, Reviewer, Supervisor and runtime-broker
calls continue to use the internal service tokens managed by
`factory-compose-init`; they are never exposed to Office.

`GET /access/status` reports the local/Tailscale access projection without
authenticating the caller. Optional private remote access is the Tailscale
Serve overlay below; tailnet membership is the boundary and no Factory login is
added. Local access stays on loopback.

## Configure providers and models

Office → **Settings → Providers & Models**:

1. Configure a provider connection by id/adapter: implemented adapters are
   `openai-chat-completions` and `codex-app-server`; `fixture` is a test-only
   seam. Provider ids and models are data, including custom provider ids.
2. Set model and base URL (HTTPS; loopback HTTP is test-only).
3. Submit the provider API key/token. Local single-owner configuration stores
   it as a clear local secret in the private SQLite configuration store; it is
   never returned to Office. `factory.local.json` exports contain it in clear
   and must remain owner-only (`0600`, ignored by Git).
4. Choose optional technical bounds, pricing/funding metadata and, if intended,
   the default Core model route.
5. **Test connection** reads only the provider `/models` list or configured
   sibling catalog. A model list does not certify access, pricing or inference
   capability.
6. **Revoke credential** clears the stored secret, disables the route and
   records an audit entry.

Compose defaults use the `openai-chat-completions` adapter. If no matching
provider settings are saved, the Worker fails closed rather than running the
deterministic fixture. The fixture adapter is enabled only by the deterministic
E2E override (`FACTORY_PROVIDER_KIND=fixture`); it is not a silent fallback for
a live route.


## Portable configuration backup and restore

Local Factory has no master key and no encryption-at-rest layer for provider,
GitHub or optional MCP/Tailscale secrets. The ignored local file
`factory.local.json` (repository root or `~/.config/factory/factory.local.json`)
is the portable configuration source of truth; `factory.example.json` is the
committed schema example with placeholders and every field. Exclude it from
Git and keep any copy mode `0600`:

```sh
./factory config export ./factory.local.json
./factory config validate ./factory.local.json
./factory config import ./factory.local.json
```

- `export` calls `GET /config/export` through the loopback Office publication
  and atomically writes the file with mode `0600`.
- `validate` calls `POST /config/validate`; the file is fully validated
  (schema version, unknown fields, bounded tokens, references, project source
  and base-commit pinning) without changing Core.
- `import` calls `POST /config/import`; restore into a fresh volume, or import
  over idle configuration. Validation and project repository revalidation
  happen before mutation; all sections apply in one SQLite transaction or none
  apply. Active Campaigns/Runs/leases and configuration referenced by existing
  work state fail closed with a typed conflict. Import restores configuration
  only — never Campaigns, workspaces, candidates, receipts, audit/events or
  sessions.
- Runtime lookup is `env > factory.local.json > persisted settings > defaults`;
  `GET/PUT /settings/runtime` persists runtime settings. Invalid file or env
  fields fail closed.
- Provider/GitHub secrets appear only in the local file export (and the local
  Core store). Validate/import summaries and audit events contain counts and
  SHA-256 only. Internal service tokens (Worker bootstrap, verifier, reviewers,
  runtime broker, signing keys) stay generated by `factory-compose-init` and
  are not part of the Owner portable file.

The file covers runtime (`officePort`, default execution profile, environment
builder image/digest/platforms/nixpkgs, storage, progress), access/Tailscale,
providers and credentials, execution profiles/default, agent role route
overrides, projects (source/repository pinning, policies, quality/license,
documentation baseline, platforms, planning, dependencies, environment dynamic
tools, charter), tool acquisition policy/catalog/MCP servers and GitHub
integration. See [the local-config contract](../contracts/local-config.md) for
every field and default.

## Projects, checks and delegations

- **Projects**: register an HTTPS Git URL. Core imports it into managed storage
  and freezes the base commit. Configure allowed paths, capabilities and the
  quality profile; revisions and hashes are visible.
Provider-route token and cost limits cap Core model calls. The `max_turns`
field is stored as an operator default for future delegation tooling but is not
enforced by Core or the Worker in this iteration. The explicit Campaign
authorization remains authoritative for Implementer/provider sessions and
cannot be widened by provider settings. Per-session disk quota beyond the
64 MiB per-file limit is not implemented.

- **Actions**: enter the objective, provider/model route, allowed paths and
  typed checks (format, lint, build, test, functional, negative, browser).
  Commands are previewed; verification requires at least one executable check.
- **Delegations**: create revocable scoped grants with paths, capabilities,
  route, risk classes, budgets, concurrency/expiry and cumulative usage.
  Autonomous start is off by default.
- **Lead**: submit a request, assess with the configured model, inspect and
  freeze the plan, then explicitly authorize the Campaign.
- **Campaigns**: inspect Runs/Attempts, provider sessions, the candidate diff,
  independent receipts, Quality Gate, cost and cleanup.

## Persistence and lifecycle

| Command | Effect |
|---|---|
| `podman compose up -d --build` | Start or update; durable volumes retained |
| `podman compose down` | Stop all services; **retains** data/projects/evidence volumes |
| `podman compose down -v` | Destructive: removes volumes. Require explicit operator confirmation |
| `podman compose logs -f core` | Container-scoped logs |
| `podman compose ps` | Service state |

Durable state includes the Core SQLite database, imported projects,
Supervisor workspaces, verifier/reviewer state, provider sessions and the
dedicated engine storage. A restart preserves the Project, Campaign, candidate
and gate; services wait for init material and the runtime bundle marker before
starting, then converge through health checks.

Test installations that accumulated old Campaigns or unresolved model
reservations can use the guarded, backed-up [test-data reset](test-data-reset.md).
It is a development/operator tool, never an install step or automatic cleanup,
and it only resets Core database state.

Upgrading from a pre-owner-label installation can leave managed
`factory-ws-*` volumes with an exact workspace label but no owner label. The
Supervisor's `create_volume` call adopts only that exact workspace identity:
while holding the per-volume lock, the broker re-reads `managed=true`, the exact
workspace label, the absence/emptiness of the owner label and the
active-execution registry, removes the legacy volume through the checked path
and recreates it with the authenticated owner label. Volumes with a different
workspace, an existing owner, a missing managed label or no labels remain `409`
conflicts and are preserved. Legacy execution containers are adopted only
during explicit Supervisor cleanup when a managed container has the matching
workspace volume label and no owner label; reconciliation never sweeps them.

## Deterministic acceptance and browser smoke

The deterministic container journey uses the fixture provider only and never
starts paid inference:

```sh
FACTORY_E2E_KEEP=1 PODMAN_COMPOSE_PROVIDER=/usr/bin/podman-compose \
  python3 scripts/e2e/scenario.py
```

`FACTORY_E2E_KEEP=1` leaves the dedicated `software-factory-e2e` stack running.
For this developer-only browser smoke, open the direct local Office URL:

```sh
FACTORY_OFFICE_URL=http://127.0.0.1:8894 \
CHROMIUM_EXE=/absolute/path/to/chrome \
FACTORY_BROWSER_NO_SANDBOX=1 \
  node scripts/compose-agent-office-smoke.mjs
```

The smoke opens the isolated browser context directly, then inspects real
Implementer/Verifier/Reviewer/Worker participants, reads the recorded
tool-event projection, preserves participant context across reload, opens the
Campaign WorkGraph (empty or populated), and checks document overflow at
1440/834/390 px. It writes evidence under
`/tmp/factory-agent-office-smoke` unless `S4A_BROWSER_EVIDENCE_DIR` is set.
Historical enrollment/session evidence under `docs/evidence/` predates the
local direct-access change and is not current product behavior. Real
Core/Compose browser acceptance for W1 local access remains **NOT_TESTED**;
Tailscale remote HTTPS, mobile-data access, paid inference, independent review
and isolation also remain **NOT_TESTED**.
Tear down the kept stack with:

```sh
FACTORY_E2E_RUN_DIR=<run-root> \
podman compose -p software-factory-e2e -f compose.yaml -f compose.e2e.yaml down -v
```

## Diagnostics

- `podman compose ps` distinguishes created, starting, healthy and exited
  services.
- `podman compose logs <service>` is the first diagnostic.
- Provider containers have a broker-side lifetime reaper and a 64 MiB per-file
  limit. Total engine-volume quota is an open hardening item.
- Core `/health`, `/access/status` and projection endpoints identify
  configuration and authorization state.
- Office shows provider connection status, missing-model status, campaign
  errors, gate outcome and cleanup state.
- A missing or invalid prerequisite should be reported before secondary
  connection refusals; transient startup waits are silent.

## Images and provenance

| Component | Base / version |
|---|---|
| Core, Supervisor, Worker, verifier, reviewer | Debian bookworm-slim; Rust 1.90.0 builder |
| Runtime | `quay.io/podman/stable:v5.8.9` + VFS |
| Office build | Node `22.23.2`, React/Vite pinned by `office/package-lock.json` |
| Provider | Node `22.23.2`, OpenCode `1.18.32`, Codex `0.156.1` |
| OpenSpec validation | Node `22.23.2`, `@fission-ai/openspec@1.16.1` |

Base images are pinned by version tag. Digest pinning is not enforced; record
local image digests for any certification. The provider image is not published;
the bundle volume transfers its root filesystem to the dedicated engine.

## Windows target design (not claimed)

The container provider entrypoint implements the `openai-chat-completions`
adapter (OpenCode server), fails with a clear message for unsupported
`codex-app-server` in-container dispatch, and implements the deterministic
fixture adapter. The Worker fetches the assigned provider route only while the
attempt is `LEASED`, the owning Campaign is `AUTHORIZED`, the Worker holds the
exact lease generation and the authorization deadline has not passed. **Live
OpenCode-in-container inference remains NOT_TESTED**; the fixture path is what
the deterministic E2E exercises. A successful live OpenCode container journey
is part of the pending paid UAT, not a claim of this document.
Containerized Codex stdio is not implemented.

The intended Windows 11 path is Podman Machine on WSL2 running the same Linux
images and the same Compose stack. The browser would reach the published
loopback port through the Podman Machine forwarding behavior. Windows
installation, WSL networking, path translation, SELinux/AppArmor hosts and
multi-arch builds are **NOT_TESTED**. Do not claim Windows support.

## Unsupported / blocked

- Paid live provider UAT without a fresh Product Owner authorization.
- SEC-01 ISOLATED certification or credential confinement.
- Native ChatGPT-authenticated Codex.
- Containerized Codex stdio transport.
- SELinux/AppArmor, Windows, remote deployment and independent security review.

## Optional private Tailscale access

The base Compose command stays loopback-only and does not start Tailscale. To
serve Office over private HTTPS from another tailnet device, first identify the
exact MagicDNS HTTPS origin for the chosen tailnet. The default node name is
`factory-office`; `FACTORY_TAILSCALE_HOSTNAME` can change it. The
`FACTORY_TRUSTED_ORIGINS` value must be an exact origin such as
`https://factory-office.<tailnet>.ts.net`.

The portable config carries the same validated boundary:

```json
"access": {
  "mode": "tailscale",
  "tailscale": {
    "enabled": true,
    "hostname": "factory-office",
    "trustedOrigin": "https://factory-office.<tailnet>.ts.net",
    "authKey": ""
  },
  "remoteAccessToken": ""
}
```

`integrations.tailscale` must repeat the same object. Selecting `tailscale`
requires `enabled: true`, a valid hostname and an exact HTTPS origin for that
host; `authKey` is optional and, if present, is a clear local secret (never
logged). Core never trusts Tailscale identity headers; `deploy/tailscale/serve.json`
keeps `AllowFunnel: false` and proxies private HTTPS 443 only to the isolated
Office Unix socket with no host port and no Core network path. `compose.tailscale.yaml`
sets `FACTORY_ACCESS_MODE=tailscale` and passes the same origin to Core.
Commands to validate the config and render the overlay without starting it:

```sh
./factory config validate ./factory.local.json
podman compose -f compose.yaml -f compose.tailscale.yaml config --quiet
```

Create or update a local `.env` file (do not commit it) with the exact origin
when using the Compose overlay environment override (env overrides config):

```dotenv
FACTORY_ACCESS_MODE=tailscale
FACTORY_TRUSTED_ORIGINS=https://factory-office.<tailnet>.ts.net
FACTORY_TAILSCALE_ORIGIN=https://factory-office.<tailnet>.ts.net
FACTORY_TAILSCALE_HOSTNAME=factory-office
```

Then start the optional overlay:

```sh
podman compose -f compose.yaml -f compose.tailscale.yaml up -d --build
```

On first start, inspect only the Tailscale service logs for its account approval
URL and complete the one-time browser approval:

```sh
podman compose -f compose.yaml -f compose.tailscale.yaml logs -f tailscale
```

Before HTTPS Serve can issue a certificate, enable MagicDNS and HTTPS
certificates on the tailnet's **DNS** page in the Tailscale administration
console and accept its disclosure. Certificate Transparency makes the selected
machine name and tailnet DNS name publicly visible; choose a non-sensitive
machine name before enabling it. Once the node is authenticated and Serve is
active, open the exact HTTPS origin from a phone with the Tailscale app
connected to the same tailnet. Tailnet membership is the private remote-access
boundary; no Factory enrollment or device session is required or trusted.

The overlay uses the pinned official Tailscale image, userspace networking,
a persistent `factory-tailscale-state` volume, and private Tailscale Serve on
HTTPS 443. Factory adds no login, enrollment, session cookie or trusted
Tailscale identity header: Office opens directly through the exact private
HTTPS origin. An optional `authKey` may be supplied by the Owner out of band
for unattended node enrollment; interactive node login remains the default.
`FACTORY_ACCESS_MODE`, origin and hostname environment variables override the
stored portable config at runtime. Tailscale joins only its outbound `factory-tailscale-uplink`
network; it shares no network with Core and cannot reach any Core TCP listener.
Every bridge network sets `isolate=true`; the control network is non-internal
with `no_default_route=true` because Netavark does not isolate `internal`
bridges, preserving egress denial for control-only roles.
It does not mount a host runtime socket, join the Factory control/egress
networks, publish its own host port, configure Funnel, or pass
Factory/provider credentials to Tailscale. Core keeps its existing `127.0.0.1`
publication for local access and recovery.
Core's full control listener binds only the `core-control` (factory-control)
and `core-egress` (factory-egress) network aliases. Supervisor, Worker,
verifier, reviewer and OpenSpec control-plane clients therefore set
`FACTORY_CORE_URL=http://core-control:8765`. They must never use the plain
`core` service name, which is attached to both networks and can resolve to an
address where the control listener is not bound; the Compose policy check
rejects that regression. Tailscale Serve forwards
only to Core's restricted Office listener through the dedicated
`factory-office-socket` Unix domain socket volume, mounted read-only in
Tailscale. The listener omits Worker, Supervisor, verifier, reviewer, and
Quality Gate role/control routes; the socket is not published on the host.
Because Core has no network path to Tailscale, `/access/status` reports the
private endpoint as `CONFIGURED` rather than claiming live Serve connectivity;
open the exact HTTPS origin to confirm it. Tailscale's sanitized `/healthz`
endpoint is not probed by Core and has no host publication. Metrics are
disabled.

To disable the overlay, stop it with the same two Compose files. This keeps the
node identity volume:

```sh
podman compose -f compose.yaml -f compose.tailscale.yaml down
```

The node can be removed from the tailnet in the Tailscale admin console; remove
`factory-tailscale-state` only after revoking that node. Historical Tailscale evidence at candidate `e17eb80` covered the private Serve
isolated-socket topology and denial of control routes; Factory login/session
behavior from that evidence is superseded by ADR-0051. Re-verification of
local-direct plus private Serve without login remains **NOT_TESTED** until an
operator records device-level host evidence; config validation and Compose
rendering tests do not prove live Tailscale connectivity.
Mobile-data access from a phone remains **USER_PENDING**; independent review
and deployment remain **NOT_TESTED**. Do not infer them from Compose rendering
or a browser mock.
