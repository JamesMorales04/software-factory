# Core test matrix

Depth for [SKILL.md](../SKILL.md) §9. Choose the rows touched by the change; add
focused tests plus the relevant integration check. Green unit tests do not
replace real Core/API exercise when runtime behavior changes.

| Change | Must prove (positive) | Must prove (negative) |
|---|---|---|
| New/modified config field | schema default, example, round-trip, atomic export/import, env override, docs | unknown field/version rejected; no partial write on failure; no secret in logs/committed files |
| Portable config version | current-version load/export | old/unknown version and legacy input rejected; no converter |
| Authority/leases/hashes | valid authority persists transition/evidence | wrong lease/generation, stale hash, unauthorized role/scope/tool, unverified evidence fail closed |
| Decision mechanism | deterministic policy path or bounded typed model proposal + Core validation | model output cannot grant scope/tool/budget/acceptance; malformed output rejected |
| Limits/policy | long/progressing work allowed unless accepted policy caps it; visible optional budgets; evidence-delta no-progress configurable/disableable | hidden/productivity cap absent; no clock-based stop; no hidden fallback cap |
| Tool registry | dynamic registry operations; read-only action needs no write tool | mutating tool not relabelled read-only; unknown tool/source denied between permissions |
| Roles/agents | accepted existing role or explicitly decided role handles the judgment; typed output validated | no duplicate/undecided role/agent added; missing required output fails closed |
| Access/network | accepted local/remote access behavior works end to end | no unreviewed login/enrollment/identity-header trust/exposure change; accepted boundaries preserved |
| Environment contract | environment revisions and installs/updates follow policy automatically; stale checks re-run; final Gate uses exact environment | immutable revision/hash mismatch rejected; no silent fallback to stale/untrusted checks |
| Legacy removal | new single path works | old alias/shim/dual-read/route/type absent (negative evidence) |
| Persistence/migration | coordinated migration on clean DB and upgrade; data preserved or authorized reset | no dual-read; failure rolls back; no silent data/evidence loss |
| Stack/knowledge agnosticism | generic registry/config behavior for arbitrary stacks/platforms | no one-ecosystem-only assumption or hardcoded provider/model/stack/platform/docs path in policy |
| Core API/runtime | authenticated request/response and projection match Core state | unauthorized request denied per accepted policy; no Office bypass; errors typed/redacted |
| User-facing parity | Office projection/action exists and calls Core | parity/tracker update requested from its owner; no decorative action |

## Minimum evidence per row

- Add a failing test first where practical; include the absence/negative case.
- Run focused: `cargo test -p factory-native <filter> --locked` (or relevant
  package/target) plus the integration test for the boundary.
- Run workspace gates as applicable from rust-engineering: `cargo fmt --all --
  --check`, `cargo clippy --workspace --all-targets --all-features --locked -- -D
  warnings`, `cargo test --workspace --locked`, build/doc/audit when required.
- Exercise the real Core/API path for runtime-visible changes; record exact
  candidate, environment, entities and outcome. Mark `NOT_TESTED`/`BLOCKED`
  rather than inferring a pass.
- Never use a paid provider call without authorization; deterministic fixtures
  are acceptable only when labelled as such.
