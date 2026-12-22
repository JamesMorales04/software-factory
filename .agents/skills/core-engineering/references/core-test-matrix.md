# Core test matrix

Depth for [SKILL.md](../SKILL.md) §9. Choose the rows touched by the change; add
focused tests plus the relevant integration check. Green unit tests do not
replace real Core/API exercise when runtime behavior changes.

| Change | Must prove (positive) | Must prove (negative) |
|---|---|---|
| New/modified config field | schema default, example, round-trip, atomic export/import, env override, docs | unknown field/version rejected; no partial write on failure; no secret stored |
| Portable config version | current-version load/export | old/unknown version and legacy input rejected; no converter |
| Authority/leases/hashes | valid authority persists transition/evidence | wrong lease/generation, stale hash, unauthorized role/scope/tool, unverified evidence fail closed |
| Decision mechanism | deterministic policy path or bounded typed model proposal + Core validation | model output cannot grant scope/tool/budget/acceptance; malformed output rejected |
| Productivity limits | long/progressing work is not capped; `null` budget = unlimited visible; no-progress stops on lack of evidence delta, configurable/disableable | max work units/tasks/attempts/replans/wall-clock/timeout caps absent; no clock-based stop; no hidden fallback cap |
| Tool registry | dynamic registry read/delete/rename/patch/install; read-only action needs no `write_file` | mutating tool not relabelled read-only; unknown tool/source denied between permissions |
| PlanCritic | objective ↔ PlanSummary consistency reviewed by existing `planner` role | no new role/agent created; missing planner output fails closed |
| Access | local Office opens directly on loopback | no enrollment/login/session/cookie/recovery path |
| Tailscale boundary | exact-origin, isolated socket, no Funnel preserved | no Factory login/enrollment; Tailscale identity not trusted; overlay config unchanged |
| EnvironmentSpec | mutable head + immutable revisions; `install_tool` auto-runs without pausing/restarting attempt; stale checks re-run; final Gate review | immutable revision hash mismatch rejected; no silent fallback to untrusted/stale checks |
| Legacy removal | new single path works | old alias/shim/dual-read/route/type absent (negative evidence) |
| Persistence/migration | reserved migration on clean DB and upgrade; data preserved | no dual-read; failure rolls back; no silent data/evidence loss |
| Stack/knowledge agnosticism | generic registry/config-driven behavior for non-Rust stacks/platforms | no Cargo-only assumption, hardcoded provider/model/stack/platform/docs path in policy |
| Core API/runtime | authenticated request/response and projection match Core state | unauthorized request denied; no Office bypass; errors typed/redacted |
| User-facing parity | Office projection/action exists and calls Core | parity/tracker update requested from orchestrator; no decorative action |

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
