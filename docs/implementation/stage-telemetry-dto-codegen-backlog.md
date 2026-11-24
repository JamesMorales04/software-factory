# Stage telemetry — DTO codegen backlog (P1, complementary)

**Status:** generated TS surface produced by the real ts-rs export inside the
canonical Compose lane. Drift gate and focused Node lane are recorded on the
frozen SHA. This is engineering verification, not product acceptance.
**Priority:** P1 opportunity. It **does not block** the first UI telemetry slice or
the contract freeze.
**Lane:** Office integration / stage telemetry.
**Base:** `12f420936224c3553745020e9d6385007b499d98`.
**Parent:** [stage-telemetry-office-plan.md](stage-telemetry-office-plan.md).
**Input:** the Core telemetry DTO at
`7421df31c00b2d881f82b3bcd4cccff6f5e4220e` (Core owner `782`), after the B1/B2
timing fix that must not change the shape. The generated Office surface is
`office/src/generated/stageTelemetry.ts`; the boundary validator is
`office/src/stageTelemetryValidation.ts`.

## 1. Problem

`office/src/coreApi.ts` is a 5,439-line hand-written client with every Rust DTO
mirrored by hand. The new stage-telemetry contract will add another manual
duplicate. That creates a predictable P1 defect class:

- a Rust field rename ships and the browser silently reads `undefined`;
- `Option<T>` becomes `T | undefined` in TS and the UI renders a missing value
  as a real one;
- snake_case and camelCase projections are mixed;
- a new enum variant is added and the UI falls through to a generic label.

The fix is a **single pilot** for the new telemetry DTO, not a rewrite of the
existing 300-route client.

## 2. Options (verified facts, 2026-11-24)

| Option | Crate/version | Rust MSRV | License | Fit | Cost/risk |
|---|---|---|---|---|---|
| A. `ts-rs` derive | `ts-rs` 12.0.1 (2026-01-31) | 1.78.0 | MIT | Direct Rust→TS for DTOs; serde-compat by default; `chrono-impl` available | One proc-macro dependency, generated file ownership, needs explicit nullability tests |
| B. `utoipa` + TS generator | `utoipa` 6.0.0 (2026-09-22) | 1.88 | MIT OR Apache-2.0 | Full OpenAPI schema; useful if the whole API is documented | Handler/DTO annotations, a second Node codegen tool, broader surface; overkill for one DTO |
| C. `schemars` + JSON-Schema→TS | `schemars` 1.2.3 already in `native/Cargo.toml` | compatible | MIT | Reuses an existing dependency | Adds a Node generator and schema→TS semantics; less direct than A |
| D. Manual with contract test | none | — | — | No new dependency | Drift remains; the test only catches shapes someone remembered to test |

Metadata was read from the crates.io API on 2026-11-24. Rust toolchain in the
repo is **1.90.0** (`rust-toolchain.toml`), so both A and B are MSRV-compatible.
Compatibility is necessary, not sufficient: the crate still needs the
dependency, license and supply-chain review.

## 3. Decision

**Preferred: A (`ts-rs` 12.0.1) for the new `StageTelemetry` DTO only**, if:

1. the contract is frozen and Root records the exact Core commit;
2. the crate version is pinned exactly (`=12.0.1`) and passes `cargo deny` and
   the repository license policy;
3. the generated TypeScript preserves the contract exactly: `Option<T>` →
   `T | null` (not `?`), enums → literal unions, casing unchanged, no `any`;
4. the drift test fails on a deliberate Rust field rename;
5. codegen runs in the canonical container toolchain, not as a host-only
   dependency.

**Fallback: C (`schemars` + JSON-Schema→TS)** if adding a proc-macro dependency
is rejected. **Not B**: annotating routes and adding an OpenAPI/Node pipeline is
disproportionate for one DTO and invites the 300-route rewrite this item
explicitly avoids.

**Do not** use codegen as a reason to change serialization. The generated types
must mirror the frozen DTO, including its nullability and casing. If the DTO is
inexact, fix the contract first, not the generator.

## 4. Bounded implementation (pilot state)

The Office already consumes the single generated-style type surface:
`office/src/generated/stageTelemetry.ts`. The former hand-maintained
`stageTelemetryContract.ts` was removed; only the validator remains hand-written.
Generator normalization is `trim_end` per line plus a single trailing LF; this is
part of the generator design and has no DTO semantic change.
`scripts/ci/check-stage-telemetry-generated.sh` is the drift gate and exits
`NOT_TESTED` until `native/src/stage_telemetry.rs` is present with a `TS` derive.

