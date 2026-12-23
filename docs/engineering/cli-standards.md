# CLI parsing and command contracts

**Status:** normative for command-line surfaces. Read with [automation standards](automation-standards.md) and [Rust standards](rust-standards.md).

## `factory-cli`

`factory-cli` uses `clap` 4.6.9 with default features disabled
(`std`, `help`, `usage`, `error-context`; no color, no derive). It owns the host
lifecycle commands (`open`, `doctor [--json]`, `start`, `stop [--purge]`,
`logs`, `status`) and the explicit `NOT_IMPLEMENTED` lifecycle placeholders
(`install`, `restart`, `update`, `dev`).

`factory` also builds the Windows-targeted `factory-launcher` binary from the
same crate. Its portable policy/command logic lives in the `factory_cli` library
(`path_policy`, `secret_boundary`, `windows_launcher`, `report`, `command`,
`text`) and is compiled and unit-tested on Linux with injectable command
execution; only the real Windows process runner and entrypoint are
`#[cfg(windows)]`.

`open` validates the loopback `FACTORY_CORE_URL`, requires Core `/health` HTTP
200, then invokes the platform browser opener (`wslview`/`explorer.exe` under
WSL2, `xdg-open` on Linux, `open` on macOS). It does not mutate container state
and prints the URL if no opener is available. A failed health check exits
non-zero without opening a browser.

`doctor [--json]` is a fail-closed, read-only preflight. Human output preserves
the `PASS`/`FAIL`/`BLOCKED` line format and final `doctor: PASS`/`FAIL` summary;
`--json` emits a bounded `factory.doctor.v1` document with `result`,
`required_failures` and `checks[{state,name,detail,required}]`. It checks:
WSL2 kernel/host context; workspace path policy (working directory, project
roots, Supervisor workspace/state roots, symlinks, overlaps); loopback Core URL
and container publication policy (generated arguments, plus read-only container
inspect of network mode, port bindings and mounts when a container exists);
Core model and Worker provider private env allowlists; token file permissions and
runtime log token leaks; argv/environment secret boundaries; Podman
executable/rootless/Compose; OCI image presence and resolved `sha256` digest;
host runtime binaries when host execution is enabled; and Core health. It never
runs container/machine create/start/stop/remove commands and never prints secret
values.

`factory-launcher` preflight covers WSL2 distribution/version, Podman Machine
existence/WSL2 backend/running state/rootless/Compose, cwd translation only for
`\\wsl.localhost\<distro>\...` or `\\wsl$\<distro>\...` inside WSL2 ext4,
`wsl.exe -d <distro> --cd <linux-path> --exec <factory-bin> <args...>` invocation,
stdio streaming, exit-code propagation, secret-argument rejection and an
allowlisted child environment. Regular commands may start an existing stopped
Podman Machine; `doctor` is check-only. `factory-launcher doctor [--json]` runs
checks then invokes/merges the Linux `factory doctor`. No real Windows host run
is claimed; see `docs/operations/windows-podman-machine.md`.

The parser preserves the existing caller contract:

- `factory --help`, `factory -h` and `factory help` print the same help text.
- No arguments prints help and exits `0`.
- Usage errors exit `2` and keep the existing caller-facing messages
  (`unknown command '<x>'; run 'factory --help'`, `unexpected argument '<x>';
  run 'factory --help'`, `unexpected argument '<x>' for 'factory stop'; usage:
  factory stop [--purge]`, `duplicate option '--purge'`). Secret-looking
  argument values are redacted as `<redacted>` in these messages.
- `NOT_IMPLEMENTED` commands still exit `2` with the same message.
- Trailing arguments after a help form are rejected rather than ignored.
- `doctor` accepts only the optional `--json` flag; `open` accepts no extra
  arguments.

`clap` is a `factory-cli` dependency only. It does not add a product runtime
service, change the Compose topology or grant any capability. Help text,
exit-code and message parity are covered by unit tests in
`factory-cli/src/args.rs`; changing those strings is a caller-visible contract
change and needs an explicit decision.

## Native binaries

The native binaries are separate operational tools, not the host lifecycle CLI.
Their argument parsing is not moved to `clap` in this delivery:

| Binary | Current shape |
|---|---|
| `factory-core` | long-lived service; **prohibited for this author's multi-file change** |
| `factory-worker`, `factory-supervisor`, `factory-verifier`, `factory-reviewer` | service/role entrypoints with environment-driven configuration and some subcommands |
| `factory-provider-probe`, `factory-provider-smoke`, `factory-provider-bridge` | probe/bridge entrypoints |
| `factory-dependency-acquire`, `factory-dependency-egress-proxy` | dependency-acquisition tooling |
| `factory-repo-hygiene`, `factory-architecture-check` | repository engineering tools |
| `factory-browser`, `factory-browser-fixture`, `factory-tool-gateway`, `factory-s4d-evaluate`, `factory-compose-init` | bounded tools/fixtures |

Any migration of those binaries to `clap` is registered for Root coordination
before code is written. It must preserve their exact exit codes, machine-readable
output shapes and fixture usage. `native/src/bin/core.rs` is out of scope for
this change.

## Rules

- A CLI option must map to an existing authenticated Core operation or a real
  local action. Never add a decorative flag.
- Do not print secrets, tokens, raw prompts or unredacted environment values.
- Do not add a host-only runtime dependency to the installed product.
- Keep `--help` and error messages stable unless the change explicitly versions
  the caller contract.
