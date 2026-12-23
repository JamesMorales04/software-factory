# Windows 11 with Podman Machine

**Status:** Target design from [ADR-0019](../architecture/decisions/ADR-0019-container-first-cross-platform.md). W9 implemented the Windows launcher logic, WSL2 ext4 path policy, unified `factory open`/`factory doctor [--json]` preflight and cross-platform deterministic tests (injected command runners, no Windows/Podman needed). No Windows 11 host, WSL2 distribution, Podman Machine or Windows launcher execution has been exercised. Every real-host Windows claim in this guide remains `NOT_TESTED`; Windows host verification is `BLOCKED` until a real host is available. Implemented code is not a support statement, deployment certificate or `LEVEL E` claim.

## Scope

This guide describes the intended Windows 11 developer and runtime shape:

- Podman Machine backed by WSL2;
- the same Linux application runtime images used on Linux;
- the Rust `factory` binary and trusted Sandbox Supervisor inside the WSL2 Linux environment;
- a small Rust Windows launcher that starts/attaches to WSL2 and invokes the Linux CLI;
- no Windows-native Core, Worker, Supervisor, provider server or duplicate execution engine.

It does not cover Windows 10, Windows Server, Hyper-V-only Podman, Windows containers, Docker Desktop as the reference runtime, or a public production service. Linux details are in [Linux deployment direction](linux-deployment.md).

## Current status

Code implementation and real-host verification are tracked separately:

| Item | Status | Notes |
|---|---|---|
| Windows 11 + WSL2 + Podman Machine topology | `SUPPORTED` target; `NOT_TESTED`; verification `BLOCKED` | No Windows host was available |
| Same Linux application runtime image on Windows and Linux | `NOT_TESTED` | No image was built, published or run on Windows |
| Windows launcher | `IMPLEMENTED` code; `NOT_TESTED` on real Windows | `factory-cli/src/bin/factory-launcher.rs` with portable `factory-cli/src/windows_launcher.rs`; deterministic cross-platform tests with injected runner |
| WSL2 path policy enforcement | `IMPLEMENTED` code; `NOT_TESTED` on real Windows | `factory-cli/src/path_policy.rs` wired into launcher, doctor, `start`/config validation; unit/integration tested including symlinks and overlapping roots |
| Supervisor process in WSL2 | `NOT_TESTED` | `factory start` can manage it on Linux; Windows/WSL acceptance is not run |
| Unified `factory` CLI and `factory doctor` | `IMPLEMENTED` Linux/WSL2 lifecycle subset plus `open` and `doctor [--json]`; `NOT_TESTED` on Windows host | Windows launcher preflight checks WSL2/Podman Machine then invokes the Linux CLI; real host blocked |
| Windows container E2E | `NOT_TESTED` | Nothing was started |
| Independent verification | None (`BLOCKED` for Windows host) | No independent verifier ran this topology |

Deterministic evidence for the implemented code is in
[`docs/evidence/core-w9-windows-2026-12-23.json`](../evidence/core-w9-windows-2026-12-23.json).
That record is implementer self-test only and does not satisfy the host
verification obligations below.

## Target topology

```text
Windows 11 host
├── small Windows launcher (factory-launcher.exe; IMPLEMENTED code, NOT_TESTED host)
│   ├── checks WSL2 distribution and Podman Machine (WSL2 backend, rootless)
│   ├── invokes the Linux factory binary through wsl.exe
│   ├── translates display paths only when inside WSL2 ext4
│   └── streams output and returns the exit status
└── WSL2 Linux environment (ext4 filesystem)
    ├── factory CLI (host-native inside Linux; lifecycle subset implemented,
    │                WSL2 execution NOT_TESTED)
    ├── systemd --user / Quadlet for persistent trusted services (NOT_IMPLEMENTED)
    ├── trusted Sandbox Supervisor (LEVEL B Linux process)
    ├── trusted provider server (own credentials only)
    └── rootless Podman via Podman Machine
        ├── application runtime containers (LEVEL C packaging)
        └── ephemeral execution sandboxes (LEVEL D candidate)
```

The Windows process is a launcher, not a controller. It owns no Factory authority, scheduling, budgets, workspace allocation, provider session, credential store or quality decision. A Windows-native Core or Worker is explicitly out of scope and the launcher never falls back to one.

The Supervisor runs as a Linux process inside WSL2. The initial implementation target is the WSL2 Factory distribution that hosts the Linux CLI; running the Supervisor inside the Podman Machine Linux environment is an alternative topology that requires its own placement assessment. Neither choice is verified on Windows. What is forbidden is running the Supervisor as a Windows service or process.