Boundary precision: every Core `u64` counter/token/cost is accepted only when it
is a non-negative **safe** JavaScript integer (`Number.MAX_SAFE_INTEGER` or
below). Larger values are rejected as an invalid payload instead of being
silently rounded. A test asserts this.

A HOST_ONLY `cargo test export_stage_telemetry_bindings` attempt on 2026-11-24
produced `bigint` fields and non-exported declarations. That output was
discarded and was **not** codegen verification. The final generated artifact
comes from the authorized Compose export; the generator applies
`#[ts(type = "number")]` to u64/i64 wire values, prefixes `export`, and the
drift gate rejects `bigint` or a non-exported root type.

### Implementation proposal

1. **Freeze input.** Read the exact Core telemetry DTO from the frozen contract
   commit; no endpoint or field invented by Office. Add `#[derive(TS)]`/`ts(export)`
   to the integrated Rust DTO and an export test named
   `export_stage_telemetry_bindings`.
2. **Add the derive** to the new telemetry types only:
   - `#[derive(TS)]` and `#[ts(export, export_to = "...")]`;
   - enable `serde-compat` (default) and `chrono-impl` only if the DTO uses
     `chrono` types;
   - do **not** add `skip_serializing_if` to nullable telemetry fields, so
     `Option<T>` serializes as `null` rather than disappearing.
3. **Generate one file:** `office/src/generated/stageTelemetry.ts`. The
   `StageTelemetry` component and `coreApi.ts` import from it. Do not regenerate
   unrelated DTOs. The committed artifact is the generator output and is
   replaced byte-for-byte by a future regeneration.
4. **Add a Rust export test** that writes the bindings to the committed path in a
   temp workspace and compares bytes.
5. **Run the CI drift gate:**
   `scripts/ci/check-stage-telemetry-generated.sh`. It runs the export test and
   `git diff --exit-code -- office/src/generated/stageTelemetry.ts`. A stale
   generated file is a failure, not a warning. In this baseline it reports
   `NOT_TESTED` because the integrated Core source is absent.
6. **Add runtime-shape coverage:** one fixture JSON decoded by Rust and imported
   by the TS test as the generated type; assert `null` stays `null`, an enum
   variant is accepted, and no required field is optional.
7. **Keep the manual layer thin:** `coreApi.ts` may re-export the generated type
   for existing import paths, but must not redefine the same DTO.
8. **Review independently:** this codegen slice is its own SHA and review; it
   does not ride inside the UI PR.

## 5. Drift and negative tests

- Rust field rename → generated TS differs → CI fails.
- `Option<T>` → generated `T | null`; a fixture with `null` compiles and renders.
- New enum variant → generated union includes it; TS exhaustive switch fails
  until handled.
- A required field becomes optional in TS without a contract change → test
  fails.
- Generated file contains `any`, `unknown` widening or a different casing →
  test/review fails.
- No prompt/source/credential type is generated from a telemetry DTO.

## 6. Non-goals

- Rewriting `coreApi.ts` or all existing routes.
- Generating OpenAPI for the full Core API.
- Changing snake_case/camelCase or making nullable fields optional.
- Adding a runtime generator, a Node build dependency, or a codegen server.
- Blocking the first UI telemetry slice on codegen availability.
- Making codegen a substitute for the real browser acceptance or contract
  review.

## 7. Sequence and acceptance

1. Contract freeze (Root/Core).
2. First UI telemetry slice (priority) against the frozen contract. If codegen
   is ready, use it; otherwise a hand-written exact interface is allowed only
   with the same fixture and nullability assertions.
3. Codegen pilot as a separate SHA; replace the hand-written type atomically.
4. Independent review of the codegen SHA.
5. Parity/evidence docs unchanged by codegen unless the UI behavior changes.

Acceptance for this backlog item: generated file compiles under the repo
toolchain, drift and nullability tests pass, `cargo deny`/license checks pass, no
unrelated DTO or route changes, and the UI slice still has its own browser
evidence.

## 8. Open decisions for Root/architecture

1. Approve `ts-rs` as a development-only dependency, or choose fallback C.
2. Confirm the generated file location and ownership (`office/src/generated/`).
3. Confirm that codegen runs in the canonical container lane and how the drift
   check is wired into the existing quality harness.
4. Confirm that no `skip_serializing_if` is used for nullable telemetry fields.
5. Confirm the exact Core commit and DTO source before any generation.
