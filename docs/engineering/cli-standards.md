# CLI parsing and command contracts

**Status:** normative for command-line surfaces. Read with [automation standards](automation-standards.md) and [Rust standards](rust-standards.md).

## `factory-cli`

`factory-cli` uses `clap` 4.6.9 with default features disabled
(`std`, `help`, `usage`, `error-context`; no color, no derive). It owns the host
lifecycle commands (`doctor`, `start`, `stop [--purge]`, `logs`, `status`) and
the explicit `NOT_IMPLEMENTED` lifecycle placeholders (`install`, `restart`,
`update`, `dev`).

The parser preserves the existing caller contract:

- `factory --help`, `factory -h` and `factory help` print the same help text.
- No arguments prints help and exits `0`.
- Usage errors exit `2` and keep the existing caller-facing messages
  (`unknown command '<x>'; run 'factory --help'`, `unexpected argument '<x>';
  run 'factory --help'`, `unexpected argument '<x>' for 'factory stop'; usage:
  factory stop [--purge]`, `duplicate option '--purge'`).
- `NOT_IMPLEMENTED` commands still exit `2` with the same message.
- Trailing arguments after a help form are rejected rather than ignored.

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