WSL2 provides a VM boundary around the Linux environment, but it is not thereby a certified Factory isolation boundary. Containers inside Podman Machine still share the Linux kernel, and no `LEVEL E` claim follows.

## Podman Machine requirements

- Use Podman Machine with the WSL2 backend and rootless Podman. The launcher
  implementation requires the machine JSON to report a `wsl`/`wsl2` backend,
  requires a running state (starting an existing stopped machine only outside
  `doctor`), requires `podman info` to report rootless `true` and rejects a
  rootful machine.
- Use the same digest-pinned `linux/amd64` application runtime images as Linux. Do not build a Windows-native image or a second image family for Windows.
- Keep the Linux runtime, provider servers and Supervisor inside WSL2. Do not create a Windows-native provider bridge that exposes credentials or tool execution outside Linux.
- Use systemd user services and Quadlet for persistent trusted services inside the Linux environment. If the chosen distribution does not provide a working systemd user session, that lifecycle topology is `NOT_TESTED` and requires a separate assessment.
- Do not use Windows containers, a Windows Docker daemon, host networking, a host Podman/Docker socket mount or privileged containers as a shortcut.
- Do not assume that Podman Machine startup, port forwarding, machine networking, cgroup limits or cleanup behave identically to a Linux host. Each is `NOT_TESTED`.
- The launcher never initializes a missing machine automatically; `podman machine init` remains operator work.

No specific Podman Machine version, WSL version or Windows build is approved by this guide. The exact combinations must be recorded and tested before a support claim.

## Host path and workspace policy

Windows and Linux path semantics are not interchangeable. A mounted path succeeding is not evidence that it is a safe Factory workspace.

| Use | Path shape | Code status | Real WSL2 host |
|---|---|---|---|
| Linux workspace inside WSL2 ext4 | `/home/<user>/src/software-factory` inside the distribution | `IMPLEMENTED` in `path_policy`; unit/integration tested | `NOT_TESTED` |
| Windows view of the same WSL2 path | `\\wsl.localhost\<Distro>\home\<user>\src\software-factory` | Display/translation implemented and tested; execution path remains Linux | `NOT_TESTED` |
| Windows drive | `C:\...`, `\\?\C:\...` | Rejected lexically by `path_policy`; tested | `NOT_TESTED` |
| Windows drive mounted into Linux | `/mnt/c/...` (and `/mnt/wsl`, Docker Desktop host mounts) | Rejected by `path_policy`; tested | `NOT_TESTED` |
| Windows user profile | `C:\Users\<user>\...`, `/mnt/c/Users/...`, `AppData` | Rejected; never a host HOME mount | `NOT_TESTED` |
| Synchronized or network folder | OneDrive, mapped drive, UNC share | Rejected; tested | `NOT_TESTED` |
| Unsafe symlink | A path that resolves outside the approved Factory root or into a rejected mount/system path | Rejected via canonicalization including dangling ancestors; tested on Linux filesystem | `NOT_TESTED` on WSL2 |

Factory's intended behavior is:

