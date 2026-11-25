# Action — Podman adapter and private engine API boundary

**Status:** proposed review boundary. The current branch is not authorized for a
runtime cutover or merge. The broker uses the typed API only for preflight and
volume/container/image existence. Every forced removal remains on the local CLI:
the Podman 5.8.9 Docker-compatible volume handler ignores `force` for volumes
that still have containers and returns 409, while `podman volume rm --force`
removes those containers first. Creation, copy, container/network operations
and all removals remain CLI until typed parity, Compose acceptance and
independent review pass on an exact candidate.

## Scope

Start a private Podman API service inside the existing `runtime` container,
discover its root-owned Unix socket automatically, and use a typed client for
broker preflight (`version`/`info`) and existence checks. Forced removal stays on
the existing local CLI interface with exact `volume rm --force` parity. Creation,
copy, container removal and network operations also remain CLI; later slices may
migrate them only with proven parity. The broker remains the only external
execution API.

No host Podman/Docker socket, host networking, privileged mode, host path,
rootful fallback, Docker fallback, TCP/SSH endpoint, new image or new authority
is introduced. The engine socket is created inside the runtime container only.

## Runtime ownership decision

The runtime entrypoint already requires `id -u == 0` inside the rootless outer
container. The broker therefore runs as root in that container, and the private
`/run/podman` directory and `podman.sock` are root-owned with mode `0700`.
`podman_adapter::discover` requires `metadata.uid() == geteuid()` and rejects
group/other permission bits on both the socket and its immediate parent. This is
compatible with the root broker. If a future runtime changes the broker user,
the entrypoint must create/chown the directory and socket to that uid or fail
closed; it must not grant host access.

`compose.yaml` mounts `/run` as tmpfs, so the entrypoint creates `/run/podman`
with `0700` at startup; a Containerfile-only directory would be masked.

## Paths

| Path | Change in this slice |
|---|---|
| `native/src/podman_adapter.rs` | Fail-closed discovery/validation plus typed `PodmanEngine` `version`, native `/libpod/info` and volume/container/image existence over the private Unix socket. Calls are bounded, image references are validated before path interpolation and `EngineApi` exposes only these narrow read-only operations to the broker. |
| `native/src/bin/runtime_broker.rs` | Connects the typed engine once at startup; preflight and volume/container/image existence checks use the typed API. All forced removals, creation, copy and network operations remain CLI over the same local engine. |
| `deploy/runtime-entrypoint.sh` | Start `podman system service` on `unix:///run/podman/podman.sock`, wait for readiness, set `CONTAINER_HOST`, fail closed, run the broker as a supervised child, forward termination, reap both children and stop the service if either exits. No `exec` that would lose cleanup. |
| `deploy/Containerfile.runtime` | Create `/run/podman` with `0700`; update the “socket never created” comment. |
| `compose.yaml` | No topology, network, mount, privilege or published-port change. |
| Tests/fixtures | Discovery negatives, owner/mode and foreign-owner simulation, fake Unix-socket API for version/info and typed existence with exact request-line assertions (no query/fragment), non-responsive and non-existence-404 cases, in-memory 200/404/500 engine double, a source guard proving `EngineApi` has no volume removal, and CLI-parity tests proving forced removal issues `volume rm --force`. Cache eviction is tested separately for CLI failure, CLI success plus API `Present`, and CLI success plus API `Absent`. Compose lifecycle/reconciliation/no-host-socket acceptance remains pending. |

## Acceptance criteria

1. Discovery rejects Docker, TCP/SSH, relative/traversal paths, symlinked
   ancestors, rootful `/run/podman/podman.sock` outside container mode,
   `/var/run/docker.sock`, `/run/docker.sock`, non-sockets, foreign owners and
   non-private socket/parent modes. A fake private API must prove typed
   `version`/`info`, malformed/non-Podman responses and unavailable endpoints.
2. Broker preflight fails closed if the private API is unavailable; it never
   falls back to a host socket, Docker or the rootful path. The entrypoint
   remains alive as supervisor, reaps both children and propagates termination;
   a service or broker death stops the pair within a bounded interval.
3. Typed `version`/`info` preserve the existing rootful-in-rootless check.
4. No new host socket/network/privilege/image/stack is introduced; the socket is
   never published or mounted into another container.
5. Remaining resource-operation migration to the typed API, cancellation,
   reconciliation and Compose lifecycle evidence follow before full cutover;
   forced removal stays CLI until a typed path preserves Podman's
   container-first cascade.
6. Independent review on the exact candidate before merge.

## Preflight info shape

Preflight reads `/v{serverApiVersion}/libpod/info`, a fixed narrow path built
from the API version reported by the engine's `/version` response. The native
libpod document reports engine rootless state at `host.security.rootless`, which
is the shape the broker enforces. The Docker-compatible `/info` endpoint reports
`Rootless` as a top-level field that bollard's typed `SystemInfo` does not model;
reading only that endpoint would drop the flag and fail closed incorrectly. The
libpod call uses the same private Unix socket, a 10-second timeout, a 1 MiB body
bound and a `major.minor` API version whose parts are limited to four digits and
parsed as `u16` (major 1–9, minor ≤ 999). The in-memory broker double models
this libpod shape, and fake-socket tests cover `rootless=false`, `rootless=true`,
the exact request line, non-2xx responses, an unresponsive endpoint and an
oversized body.

## 404 and request-shape limitation

For an existence check, a 404 is interpreted as absent only on the exact
resource route the client issues (`/volumes/<name>`, `/containers/<name>/json`,
`/images/<name>/json`). The fake-API tests assert those request lines verbatim,
so this branch cannot silently switch to another route. Bollard 0.21 on the
Unix socket does not put the negotiated API version in the request path; the
version is a client setting. A 404 to a non-existence endpoint such as
`/version` is covered as a typed error. Runtime validation of the version
response is deliberately not enforced because Podman may negotiate a
compatible but different API version; the configured version is exposed and
used by the client. The residual ambiguity — a future server returning 404 for
a different reason on the same expected route, or a version mismatch — is an
accepted risk for the current read-only existence checks and remains
`NOT_TESTED` against a real Podman 5.8.9 engine.

Image references are validated against a narrow Docker-reference alphabet
before they are interpolated into the inspect path; empty references, `..`
segments, leading `/`, whitespace and query/fragment characters are rejected
with a typed error. Every typed call, including inspect body reads, is bounded
by a 10-second timeout.

## Current blocker

The broker uses the typed API for preflight and existence checks, with
deterministic fake-API and broker policy tests. All forced removals, container
creation/removal, copy and network operations still use the local CLI. Forced
volume removal deliberately remains CLI: the Podman 5.8.9 Docker-compatible
handler returns 409 for a volume that still has containers because it ignores
`force`, while the CLI removes containers first. Compose lifecycle,
reconciliation and end-to-end evidence remain unproven, so this branch must not
be described as a completed Podman cutover.
