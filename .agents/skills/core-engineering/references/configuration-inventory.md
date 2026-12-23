# Configuration inventory

Depth for [SKILL.md](../SKILL.md) §2. Normative contract:
[local-config](../../../../docs/contracts/local-config.md) and
[ADR-0051](../../../../docs/architecture/decisions/ADR-0051-core-configurable-kernel.md).
Configuration is project/profile data, not Core policy; policy, security and
Quality Gate boundaries remain in Core.

## Contract

- Portable local config follows the accepted contract: git-ignored local file
  with all durable configuration and secrets needed to rebuild an installation,
  plus a versioned example with placeholders for every field. It is not a
  backup of work state (Campaigns, workspaces, candidates, receipts, audit,
  sessions).
- `factory.example.json`/canonical schema/example may be a shared, coordinated
  file; follow task ownership or return the exact patch to its owner.
- Runtime config is JSON with environment-variable overrides; precedence
  `env > config > defaults` unless the accepted contract says otherwise.
  Document exact names; forbid committed secrets and secret logging.
- Secret storage follows the accepted ADR/contract. Do not add encryption-at-
  rest, master-key or vault infrastructure unless an explicit decision requires
  it; never log raw secrets.
- The portable schema accepts **only the current version**. Unknown fields and
  wrong versions fail closed; no legacy converter, alias or dual schema.
- Import validates the whole file, applies all sections or none, requires Core
  idle or a fresh volume, and restores config—not work state. Export excludes
  work-state rows and secrets never appear in logs/events/committed files.

## Required trace for every new field

A new project/profile/provider/tool/platform/workflow/environment/workflow-budget
field is incomplete unless all of these exist and agree:

1. Rust type with validation and a current schema version.
2. Portable schema/serialization (unknown-field rejection).
3. Default or explicit absence semantics (optional Owner budgets: `null` =
   unlimited and visibly represented).
4. Example/default in the canonical example file.
5. Atomic export/import (validate before replace; canonical ordering/hash
   stable).
6. Runtime env override where applicable, documented.
7. Documentation and, when user-facing, parity/capability/tracker updates via
   the file owner.
8. Tests: round-trip, export/import atomic failure, schema rejection, default.

## Inventory procedure

1. Search for existing structures and config sources before adding a field:
   `native/src`, `native/fixtures`, schema builders, canonical example,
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
- [ ] Runtime override documented; no secret in logs/committed files.
- [ ] Secret-storage/encryption behavior matches accepted ADR/contract.
- [ ] No provider/model/stack/ecosystem/language/platform/docs-path/methodology
      literal in policy or domain logic outside named registry/defaults/fixtures.
- [ ] Dependencies/knowledge are generic and stack-agnostic, not one-ecosystem
      only.
- [ ] Shared canonical example/schema change coordinated with its owner.