- choose a canonical Linux workspace root inside WSL2 ext4;
- materialize one workspace per Attempt under a Factory-owned root;
- record ownership and lifetime before execution;
- reject `C:\`, `/mnt/c`, host HOME, Windows profiles, network shares, unsafe symlinks and overlapping roots;
- clean the workspace and reconcile orphans after success, failure, cancellation or crash;
- never reuse a mutable workspace across Attempts or projects.

The W9 code implements deterministic path validation
(`factory-cli::path_policy`), Windows-display-to-WSL translation and disjoint
root validation; it is used by the launcher, `factory doctor`, `start` and
config validation (`FACTORY_PROJECT_ROOTS`, token/managed-env paths, Supervisor
workspace/state roots). Per-Attempt materialization, ownership/cleanup and
crash reconciliation remain the existing Supervisor implementation and are not
verified on Windows; the existing Rust worktree allocator is not this policy.

The Windows launcher does not translate `C:\...` into `/mnt/c/...` or pass a Windows drive into a container. It may display a Windows path for user convenience only (`to_windows_display_path` is display-only).

Do not use Podman Desktop or Docker Desktop file sharing to inject `C:\` into a Linux container as the Factory workspace. That configuration is rejected even if the runtime permits it.

## Windows launcher

The launcher is deliberately small. The Windows-targeted binary is
`factory-cli/src/bin/factory-launcher.rs`; policy and command construction live
in the cross-platform `factory-cli::windows_launcher` module with an injectable
command runner. `factory.ps1` is a thin wrapper that locates and invokes it.

It may:

- check that the required WSL2 distribution exists and is running as WSL version 2;
- start or verify the Podman Machine;
- invoke the Linux `factory` binary with arguments and the caller's working directory mapped to a WSL path only when that path is inside WSL2 ext4;
- stream stdout/stderr and return the exit code;
- open logs or diagnostics locations without reading secrets.

It must not:

- implement Core, Worker, scheduling, authorization, budgets, workspace allocation, quality or delivery logic;
- hold provider, GitHub, Core or Worker credentials;
- persist provider authentication or copy Windows credential stores into Linux;
- pass secrets on the command line where process inspection can read them;
- expose Windows drives, WSL interop or a Windows shell to untrusted execution;
- silently fall back to a Windows-native process or host networking when WSL2 or Podman fails.

Implemented behavior (`IMPLEMENTED` code; deterministic cross-platform tests; real
Windows host `NOT_TESTED`):

- Launcher options: `--distro <name>` (or `FACTORY_WSL_DISTRO`, required),
  `--machine <name>` (default `podman-machine-default` or
  `FACTORY_PODMAN_MACHINE`) and `--factory-bin <path>` (default
  `/usr/local/bin/factory` or `FACTORY_WSL_FACTORY_BIN`). Options precede the
  factory command; `--` ends launcher options.
- WSL2 preflight runs `wsl.exe --list --verbose`, decodes UTF-16LE/UTF-8 output,
  finds the configured distribution and requires version `2`. Regular commands
  verify execution with `wsl.exe -d <distro> --exec /bin/true`; `doctor` is
  check-only and requires the distribution to already be running.
- Podman Machine preflight runs `podman --version`, `podman machine ls --format
  json`, requires the machine to exist with a `wsl`/`wsl2` backend, runs
  `podman machine start <name>` only for regular commands when stopped and
  re-verifies the state, checks rootless with
  `podman info --format "{{.Host.Security.Rootless}}"` (and rejects
  `Rootful: true`) and checks `podman compose version`.
- The caller working directory must be a `\\wsl.localhost\<distro>\...` or
  `\\wsl$\<distro>\...` display path for the configured distribution and pass
  the WSL2 ext4 policy. Drive paths, verbatim `\\?\`, UNC/OneDrive/profile paths
  and `/mnt/<drive>` translations fail before any WSL execution.
- The Linux CLI is invoked as
  `wsl.exe -d <distro> --cd <linux-path> --exec <factory-bin> <args...>` with
  inherited stdio and the Linux exit code propagated unchanged.
- Credential-looking launcher arguments (for example `--token=...` or
  `NAME=secret`) are rejected with the value redacted. The Windows child
  environment is cleared and only an allowlist (`PATH`, `SystemRoot`,
  `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP`, `TMP`, `PROGRAMFILES`,
  `PROGRAMFILES(X86)`, `PROGRAMDATA`, `ComSpec`, `PATHEXT`, `SystemDrive`,
  `HOMEDRIVE`, `HOMEPATH`, `WINDIR`) is forwarded; `WSLENV` and Factory/provider
  secrets are not forwarded.
- `factory-launcher doctor [--json]` runs the Windows preflight check-only and,
  only when it passes, invokes the Linux `factory doctor`; `--json` merges the
  Windows and Linux checks into one bounded JSON document.
- No Windows-native Factory process, host networking, runtime socket or Windows
  container fallback is implemented.

The Windows launcher implementation language is Rust. A second .NET, PowerShell
or Node controller is not implied. `factory.ps1` contains no launcher decisions,
container/compose logic or secrets.

## Networking

Four loopback scopes are distinct and must not be conflated:

1. Windows host loopback;
2. WSL2 Linux loopback;
3. Podman Machine VM loopback;
4. container loopback.

Rules:

- Do not use host networking, host PID/IPC namespaces, privileged containers or a runtime socket mount. Do not assume WSL2 mirrored networking or automatic Windows `localhost` forwarding.
- Do not assume that `localhost` in Windows reaches a service in WSL2 or a container. Do not assume that a service bound to `127.0.0.1` inside a container is reachable through a published port.
- Expose a service only through an explicit, authenticated endpoint. The default intended publication is Windows loopback only, after verifying Podman Machine port forwarding.
- Do not publish a Factory API to the LAN, a corporate network or a public interface by default. Do not add a Windows Defender Firewall rule for broad access as a convenience.
- Untrusted sandboxes use default-deny egress where practical, with explicit destinations. They must not reach Core, SQLite, provider control ports, the Windows host, the host LAN or metadata services.
- Disable or avoid WSL interop and Windows drive access for untrusted execution. A container must not invoke Windows binaries or read Windows user files.

Containerized Core exposure requires explicit `FACTORY_CONTAINER_MODE=1` and loopback publication. The Linux `factory start` path publishes only `127.0.0.1:<port>`, uses `--network=podman`, drops capabilities, sets `no-new-privileges`, uses a read-only root and mounts no runtime socket; `factory doctor` audits the generated arguments and, when a container exists, inspects its network mode, port bindings and mounts read-only. Windows port forwarding, firewall behavior and loopback reachability are `NOT_TESTED`.

## Credentials

- Do not mount or copy `C:\Users\<user>`, the Windows HOME equivalent, SSH keys, cloud configuration, GitHub configuration, provider authentication directories or Windows Credential Manager material into WSL2 or a container.
- Do not automatically bridge Windows Credential Manager, DPAPI, Windows Hello or browser sessions into the Linux runtime.
- Do not put tokens in launcher arguments, scripts, environment dumps, logs, `devcontainer.json`, image layers or repository files.
- Provider authentication belongs to the trusted Linux provider server inside WSL2. It stays outside untrusted execution.
- Application runtime credentials are scoped to one service and injected at runtime. The mechanism is `NOT_IMPLEMENTED`.
- Untrusted sandboxes receive no credentials, no Windows drives and no WSL interop. If a task requires a credential, it is `BLOCKED` rather than run in a credential-bearing sandbox.

Implemented secret-boundary code (`IMPLEMENTED`; real Windows host
`NOT_TESTED`):

- The Windows launcher clears inherited environment variables, forwards only
  the allowlist above and rejects credential-like arguments without printing
  values.
- CLI usage errors redact secret-bearing arguments such as `--token=...`.
- `factory doctor` fails closed when secret-looking process environment variable
  names are set, when secret-looking arguments are present, when the token file
  is a symlink/non-private/invalid `0600` file, or when runtime supervisor/worker
  logs contain a token value. Diagnostics name keys/flags only, never values.
- `FACTORY_CORE_MODEL_ENV_FILE` and `FACTORY_PROVIDER_ENV_FILE` remain the only
  route-secret sources and keep their strict `0600`, non-symlink, allowlisted
  `KEY=VALUE` validation from `managed_env`; their paths are also checked against
  the WSL2 ext4/mount policy.

## CLI lifecycle

There is one Rust `factory` CLI. On Windows:

- the Linux binary is the single implementation;
- the Windows launcher invokes it through WSL2;
- `factory doctor` is the fail-closed preflight for WSL2 (kernel check when run under WSL, Windows launcher preflight via `factory-launcher doctor`), Podman Machine, rootless mode, Compose availability, path policy, image/digest, loopback publication policy, host runtime binaries, secret boundaries and toolchain/runtime availability;
- `factory open` verifies Core health and opens the loopback Office/Core origin;
- `factory` fails closed if WSL2, Podman Machine, a safe workspace or a required credential boundary is unavailable.

Implemented Linux/WSL2 commands: `open`, `doctor [--json]`, `start`, `status`,
`logs`, `stop [--purge]`. `install`, `restart`, `update` and `dev` remain
`NOT_IMPLEMENTED` placeholders. `factory doctor` is read-only: it never creates,
starts, stops or removes containers or Podman Machines (the launcher uses
`podman machine start` only for regular commands outside `doctor`). The Windows
launcher and WSL2 integration are implemented in code and deterministic-tested,
but no real Windows command has been executed.

## Setup checklist

Commands below are illustrative operator steps. None is a Factory command, none
is automated, and none was run on Windows.

| Procedure | Status | Notes |
|---|---|---|
| `wsl --install -d <Distro>` | `NOT_IMPLEMENTED` as Factory automation; `NOT_TESTED` | Windows/WSL setup is operator work |
| `podman machine init` | `NOT_IMPLEMENTED` as Factory automation; `NOT_TESTED` | Must use the WSL2 backend; exact options unverified; launcher refuses a missing machine |
| `podman machine start` | Launcher starts an existing stopped machine for regular commands (code `IMPLEMENTED`; host `NOT_TESTED`) | `doctor` never starts it |
| `wsl.exe -d <Distro> --exec /usr/local/bin/factory doctor` | Command shape constructed by `factory-launcher` (code `IMPLEMENTED`; host `NOT_TESTED`) | `factory.ps1` is a thin wrapper around `factory-launcher.exe` |
| `factory doctor` / `factory doctor --json` | `IMPLEMENTED` for Linux/WSL2; host `NOT_TESTED` | Read-only fail-closed preflight with bounded structured JSON |
| `factory open` | `IMPLEMENTED` for Linux/WSL2; host `NOT_TESTED` | Verifies Core health then invokes `wslview`/`explorer.exe`, `xdg-open` or `open` |
| `factory <subcommand>` | Implemented subset: `open`, `doctor`, `start`, `status`, `logs`, `stop`; others `NOT_IMPLEMENTED` | Real Windows execution `NOT_TESTED` |

Every inline `factory` or `factory doctor` reference in this guide is the unified
Rust CLI; real Windows execution remains `NOT_TESTED`.

Intended order, without a claim that it works:

1. Install WSL2 and a Linux distribution.
2. Install Podman Machine with the WSL2 backend and confirm rootless Podman inside the Linux environment.
3. Clone the repository inside WSL2 ext4. Do not clone to `C:\` or `/mnt/c`.
4. Open the WSL2 folder with a Development Containers-capable editor or the Dev Containers CLI. The workspace folder is `/workspaces/software-factory`.
5. Build the development image and run the repository gates from [Container-first development](../engineering/container-first-development.md).
6. Build `factory-launcher.exe` on Windows, open a folder under `\\wsl.localhost\<Distro>\...`, set `FACTORY_WSL_DISTRO=<Distro>` (or pass `--distro`), and run `factory.ps1 doctor`; it must fail closed on any error.

## Verification obligations

Windows must not be described as implemented, verified or production-ready until all of the following are exercised on a recorded Windows 11 host and exact candidate:

1. Record the Windows build, WSL version, Linux distribution, Podman Machine version and rootless status.
2. Start the launcher and Linux `factory` binary; verify argument mapping, exit codes and failure behavior.
3. Confirm that `C:\`, `\\?\C:\`, `/mnt/c`, Windows profiles, OneDrive, network shares and unsafe symlinks are rejected without fallback.
4. Build and run the same image digest used on Linux; record any architecture or runtime difference.
5. Prove an authenticated service is reachable only through the intended loopback publication, and that Windows, WSL2, Podman Machine and container loopbacks are not conflated.
6. Prove untrusted execution has no provider, GitHub, Core or Worker credentials, no Windows drives, no WSL interop and no unintended egress.
7. Crash, restart and reconcile the launcher, Podman Machine and sandbox; verify no orphaned process, container or workspace is left behind.
8. Repeat the journeys with an independent verifier on the frozen candidate before `INDEPENDENTLY_VERIFIED`.

Cross-platform deterministic tests already cover the decision logic in items
2–3 and parts of 5–6 with injected command runners and filesystem fixtures.
That coverage does not replace any of the host obligations above; all remain
`BLOCKED` until a Windows 11 host is available.

## Non-claims

This guide does not claim:

- that Windows 11 is supported or that any Windows journey works on a real host;
- that WSL2 or Podman Machine is installed, configured or rootless on any host;
- that the same image runs on Windows;
- that the Windows launcher or `factory` CLI has been compiled for or executed on Windows (portable modules are compiled/unit-tested on Linux and the launcher has a `#[cfg(windows)]` entry, but no Windows target run was recorded);
- that a WSL2 VM or container is an isolation boundary or that credentials are confined;
- that a Windows container E2E journey passed;
- that Windows port forwarding, firewall behavior or loopback reachability is known;
- that any independent verification occurred;
- that any `LEVEL E` isolation or production deployment claim follows from the path policy or doctor preflight.

Those remain `NOT_TESTED`, `BLOCKED` or `NOT_IMPLEMENTED` as stated above.

## Container-native PowerShell launcher (thin wrapper, NOT_TESTED)

`factory.ps1` at the repository root is now a thin PowerShell wrapper around
`factory-launcher.exe` (or `FACTORY_LAUNCHER_BIN`). It forwards all arguments,
transports the current filesystem path through `FACTORY_LAUNCHER_WINDOWS_CWD`
for the Rust launcher to validate/translate, returns the launcher exit code and
contains no container logic, policy duplication or credentials. It has not been
exercised on a real Windows 11/Podman Machine host; Windows verification
remains `NOT_TESTED`.
