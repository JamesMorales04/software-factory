# Configuration inventory

Depth for [SKILL.md](../SKILL.md) §2. Normative contract:
[local-config](../../../../docs/contracts/local-config.md) and
[ADR-0051](../../../../docs/architecture/decisions/ADR-0051-core-configurable-kernel.md).
Configuration is project/profile data, not Core policy; policy, security and
Quality Gate boundaries remain in Core.

## Contract

- `factory.local.json` (repo root or `~/.config/factory/`) is the portable local
  config, git-ignored; it holds all durable config and secrets needed to rebuild
  an installation. It is not a backup of work state (Campaigns, workspaces,
  candidates, receipts, audit, sessions).
- `factory.example.json` is versioned and carries placeholders/defaults for
  every portable field. It is a shared file: only the orchestrator edits it;
  request the exact diff in the handoff.
- Runtime config is JSON with environment-variable overrides; precedence
  `env > config > defaults`. Document exact names; forbid committed secrets.
- Secrets are local clear text in `factory.local.json` (recommended `0600`).
  There is no master key or encryption-at-rest design for single-user local.
  Do not add one; never log raw secrets.
- The portable schema accepts **only the current version**. Unknown fields and
  wrong versions fail closed; no legacy converter, alias or dual schema.
- Import validates the whole file, applies all sections or none, requires Core
  idle or a fresh volume, and restores config—not work state. Export excludes
  work-state rows and secrets never appear in logs/events.

## Required trace for every new field

A new project/profile/provider/tool/platform/workflow/environment/workflow-budget
field is incomplete unless all of these exist and agree:

1. Rust type with validation and a current schema version.
2. Portable schema/serialization (unknown-field rejection).
3. Default or explicit absence semantics (for optional Owner budgets, `null` =
   unlimited and visibly represented).
4. `factory.example.json` example/default.
5. Atomic export/import (temp + flush + rename or equivalent; validate before
   replace; canonical ordering/hash stable).
6. Runtime env override where applicable, documented.
7. Documentation (owned shared docs updated by orchestrator) and, when the
   capability is user-facing, Office parity/tracker updates via orchestrator.
8. Tests: round-trip, export/import atomic failure, schema rejection, default.

## Inventory procedure

1. Search for existing structures and config sources before adding a field:
   `native/src`, `native/fixtures`, schema builders, `factory.example.json`,
   `migrations`, env lookups (`FACTORY_`) and Office config forms/types.
2. Map the field to its owner: project, profile, provider, tool registry,
   platform, workflow, environment, access/network or budget/no-progress.
3. Check for hardcoded literals that should become registry/default data.
4. Add the field through the full trace above; update all callers/fixtures/tests
   atomically.
5. Verify that export/import fails without partial writes on validation or I/O
   failure and that secrets never appear in logs, events or committed files
   (they are only present in the git-ignored local config).

## Hardcode audit replacement table

| Hardcoded in logic | Belongs in |
|---|---|
| provider/model names, endpoints, routes | provider/profile config or registry |
| stack commands, ecosystem/language names | project conventions/StackProfile/registry |
| docs paths, `AGENTS.md`, methodology steps | project conventions/config |
| platform specifics (OS/shell/arch) | platform profile/registry |
| tool definitions | dynamic tool registry/catalog |
| Nix/packages/versions | EnvironmentSpec/project conventions |
| project paths/policies | project registry/portable config (allow-all minus exclusions) |
| closed capability/quality-profile/check-kind enums | project/profile config tokens |
| budgets and no-progress settings | explicit project/profile config (`null` visible) |

Exceptions are allowed only inside clearly named `registry`, `defaults` or
`fixtures` modules and must be justified in the diff.

## Checklist

- [ ] Field in portable schema, example, defaults, export/import and docs.
- [ ] Current-version-only validation; legacy input rejected.
- [ ] Runtime override documented; no secret stored/committed.
- [ ] No master-key/encryption-at-rest added for single-user local.
- [ ] No provider/model/stack/ecosystem/language/platform/docs-path/methodology
      literal in policy or domain logic outside named registry/defaults/fixtures.
- [ ] Dependencies/knowledge are generic and Nix-first, not Cargo-only.
- [ ] Shared `factory.example.json` change handed to orchestrator.
