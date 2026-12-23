# Tool capability registry and workspace read sandbox

**Status:** ADR-0051 W3 implementation contract (2026-12-22).
**Owner:** Core. **Related:** [ADR-0051](../architecture/decisions/ADR-0051-core-configurable-kernel.md),
[ADR-0044](../architecture/decisions/ADR-0044-core-mediated-mcp-tool-gateway.md),
[ADR-0050](../architecture/decisions/ADR-0050-tool-acquisition-and-temporary-grants.md),
[agent-roles contract](agent-roles.md), [tool gateway](../engineering/tool-gateway.md).

Core remains the only authority over tool availability. Models propose
`tool_request` objects; Core freezes the exact tool definitions, allowed/excluded
paths and grants into an Assignment, and the Worker enforces them through the
Supervisor workspace capability.

## Registry data

A tool is described by validated data, not a closed id match:

| Field | Meaning |
|---|---|
| `id` | bounded tool identity (built-in or catalog-declared custom id) |
| `kind` | bounded handler contract: `READ_FILE`, `LIST_DIR`, `GREP`, `WRITE_FILE`, `PATCH_FILE`, `DELETE_FILE`, `RENAME_FILE`, `RUN_COMMAND`, `INSTALL_TOOL`, `GATEWAY_CALL`, `MCP_TOOL` |
| `effect` | `READ`, `WRITE`, `PATCH`, `DELETE`, `RENAME`, `EXECUTE` or `GATEWAY` |
| `capabilityClass` | ADR-0050 class (`READ_REPOSITORY`, `WRITE_SCOPED`, `EXECUTE_FROZEN`, `MCP_READONLY`, ...) |
| `readOnly` / `sideEffects` | effect flags, validated against the kind/capability |
| `argumentSchema` | canonical JSON schema; local tool kinds have one bounded canonical schema |
| `allowedArguments` / `requiredArguments` | accepted/required keys derived from the schema |
| `scopeRequirement` | `PATH`, `RENAME_PATHS`, `ARGV` or `NONE` |
| `enabled` | disabled/unknown tools fail closed |
| pack membership | `read-only` (`read_file`, `list_dir`, `grep`) and `workspace-write` (`read-only` + `write_file`, `patch_file`, `delete_file`, `rename_file`) built-in packs; persisted V3 packs add `run_command` (`EXECUTE_FROZEN`) when checks exist and `gateway_call` only when gateway tools exist |

The code-owned registry (`tool_registry.rs`) and persisted trusted catalog
(`agent_tool_catalog_entries.tool_kind` + `scope_requirement`) must agree.
A custom bounded tool id is valid only when its catalog entry declares a
supported local kind with the canonical validation contract, is enabled and its
source is trusted by the acquisition policy; unknown, disabled or malformed
tools fail closed. Core resolves the definitions into the Assignment; the
Worker revalidates the same data before dispatch.

## Packs and read-only assignments

- A tool pack does **not** require `write_file`. A read-only pack
  (`read_file`, `list_dir`, `grep`, optionally gateway tools) is valid.
- Mutating tools (`write_file`, `patch_file`, `delete_file`, `rename_file`)
  require `WRITE_SCOPED` capability, an explicit frozen ActionSpec allowed-path
  scope, and (for V3) exact Core grants.
- `run_command` requires a frozen check and exact argv; `gateway_call` requires
  declared read-only gateway tools and the Core tool gateway.
- `install_tool` is included in the derived V3 implementer pack and the
  ordinary model assignment tool catalog when an Action requires an
  environment. Its canonical schema accepts only `{ package, attr?, version?,
  reason? }`: one bounded package attribute name, optional dotted nixpkgs attr,
  exact/numeric-dotted version prefix and a bounded rationale. Arbitrary Nix
  expressions, URLs, store paths, shell syntax and nested/network flags are
  rejected before any Core or builder call. Core's `POST /worker/install_tool`
  revalidates the active Worker session/lease/grant, records an idempotent
  `(attempt, call_id)` audit row, applies `environment.dynamicTools` policy,
  license and optional budgets, and runs the digest-pinned builder install
  operation. On success the Worker keeps the same attempt/lease/session/
  generation, updates its in-memory active revision, clears passed checks and
  reruns them against the new revision; on any refusal/failure the old head and
  checks remain usable and the typed error is returned to the model.
- Provider prompts list only the frozen tool definitions. They do not require
  `write_file` or a write when the assignment is read-only; an empty `final`
  response with no writes is accepted for a read-only pack. Write-capable
  assignments keep the existing write/check completion contract.
- Adoption of a skill cannot add tools outside the frozen pack.

## Workspace operations

Supervisor endpoints `/read`, `/list`, `/grep`, `/patch`, `/delete` and
`/rename` are protected by the workspace capability and a Core-signed operation
grant bound to attempt, worker, generation, workspace, operation, allowed paths,
excluded paths, checks and request digest. Read/list/grep are read-only; patch,
delete and rename are mutations that update the Attempt worktree, invalidate
prior check receipts and feed the normal candidate diff/finalize/check pipeline.
`write` and `apply` also enforce the frozen excluded-path scope.

All operations:

- reject absolute paths, `..`, traversal and `.git`;
- enforce the frozen allowed-path scope and configured exclusions plus
  hard-excluded secret/credential/VCS paths;
- reject symlink components and never follow a symlink out of the workspace;
- bound file reads (64 KiB prefix with `truncated`), file writes/patches
  (256 KiB), list entries, grep files/matches and serialized tool output;
- return deterministic typed errors and emit the existing `REQUEST`/`ALLOW` or
  `DENY`/`RESULT`/`ERROR` Worker tool events (events carry counts/summaries,
  never source bodies).

`patch_file` takes 1..=64 exact-match edits `{old_text, new_text}`. Each
`old_text` must occur exactly once; zero matches, ambiguous matches, overlapping
hunks, binary/non-UTF-8 targets and bound violations are rejected atomically
without modifying the file. `delete_file` removes one regular file (not a
directory or symlink). `rename_file` moves one regular file within the allowed,
non-excluded scope and rejects an existing destination.

## Acquisition policy budgets

`AgentToolAcquisitionPolicy.maxGrantsPerAttempt` and
`maxReplansBeforeEscalation` are optional nullable budgets: `null` means
unlimited and is shown explicitly in Office. `grantTtlSecs`/`maxTtlSecs` remain
required technical TTL bounds (`maxTtlSecs <= 86400`). The high validation
ceilings (65535 grants, 1,000,000 replans) are representation limits, not
product caps.

## Verification

Focused tests cover registry/pack validation with read-only packs, catalog
custom-id resolution and disabled failure, read/list/grep scope/exclusion/
symlink/bounds behavior, patch/delete/rename safety and candidate diff output,
provider read-only tool-call parsing/execution with no final nudge, and data-
driven OpenCode/Codex tool schemas/prompts.
