# Skill: Factory Repo Operations

## Purpose

Bounded operations guidance for work on the Software Factory repository
itself or a task that explicitly requires Factory repository operations. It is
included only when Core sets repository operations for the bundle and it is
still advisory: it never grants scope, tools, routes, credentials or authority.

## Scope and applicability

- Applies only to the Software Factory project or a task whose frozen handoff
  requires Factory repo operations. On another project, treat it as inert
  context and follow that project's Core-frozen rules.
- Respect the canonical container-native runtime. Never add host-only Rust,
  Node, OpenCode, Codex or Playwright dependencies to the installed product,
  never bypass Compose, and never expose the host Podman socket.
- Work from the actual repository state and frozen candidate. Documentation or
  issue text is not proof that a component exists.

## Procedure

1. Read the frozen Action, contract/ADR, allowed paths and existing code
   before changing anything. Locate real callers, tests, migrations and
   deployment paths affected by the change.
2. Make the smallest coherent change, update all in-repo callers atomically
   and remove superseded paths instead of adding compatibility shims or
   dual-read decoders unless an accepted contract requires otherwise.
3. Keep Core as sole authority: no model output may add tools, widen scope,
   change routes/schemas/tool packs or mutate active sessions. Do not edit
   other packages' owned files or shadow shared boundaries.
4. Verify with the repository's canonical commands appropriate to the change
   inside the authorized runtime (for example formatting, static checks,
   targeted tests and container-native evidence when required). Report exact
   commands and limitations in the fields the schema provides; never claim
   `PASS` without execution evidence and never invent nonexistent status
   fields.
5. Update affected contracts, ADRs, generated types/fixtures, migrations and
   operator docs in the same delivery when the change requires it.
6. Report changed files, candidate SHA, verification results, security and
   authorization impact, and every `NOT_TESTED`/`BLOCKED` item in available
   schema text fields or to Core. Do not merge, deploy or publish unless a
   separate deterministic Core delivery action authorizes it. If no valid
   schema output is possible, stop without emitting output so Core records
   the typed error.

## Prohibited

- Installing host dependencies or treating a host-only run as product
  evidence.
- Assuming a documented capability exists or weakening a check to pass.
- Mutating authority, schemas, tool packs, active routes, skill revisions or
  active sessions directly.
