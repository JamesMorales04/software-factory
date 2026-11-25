# Unit test restructuring plan

**Status:** first static cut for owner review. **No tests were deleted, edited,
skipped or weakened to produce this plan.** No product source, contracts, gates,
assertions or coverage thresholds were changed.

**Base:** `12f420936224c3553745020e9d6385007b499d98` (`Merge PR #103`).
**Worktree:** `/home/james/.paseo/worktrees/3morifl5/factory-unit-test-plan-12f42093`.
**Machine-readable inventory:** [unit-test-inventory.json](unit-test-inventory.json).
The inventory and the Python builder test counts below are a 2026-11-24
snapshot; the Python builder was retired on 2026-11-25 and those paths are
historical, not live test locations.
**Automation ownership map:** [automation-ownership-map.json](automation-ownership-map.json).
**Measured timings (current light window):** [unit-test-timings.csv](unit-test-timings.csv).

## 1. Purpose and scope

This is an incremental, evidence-first plan to make the Factory test suite
faster to navigate, cheaper to select, harder to fool and easier to maintain.
It covers:

- Rust Core, DB, provider, planning and runtime tests, inline and integration;
- Python environment-builder and E2E harness tests;
- Office jsdom, browser-mode and accessibility tests;
- Chromium/Compose/Playwright journeys and contract tests;
- the Python/Shell automation that launches and coordinates those suites.

It does **not** authorize deleting tests, lowering assertions, changing a gate
or accepting less coverage. Every `RETIRE-CANDIDATE` below is a hypothesis with
a named substitute and a separate removal gate.

## 2. Method and evidence limits

This cut began as **static analysis plus one host-only, two-test coordinator
check**. The Rust E2E lane was subsequently compiled and unit-tested in the
canonical dev container at source `b1a29c1b` (7 host-bootstrap + 23 coordinator
tests, fmt/clippy green, isolated `CARGO_TARGET_DIR`). No Office/Playwright/
Compose/browser suite or full-workspace build was executed for this document.
Historical measurements are cited only as provenance and are not claims about
this base; host execution and container accreditation are not claimed.

The inventory uses exact paths and, where useful, exact test names/lines. It is
deliberately clustered: listing all 1,650 Rust annotations would be noise. The
machine-readable file records the clusters that matter for action.

## 3. Baseline snapshot

| Suite | Files / scale | Static count |
|---|---:|---:|
| Rust first-party (`native`, `factory-cli`, `xtask`) | 157 files containing test annotations | ≈1.6k annotations (raw `rg` 1,650; module inventory 1,578 inline + 103 integration) |
| Rust integration files (`native/tests`) | 24 files | 103 annotations |
| Rust ignored tests | 5 first-party annotations | 5 |
| Office jsdom | 55 files | 429 `it`/`test` declarations |
| Office real-browser component | 2 files | 3 tests |
| Python builder/E2E/CI | 24 files | 532 test functions |
| Node real-provider UAT contract | 1 file | 29 `test()` calls |
| Browser/E2E JavaScript | 16 `.mjs` files | 10,033 lines |

Largest Rust test concentrations:

| File | Approx. tests | Lines |
|---|---:|---:|
| `native/src/bin/core.rs` | 144 | 41,335 |
| `native/src/db/tests.rs` | 93 | 5,805 |
| `native/src/bin/runtime_broker.rs` | 87 | 10,952 |
| `native/src/db/lead.rs` | 54 | 10,436 |
| `native/src/planning/environment.rs` | 50 | 7,628 |
| `native/src/db/provider_sessions.rs` | 38 | 4,392 |
| `native/src/bin/worker.rs` | 37 | 8,780 |
| `native/tests/e2e_fixture_dispatch.rs` | 13 scenario tests | 6,111 |

Largest Office test concentrations: `Director.test.tsx` (48 tests, 2,036
lines), `RequestWorkspace.test.tsx` (34, 1,393), `Home.test.tsx` (25, 1,153).

Largest Python test concentrations: `test_builder.py` (113 tests, 3,165
lines), `test_real_recovery.py` (90, 2,185), `test_start_path_contracts.py`
(53, 806), `test_check_compose_policy.py` (41, 756), `test_model_fixture.py`
(36, 968).

## 4. Guardrails

The following are **KEEP-PROTECTED** and are not retirement candidates under
this plan:

- authorization, authority, risk-class, path/scope and role separation;
- idempotency, replay, fencing, stale lease/generation and budget atomicity;
- restart, persistence, recovery, cancellation and orphan reconciliation;
- cleanup ownership, cleanup failure and evidence capture ordering;
- secret redaction, credential boundaries, sandbox/egress confinement;
- provider unknown-outcome and fail-closed behavior;
- migration/data-integrity and frozen-identity checks;
- independent test assertions whose only oracle is the real boundary.

A test may move between files or layers; its assertions and protected negative
cases must travel with it. No test is retired merely because another test uses
the same word or helper.

## 5. Action taxonomy

| Action | Meaning |
|---|---|
| `KEEP-PROTECTED` | Preserve assertions and independence; may move only with review. |
| `KEEP` | Useful behavior/invariant; no immediate change. |
| `MOVE` | Same assertions, better layer/file/navigation. |
| `CONSOLIDATE` | Remove duplicated setup/knowledge while preserving distinct assertions. |
| `REPLACE` | Replace a weak oracle (mock-only or implementation mirror) with an observable boundary. |
| `RETIRE-CANDIDATE` | Possible future removal only after the named substitute and removal gate pass. |
| `MEASURE` | Do not decide until current wall time/flake/coverage is measured with Root. |

## 6. Rust / Core / DB / provider findings

### 6.1 Monolithic test modules

The three largest test concentrations are single Rust modules with shared
private helpers:

- `native/src/bin/core.rs:24081` starts the main inline test module (144 tests,
  helpers at `:25706 test_app`, `:29495 setup`, `:30251 seed_complete_planning`).
  One nested module exists at `:29336 mod intake_api`; the rest is flat.
- `native/src/db/tests.rs:1` is a 5,805-line test module with helpers at `:11
  temp_path`, `:35 temp_db`, `:93 seed_run`, `:1406 CandidateFixture`.
- `native/src/bin/runtime_broker.rs:8774` starts an 87-test environment/broker
  test module with `:8790 environment_test_app`, `:8926
  environment_check_test_app` and `:7278 fake_broker_health`.

**Action:** `MOVE` the test bodies into behavior-named submodules without
changing a single assertion. Suggested split for `core.rs`: routing/auth,
Office access and pairing, planning/intake/approval, execution profiles and
provider routes. For `db/tests.rs`: migrations, actions/intake, campaigns and
attempts/leases, quality/gate/receipts, workers/model calls. For
`runtime_broker.rs`: build/resolve lifecycle, checks/cancellation, cache/
quarantine/cleanup, identity negatives. This is navigation and ownership work,
not deletion.

### 6.2 Duplicated fixtures and private helpers

`temp_path`/`temp_db` are reimplemented in many DB modules, for example:

- `native/src/db/tests.rs:11`, `:35`;
- `native/src/db/authorization.rs:1094`;
- `native/src/db/execution_profiles.rs:907`;
- `native/src/db/intake.rs:2543`;
- `native/src/db/inference_ledger.rs:2864`;
- `native/src/db/issue_intake_tests.rs:14`;
- `native/src/observability.rs:498`.

`test_app`/`environment_test_app`/fake broker helpers are also repeated inside
`core.rs` and `runtime_broker.rs` (for example `core.rs:25706`,
`runtime_broker.rs:6772`, `:8790`, `:8926`).

`CandidateFixture` and `SalvageFixture`
(`native/src/db/tests.rs:1336,1508`) and `TempRepo`
(`native/src/workspace.rs:1332`) implement `Drop`; many other fixtures do not.
`native/src/delivery_tests.rs` has no `Drop` and leaks a bare repo, a working
repo and a SQLite file per test (`temp_root` at `:31`, `init_repo` at `:52`).
`native/src/db/planning.rs:664` leaks every DB; `native/src/db/provider_sessions.rs`
has 38 tests but only 12 `remove_file` calls.

Many DB tests seed through direct `sqlx::query` inserts (252 call sites across
`db/tests.rs`, `delivery_tests.rs`, `db/provider_sessions.rs`) rather than the
public write path. This is acceptable for read-model/recovery isolation, but it
must be labelled `fixture-state`, not product-path evidence.

**Action:** `CONSOLIDATE` into one test-support helper module per change reason
(for example DB test storage, Core test app, broker fake). Keep per-test
overrides. Add `Drop`/`addCleanup` for every temp root. Do not hide a real
SQLite/temp-FS boundary behind a mock: the DB helpers already use real
databases and must stay real.

### 6.3 Process-global environment mutation

`native/src/bin/core.rs` sets `FACTORY_ALLOW_TEST_UPSTREAM` and
`FACTORY_ENVIRONMENT_TEST_BUILDER` from many tests, for example `:28945`,
`:29515`, `:30839-30840`, `:33505`, `:34431`, `:34660`, `:36853`, `:38226`,
`:38388`, `:38450`, `:38513`, `:38626`, `:39486`, `:39745`. These are
process-global and can race under the default parallel test runtime.

By contrast, `native/tests/test_support_environment_optin.rs:12` and
`test_support_environment_optin_store.rs:19` already use an explicit env guard.

**Action:** `KEEP-PROTECTED` assertions; `REPLACE` the unguarded mutation
pattern with one serialized env scope per test binary, or set the variable once
in a dedicated fixture setup and restore it in `Drop`. This is a P0 isolation
fix because it can turn an order-dependent failure into a false green.

### 6.4 Optional external tests currently pass by skipping

Several tests return early and print a skip message instead of being marked
ignored/not-tested. Under `cargo test` that is reported as a pass:

- `native/tests/real_podman_environment_check_staging.rs:43-45` (needs
  `FACTORY_REAL_PODMAN_TESTS=1`);
- `native/tests/dependency_acquire_live.rs:35-40` (needs
  `FACTORY_LIVE_DEPENDENCY_FETCH=1`);
- `native/tests/identity_facts_real.rs:182-190` (ignored annotation exists, but
  there is also an env early return at `:184-190`);
- `native/tests/provider_sandbox.rs:164-165`, `:541-542` (needs `OPENCODE_BIN`);
- `native/tests/provider_egress.rs:339-344` (needs `CODEX_BIN`).

Only five first-party tests carry `#[ignore]`:
`native/tests/identity_facts_real.rs:182`, `native/src/sandbox.rs:1174`,
`native/src/execution.rs:3297`, `:3337`, `:3417`.

**Action:** `MOVE` optional external-resource tests to an explicit opt-in lane
using the existing conventions (`#[ignore = "..."]` plus
`cargo test -- --ignored`, or a dedicated xtask E2E subcommand). Record
`NOT_TESTED` honestly. Do not let an early `return` count as a green assertion.
This does not remove coverage from the host/provider lanes; it makes the
default lane truthful.

### 6.5 Integration test cost and overlap

`native/tests/e2e_fixture_dispatch.rs` contains 13 large scenario tests in
6,111 lines: fixture dispatch, model lead, parallel/fan-in, restart, provider
tools, Codex mediated tools and cleanup. Helpers such as `free_port` (`:256`),
`wait_healthy` (`:264`), `v2_grant` (`:452`) and
`drive_fixture_campaign_to_candidate` (`:1188`) make each scenario readable,
but setup is repeated. `run_fixture_verifier` (`:1337`) is used by one test
while equivalent setup is re-inlined at `:2552-2620` and `:2990`.
**CONSOLIDATE** those drivers.

`native/tests/e2e_core_recovery.rs` and `native/tests/e2e_dispatch_negative.rs`
contain the protected restart and authorization/scope/lease negatives. They
overlap conceptually with inline DB tests but test a different composition
(real process, real restart). Keep both layers.

`xtask e2e provider` (`xtask/src/e2e.rs:98`) re-runs a test already inside
`xtask e2e dispatch` (`:50`), and `xtask e2e intake`/`intake-full` run the same
script with an environment flag (`:79`, `:88`). **CONSOLIDATE** the xtask
selection so one lane has one meaning; do not remove the underlying tests.

`native/tests/provider_chaos.rs` contains overlaps with unit-level provider
tests: for example `provider_chaos.rs:447/471` duplicate
`provider_reliability.rs:339/358`,
`provider_chaos.rs:324/343` overlap `provider_reliability.rs:304`, and
`provider_chaos.rs:498/513` overlap `provider_reliability.rs:318` and
`provider_session.rs:415/598`. **RETIRE-CANDIDATE** only the redundant copies
after the named substitute is confirmed in the default lane. The protected
provider negatives remain **KEEP-PROTECTED** and are not part of that
candidate: `provider_chaos.rs:366` (reconnect exhaustion), `:396` (missing
terminal), `:425` (provider error terminal), `:789` (HTTP settle/release
conflict) and `:850` (cleanup receipt honesty).

`xtask/src/e2e.rs:159,174` assert only that a `Command` argv contains a path
string; a renamed script can pass or fail for the wrong reason.
**RETIRE-CANDIDATE** after an xtask-level smoke test exercises the actual
dispatcher or a checked argv contract.

### 6.6 Feature-gated targets: intentional configuration, conditional misreport

`native/tests/e2e_fixture_dispatch.rs:7` and
`native/tests/e2e_dispatch_negative.rs:7` are wholly
`#![cfg(feature = "test-support")]`; `native/tests/e2e_cap014.rs:224,273` is
also feature-gated. Compiling zero tests without the feature is **intentional
configuration**, not a defect by itself.

It becomes a false-green defect only when a required lane invokes those targets
without `--features test-support` and still reports acceptance/coverage. The
required `native-rust.yml` Tests lane does include the feature. The exact caller
matrix is:

| Lane | Command | Feature | Scope | Expected from these targets | Acceptance claim |
|---|---|---:|---|---:|---|
| `native-rust.yml:48-49` Tests | `cargo test --workspace --locked --features test-support` | yes | workspace | 20 (13 + 5 + 2) | required CI |
| `xtask check` / `check-container` / `test` | `cargo test --workspace --locked --features test-support` | yes | workspace | 20 | canonical aggregate |
| `scripts/ci/verify-candidate.sh:66` | `cargo test -p factory-native --lib` | no | lib only | 0 (targets not built) | self-test only; `PARTIAL`, not acceptance |
| `native-rust-podman.yml:25` | `cargo test --workspace --locked -- --ignored` | no | ignored tests | 0 (different scope) | manual/ignored lane |
| `quality-wave12-acceptance.sh:279-281` | `cargo test -p factory-native --lib/--bins` | no | lib/bins | 0 (targets not built) | historical evidence |
| `native/README.md` / `docs/engineering/linting.md` | `cargo test --workspace --locked` | no | workspace | 0 | developer command, not a required lane |

**Action:** `KEEP-PROTECTED`; `MEASURE`/`DOCUMENT` the lane matrix. Add an
expected-count assertion only if a required lane is changed to omit the
feature. Do not add a universal “feature-off must fail” guard merely because
the configuration is intentional. The documentation command should include the
feature so a developer does not mistake it for the full guarded suite.

### 6.7 Fixed ports, shared temp roots and process helpers

- `native/tests/provider_sandbox.rs:603` hard-codes
  `http://127.0.0.1:18080/v1`, `:624` `--port 18081`, and `:644`
  `provider_tcp: 127.0.0.1:18081`; these can collide with each other or with
  `dependency_broker_podman.rs:157,270`.
- `FACTORY_PROJECTS_ROOT` is set to the shared `std::env::temp_dir()` in
  `e2e_cap014.rs:47`, `e2e_core_recovery.rs:37`,
  `e2e_dispatch_negative.rs:72`, `e2e_fixture_dispatch.rs:102,156` and
  `observability.rs:37`; parallel tests share that namespace and can leave
  orphans.
- `CoreProcess`/`SupervisorProcess`/`free_port`/`wait_healthy`/`operator`/`git`
  are reimplemented in `e2e_core_recovery.rs:24,64,72,92`,
  `e2e_cap014.rs:30,77,85`, `e2e_dispatch_negative.rs:58,168,176`,
  `e2e_fixture_dispatch.rs:61,196,256,264` and
  `observability.rs:21,62,70,82`. **CONSOLIDATE** into
  `native/tests/support/`.
- `e2e_core_recovery.rs:158-180` retries project registration up to five full
  Core restarts; `e2e_fixture_dispatch.rs:28-50` has a `retry_busy!` loop.
  These can mask a real failure. Keep the retry only where the write-lock
  contention is the documented condition, and fail with evidence after the
  bound.

**Action:** P0 fixed-port/temp-root isolation; P1 helper consolidation; P2
retry audit. Do not merge integration binaries until measured.

### 6.8 Notable protected negatives

Examples that must remain independent and fail-closed:

- `native/src/db/tests.rs:578 p3_idempotency_replays_same_payload_and_rejects_changes`;
- `:999 p7_p8_claim_is_fenced_expires_and_survives_restart`;
- `:1186 lease_arithmetic_overflow_fails_closed_without_reusing_generation`;
- `:1223 worker_registration_stores_only_hash_and_rotates_after_restart`;
- `:2967 accepted_gate_projects_run_status_and_survives_restart`;
- `:3472 receipt_rejects_implementer_self_review_and_role_collusion`;
- `:4244 candidate_outside_scope_and_symlink_are_rejected`;
- `:4463 model_call_reservations_settle_replay_and_fence_duplicates`;
- `:4512 model_call_budget_unknown_usage_and_ambiguity_fail_closed`.

**Action:** `KEEP-PROTECTED`, independent of file moves.

### 6.9 Repeated test matrices (consolidate, do not weaken)

The inline Rust suite contains several large single-mutation matrices. These
are real duplication of setup and assertion mechanics, but each mutation may
represent a distinct guard. Consolidate into tables only when every row keeps
its typed failure assertion:

- Subscription-funding refusal is re-tested at 20+ DB entry points:
  `native/src/db/model_calls.rs:2334,2356,2378,2469,2493,2516,2549,2583,2606,2626`
  and `native/src/db/provider_sessions.rs:2095,2429,2472,2491,2842,2887,3007,4146,4184,4204,4235,4325`.
- Salvage negatives: `native/src/db/tests.rs:3696,3706,3730,3753,3787,3806,3871,3881,3893,3909,3920,3930,3941,3977`.
- Reviewer finding/disposition gate matrix: `native/src/db/tests.rs:5138,5177,5244,5302,5347,5388,5442,5493`.
- Progress receipt matrix: `native/src/db/lead.rs:9947,9998,10044,10086,10221,10298`.
- Planner/triage truncation matrix: `native/src/bin/core.rs:24166,24180,33808,33873,33918,34020,34090,34149,34228,34259,34287,34337`.
- Autopilot replay/resume/no-extra-call matrix: `native/src/bin/core.rs:31333,31381,31485,31525,31564,31659,31725,31956,32149,32327`.
- Core route-auth boilerplate: `native/src/bin/core.rs:24514,24686,24722,24980,25358,25577,25634,26827,26878,26946,27036,27209,27265,27397,27544,27729,27989,28596,34975,37680,40745,40827,40872`.
- Runtime-broker cache/quarantine/volume/owner matrices:
  `native/src/bin/runtime_broker.rs:10083,10115,10143,10171,10203,10249,10297,10340,10391,10418,10491,7108,7150,7194,7249,7295,7339,6833,6910,6964,7034,7067,7385,9055`.
- Supervisor environment-check state matrix:
  `native/src/bin/supervisor.rs:2934,3003,3075,3167,3264,3369,3454,3529,3597`;
  its 25 ms polling sleeps at `:3150,3236,3256,3362` can become
  `Notify`/oneshot synchronization.

**Action:** `CONSOLIDATE` per layer into table-driven tests, keeping the
positive path and at least one exact denial per protected route. This is P1,
not a first-cut deletion.

### 6.10 Property-test gap

The only proptest block in the workspace is `factory-cli/src/text.rs:15-34`
(three invariants) plus one `insta` snapshot at `:37`. There are no property
tests for SSE framing bounds (`native/src/sse.rs`), replay redaction/ordering
(`native/src/replay.rs`), monetary ceilings (`native/src/execution_policy.rs`),
URL/argv normalization, or schema/domain normalization. `proptest` is already a
dev-dependency; no new framework is needed.

**Action:** `REPLACE` a small number of example-only boundary tests with
property tests where the invariant is algebraic (conservation, monotonicity,
round-trip, bounded output). Keep the existing examples for diagnostics.

## 7. Python builder and E2E harness findings

### 7.1 Real duplication

The Python suite has substantial, concrete duplication:

- **Catalogue identity** is asserted twice: `test_license_policy.py:69
  test_catalog_is_versioned_hashed_and_unique` and `test_builder.py:1173
  test_license_catalog_and_profile_are_shared_and_legacy`. **CONSOLIDATE**:
  keep catalogue identity in the policy test; keep only the builder projection
  binding in the builder test.
- **33-entry closure fixture** is validated twice: `test_license_policy.py:225
  test_real_33_entry_inventory_is_allowed_in_the_closure` and
  `test_builder.py:1192 test_real_33_entry_inventory_is_accepted_by_the_shared_closure_catalog`.
- **`util-linux`/`Python-2.0`/`publicDomain` compound expressions** are
  repeated across `test_license_policy.py:203`, `:143` and `test_builder.py:1131`,
  `:1146`, `:1188-1190`.
- **Config builders** are reimplemented four times:
  `test_scenario.py:471 _config_for`, `test_start_path_contracts.py:30 config`,
  `test_cookie_handoff.py:23 _config`, `test_harness_environment_optin.py:25
  config`.
- **State doubles** are hand-written three times:
  `test_autonomous_stage_contracts.py:50`,
  `test_intake_context_order.py:44`, `test_start_path_contracts.py:483`, while
  `test_final_capture.py:105` uses the real `common.State`.
- **Autonomous context factory** is duplicated at
  `test_autonomous_stage_contracts.py:200` and
  `test_start_path_contracts.py:516`; the former is the richer owner.
- **Final-capture ordering** is duplicated at `test_final_capture.py:25/36/61/78`
  and `test_start_path_contracts.py:774/793`.
- **CLI argument fixtures** are repeated four times in
  `test_real_recovery.py:1797-1806`, `:1903-1913`, `:1923-1933`, `:1943-1953`.

**Action:** `CONSOLIDATE` behind shared test-support modules while retaining
distinct assertions and real-boundary tests. The Python suite is independent
from Rust; do not “consolidate” Rust and Python license tests into one language.
They protect separate implementations.

### 7.2 Tests without value or actively misleading

- `test_intake_context_order.py:252
  test_review_status_accepts_only_the_closed_approval_set` is defined **after**
  `if __name__ == "__main__": unittest.main()` and is a bare function, not a
  `TestCase` method. `unittest discover` does not collect it. It duplicates the
  behavioural test at `test_start_path_contracts.py:102
  test_review_status_accepts_only_the_closed_set`. **RETIRE-CANDIDATE** after
  confirming the substitute is in the canonical lane.
- `test_docs_contract.py:18/28` duplicates checks already run by
  `check-office-parity.py` and `test_check_office_parity.py:54`, and the YAML
  test skips when PyYAML is absent. **RETIRE-CANDIDATE** after the governance
  lane is confirmed as the sole oracle.
- `.github/scripts/test_check_pr_architecture_impact.py:223` parses workflow
  YAML text. It mirrors the workflow rather than exercising it. **REPLACE**
  with a check of the workflow’s actual inputs/decision function, or rely on
  the CI run.
- `test_builder.py:864` embeds the wrapper snippet and asserts the test’s own
  script; `:879` asserts generated Nix text substrings; `:604` asserts private
  builder expression strings. **REPLACE/MOVE** toward public boundary outputs.
- `test_model_fixture.py:249 documented_rust_contract_violations` is an explicit
  mirror of Rust validation rules. It is useful as a fixture contract but can
  drift from Core. **KEEP** the fixture contract; add a cross-language contract
  test or cite the Rust schema hash; do not treat it as Core acceptance.

### 7.3 Mocks that hide integration

- `test_start_path_contracts.py:65/71` and `:732-772` mock `_bounded_run`, so
  `podman ps`/logs and diagnostics argv are never exercised. A temp run dir plus
  a stub argv would close the gap cheaply.
- `test_lifecycle_supervision.py:194-216` and `:283-303` replace
  `common.run_supervised` and `common.subprocess.run`; `prebuild_sequential`
  never builds/lists a real image. The existing `test_wrapper.py` fake-PATH
  pattern is a cheap alternative.
- `test_real_recovery.py:1611/1729/1735` monkeypatches `_podman_compose` and
  `_container_health`; the restart barrier never observes a real container.
- `test_builder.py` patches `cli.nix_eval_json` in about 20 tests; real
  evaluation is only in the Nix-gated classes.
- `test_disk_budget.py:78/109/139` uses `FakeDu`/`SlowDu`/`TimeoutDu`; a real
  `du` on a temp dir is already used at `:39` and is cheap.

**Action:** `REPLACE` only where the real boundary is cheap and deterministic;
keep protocol mocks where they are the contract. This is a P2 activity.

### 7.4 Isolation and cleanup risks

- `test_builder.py:214,292,347,441,516,529,566,606,635,660,685,718,3127` uses
  `tempfile.mkdtemp()` without an `addCleanup`/`TemporaryDirectory`; `:1652`
  has a `setUp` without a removal tear-down.
- `test_scenario.py:477` leaks a temp root for some tests.
- Fixed paths/ports: `test_harness_environment_optin.py:26/33`,
  `test_start_path_contracts.py:31/38`, `test_cookie_handoff.py:31`,
  `test_scenario.py:485`, `test_real_recovery.py:1797-1953`.
- `.github/scripts/test_check_compose_policy.py:17` reads
  `COMPOSE_CONFIG_JSON` or `/tmp/compose.json`; `.github/scripts` tests depend on
  CWD.
- `test_model_fixture.py` mutates module-global `COUNTERS`/`ERRORS`/`CONTEXT_PATH`
  at `:427,681,700,811,874,902,936-937`.
- `test_intake_context_order.py:212` and `test_model_fixture.py:650` use
  `threading.Barrier` races over filesystem writes.
- `test_lifecycle_supervision.py:45` sleeps 1.2 s and asserts elapsed > 1.0 s;
  `:73/77` sleeps before PID liveness. These are wall-clock tests.

**Action:** `MOVE` to unique temp roots/ports, add cleanup, and replace
wall-clock sleeps with injected clocks or explicit barriers where the contract
allows. Keep the real-process tests where the process boundary is the point.

**First isolation refactor applied:** `test_harness_environment_optin.py` now
uses a per-test `TemporaryDirectory`, an ephemeral loopback port and a
subprocess-local temp root instead of `/tmp/factory-harness-optin-test` and
port 12345. The five assertions are unchanged. Canonical Compose evidence at
source `1a6cc94e`, opt-in test blob `b7d901eb`: 5 tests PASS, exit `0`, down
exit `0`, project resources empty. Log/metadata:
`/tmp/opencode/unit-test-plan/cutover-1a6cc94e/`.

## 8. Office findings

### 8.1 Monoliths

57 Vitest files contain 432 declared tests (about 445 cases after `it.each`):
55 jsdom files / 429 declared and 2 Chromium files / 3 tests. The large files
are:

- `office/src/views/Director.test.tsx` (49 tests + 3 cases, 2,036 lines; 15
  hoisted Core mocks, 38 `mockReset()` calls, ~380-line fixture preamble);
- `office/src/views/RequestWorkspace.test.tsx` (34, 1,393 lines; 13 hoisted
  mocks, ~260-line preamble);
- `office/src/views/Home.test.tsx` (25, 1,153 lines; ~274-line preamble);
- `office/src/i18n/owned-views.es.test.tsx` (5, 556 lines; ~40-method Core
  mock);
- `office/src/components/office/CampaignDelivery.test.tsx` (8, 579 lines).

`Requests.test.tsx` is **not** a monolith (80 lines / 2 tests).

**Action:** `MOVE` test groups into behavior-named files under the same Vitest
include pattern. No runner change; Vitest already discovers
`src/**/*.test.{ts,tsx}`.

### 8.2 Mock and harness duplication

- 27 view/component files call `vi.mock("../coreApi")` or equivalent. They
  define **28 local `CoreApiError` classes** and **32 `vi.hoisted` blocks**.
  Examples: `Director.test.tsx:17-33,35`, `RequestWorkspace.test.tsx:37`,
  `CampaignDetail.test.tsx:10-25`, `owned-views.es.test.tsx:26-111`,
  `Settings.test.tsx:9-30`.
- There is no shared Office test helper. `office/src/test/setup.ts` is six
  lines and only calls RTL `cleanup()`.
- 30 local `render*` helpers repeat `MemoryRouter` + `I18nProvider` (66 and 117
  references respectively). Examples: `Requests.test.tsx:50-58`,
  `DecisionInbox.test.tsx:144-150`, `Director.test.tsx:394-402`,
  `RequestWorkspace.test.tsx:264-280`, `Home.test.tsx:245-264`.
- `Project` fixtures are rebuilt in `Requests.test.tsx:18-25`,
  `Home.test.tsx:59-64`, `Projects.test.tsx:30-45`,
  `ProjectFiles.test.tsx:38-44`, `Issues.board.test.tsx:49-55`.
- Planning/readiness fixtures are duplicated between
  `RequestWorkspace.test.tsx:148-202` and `Director.test.tsx:281-368`;
  `SpecCheck` is duplicated at `RequestWorkspace.test.tsx:68-75` and
  `RequestPlan.test.tsx:11-18`.
- Spanish chrome assertions duplicate across 22 tests; exact duplicates exist
  at `Settings.test.tsx:270-300` vs `owned-views.es.test.tsx:516-539` and
  `ExecutionProfiles.test.tsx:579-596` vs `owned-views.es.test.tsx:540-555`.
- `Projects.test.tsx:104-112` sets `initialLocale="es"` for every test, then
  adds a separate Spanish test at `:136-157`; English Projects copy is not
  proven.

**Action:** `CONSOLIDATE` a typed `coreApi` mock factory, a `renderRoute`
helper, and fixture builders under `office/src/test/`. Keep per-test
overrides and user-visible copy assertions. Do not replace the HTTP contract
test with a module mock.

### 8.3 Implementation-mirroring assertions

The clearest candidates:

- `Director.test.tsx:1989-2002` calls exported production helpers
  `withParticipantFallback`/`reviewerAssignmentsMatch` and asserts their
  internal normalized object shape. **MOVE** to a pure utility test;
  **RETIRE-CANDIDATE** if the Director UI tests at `:2004-2035` already cover
  the outcome.
- `AgentOfficeIsometric.test.tsx:85-94,206-229` asserts a fingerprint of
  `data-slot-index/data-column/data-row/data-anchor-x/data-anchor-y`;
  `:155-164` counts private `.office-*` classes; `:318-379` asserts exact
  `data-zoom` strings and `transform` text. **REPLACE** with visible
  station/role assertions and the existing pure layout tests.
- `AppShell.test.tsx:142-144,281-291,306-308` asserts `.topbar-title`,
  `.app-shell--mobile-open` and `.workspace` inert via private selectors.
  **REPLACE** with heading/accessible-name and `inert` attribute assertions.
- `Button.test.tsx:16-18,60` asserts `ui-button--primary` and
  `.ui-button-spinner`; `Field.test.tsx:38-39` asserts
  `ui-visually-hidden`. **REPLACE** with accessible name/state and
  `aria-busy` assertions already available in the browser tests.
- `Runtime.test.tsx:205` asserts six `td[data-label]` cells;
  `RequestWorkspace.test.tsx:1193-1195` queries a raw anchor;
  `CancelCampaign.test.tsx:54-60` asserts `innerHTML === ""`.
  **REPLACE** with header/role/link/absence assertions.

### 8.4 API contract gap

`office/src/coreApi.ts` is 5,439 lines with more than 100 methods.
`coreApi.msw.test.ts` has six tests and covers only health and the plan-review
carrier. Its plan-review body is a hand-copied shape from
`native/src/bin/core.rs` at an old candidate (`:41-43`), not generated or
schema-bound. View mocks are untyped `vi.fn()` factories, so a view can pass
any shape at runtime.

**Action:** `KEEP` module mocks for pure UI rendering, but add MSW or captured
Core contract tests for the high-risk projections: request create/get/approve,
agentic planning/review, campaign detail/delivery, execution profiles,
request trace and participants. Do not claim `owned-views.es` as contract
coverage.

### 8.5 Browser-mode, accessibility, i18n and responsive coverage

Only two real-browser component files exist:
`DirectorTableRegion.browser.test.tsx` (1 test) and `Button.browser.test.tsx`
(2 tests). `npm run test:a11y` runs `axe-check.mjs`; it is an automated floor,
not a WCAG claim. It scans one root page plus the MCP gateway panel in
`rust-journey.mjs:417-434,505-519`. There is no axe coverage of Director,
Request Trace, Skills, Campaign, Home, Access & Devices or error/empty states;
`wave12-acceptance.mjs` runs no axe at all. Keyboard/focus coverage is limited
to the Button Tab test, one Director table assertion and one checkbox in
`wave12-acceptance.mjs:571-600`. There is no visual baseline comparison;
screenshots are captured only.

i18n: exact key/placeholder parity and locale persistence are well covered in
`i18n.test.tsx:17-70,105-166`, but 14 views have no Spanish render test, and
Settings/ExecutionProfiles Spanish coverage is duplicated.

Responsive: the only real rendered layout test is
`DirectorTableRegion.browser.test.tsx:36-61`; `Home.styles.test.ts` and
`CandidateDiff.styles.test.ts` read CSS source and assert text, not rendered
layout.

**Action:** `MEASURE` the browser lane; add browser-mode coverage only for
surfaces where focus/layout/portal behavior cannot be proved in jsdom. Keep the
axe floor, but do not describe it as full accessibility or responsive
coverage.

### 8.6 Time-based and global-state flakiness

`Director.test.tsx:1353` uses a real `window.setTimeout(..., 50)` to prove that
a second focus event did not issue a duplicate request. `Home.test.tsx:324/380/
421` uses fake timers and restores them in `finally`; `AgentOffice.test.tsx:472`
uses `shouldAdvanceTime`; `AgentOfficeIsometric.test.tsx:104-132` renders 30
avatars with a 15 s timeout.

`office/src/test/setup.ts` only calls `cleanup()`. It does not reset
`document.documentElement.lang`, theme/density datasets, `localStorage`,
`sessionStorage`, `navigator.clipboard` or `document.cookie`.
`CandidateDiff.test.tsx:150-162` defines `navigator.clipboard` and never
restores it; `coreApi.auth.test.ts:13-18` and `legacyCredentials.test.ts:17-22`
redefine `document.cookie`. This works under Vitest file isolation but breaks
under `isolate:false`.

`Home.styles.test.ts:4-6` and `CandidateDiff.styles.test.ts:4` read
`src/styles/...` relative to CWD, so they fail outside `office/`.

**Action:** `REPLACE` the real 50 ms negative wait with a deferred promise/fake
timer and an explicit “no second call” assertion; add global-state teardown to
`setup.ts` and fix the CWD-relative CSS reads. Keep the timer tests that are
properly restored.

## 9. Browser and Compose journey findings

### 9.1 Active vs manual

Active CI journeys:

- `office/e2e-browser/rust-journey.mjs` via `cargo xtask e2e office`
  (`xtask/src/e2e.rs:67`);
- `office/e2e-browser/intake-journey.mjs` **non-full only** via
  `cargo xtask e2e intake` (`xtask/src/e2e.rs:82`);
- `native/tests/browser.rs` managed-server lifecycle tests
  (`.github/workflows/native-rust.yml:130`).

Manual/evidence harnesses, not default CI coverage:

- `intake-journey.mjs` with `FACTORY_INTAKE_FULL=1` (`xtask/src/e2e.rs:91`) —
  Worker/verifier/reviewer/gate/restart browser coverage is manual only;
- `wave12-acceptance.mjs` (1,644 lines) — WP10 evidence, invoked by
  `office/e2e-browser/package.json:9` but not by any workflow;
- `one-prompt-autonomy.mjs` (1,556), `one-prompt-autonomy-contract.mjs` (649)
  and its `node --test` contract — manual Compose lane
  (`scripts/compose-oneprompt-uat.sh:192`);
- `office-home-fixture.mjs`, `office-home-visual-polish.mjs`,
  `office-conversation-home.mjs` — fixture screenshot/overflow evidence with
  **no runner**;
- `personal-access.mjs` and `delivery-policy.mjs` — manual journeys against a
  running candidate;
- `autonomous-intake-journey.mjs` — **orphaned**: the actual autonomous-intake
  scenario is implemented in Python (`scripts/e2e/compose_intake.py:818-1704`)
  and reports `"browser": "NOT_RUN"` (`:678`, `:1704`).

**Action:** `KEEP` the active journeys; `CLASSIFY` the manual harnesses as
evidence tooling, not suite coverage; `MEASURE` before wiring any of them into
default CI. `autonomous-intake-journey.mjs` is a `RETIRE-CANDIDATE` after the
Python substitute and owner confirmation; never delete it silently.

### 9.2 Overlap and duplication

- Three Home fixture/capture scripts duplicate the same mock Core graph,
  route table, banner and overflow reporter: `office-home-fixture.mjs:28-198`,
  `office-conversation-home.mjs:27-285`,
  `office-home-visual-polish.mjs:27-227`. **CONSOLIDATE** into one fixture
  module; keep the element-level overflow report.
- Nine independent Chromium launch/executable-discovery paths exist. The
  authoritative helper is `office/e2e-browser/harness.mjs:113-239`; copies
  include `rust-journey.mjs:236-264`, `intake-journey.mjs:812-837`,
  `wave12-acceptance.mjs:126-140`, `delivery-policy.mjs:23-45`,
  `personal-access.mjs:12-24`, `office-home-fixture.mjs:512-528`,
  `office-conversation-home.mjs:460-479`,
  `office-home-visual-polish.mjs:358-378` and
  `one-prompt-autonomy.mjs:203-236`. **CONSOLIDATE** on the harness helper,
  with context/storageState support where needed.
- `freePort`/`waitFor`/`waitForServer` are similarly repeated in
  `rust-journey.mjs:98-119`, `intake-journey.mjs:252-273`,
  `wave12-acceptance.mjs:81-124` and the three Home fixtures.
  **CONSOLIDATE** into `harness.mjs`.
- `intake-journey.mjs` contains its own fake model gateway
  (`:357-645`), Core/Worker launch, browser drive and environment helpers.
  `one-prompt-autonomy.mjs:493-552` and
  `scripts/compose-oneprompt-uat.sh` define a third version of the same
  deterministic prompt/check fixtures. **CONSOLIDATE** the fixture data.
- `intake-journey.mjs`, `one-prompt-autonomy.mjs` and
  `autonomous-intake-journey.mjs` overlap on Home → request → approval →
  Campaign. Keep `intake-journey` canonical; keep only the unique autonomy,
  counter, restart and negative assertions in `one-prompt`;
  `autonomous-intake-journey.mjs` is orphaned.
- `intake-journey.mjs:1170-1181` duplicates campaign-authorization schema
  assertions already in `one-prompt-autonomy-contract.mjs:632-648` and its
  contract test `:550-574`. **CONSOLIDATE** as a shared assertion.
- `intake-journey.mjs:1583-1637` hand-writes restart identity equality;
  `one-prompt-autonomy-contract.mjs:326-383` already has
  `assertStableSnapshot`. **CONSOLIDATE** on the contract helper.

**Action:** `CONSOLIDATE` helpers and fixtures; do not merge the journeys into
one process. Separate processes preserve failure locality and cleanup ownership.

### 9.3 Implementation-mirroring and smoke-only browser assertions

- `rust-journey.mjs:497-504` toggles theme/density, then only asserts that a
  heading still exists and axe is clean. It never proves the theme or density
  changed. **REPLACE** with a computed style/attribute assertion.
- `rust-journey.mjs:388-390` checks only an Issues heading and literal
  “GitHub setup”; `:575-578` checks only an Agent Office level-1 heading;
  `:392-415`, `:552-560` pin verbatim empty-state copy. **REPLACE** with board,
  filter, empty/error state and a real Agent Office participant assertion.
- `DirectorTableRegion.browser.test.tsx:57-61` asserts
  `getComputedStyle(td).display === "block"` and the literal 960 px breakpoint,
  mirroring `office/src/views/director.css:192,226,248`. **REPLACE** with a
  content-reachability/clipping oracle.
- `Button.browser.test.tsx:21-28` re-renders `busy` and asserts `aria-busy`;
  the genuinely browser-only part is the Tab focus at `:18-19`. **KEEP** the
  focus assertion; the prop-plumbing assertion overlaps
  `Button.test.tsx:35-64`.
- `delivery-policy.mjs:87-91` asserts only `toggles.count() >= 3`; it never
  saves, reloads or proves a kill-switch/risk-tier gate. **REPLACE** with a
  persistence and gate assertion.
- `personal-access.mjs:187-191` treats any alert as replay rejection.
  **REPLACE** with the exact replay error identity.
- `autonomous-intake-journey.mjs:170-182` swallows `networkidle` failure and
  accepts a body without “Blocked request” plus any of four labels; a blank/
  partial render can pass. **REPLACE** with a typed state assertion.
- `wave12-acceptance.mjs:1489-1508` is a body-text placeholder regex;
  `:1510-1538` is a one-page accessible-name DOM scan. These are smoke checks,
  not journey oracles. **KEEP** as diagnostics; do not count as acceptance.

### 9.4 Flakiness, ports and cleanup

`intake-journey.mjs` uses bounded `waitForValue` deadlines (`:716`, `:1004`),
dynamic ports (`:252`) and process cleanup (`:679`). `native/tests/browser.rs`
serializes browser tests behind `BROWSER_TEST_LOCK` (`:40-43`), uses unique
temp roots/ports (`:19`, `:47`) and models missing tooling as `NOT_TESTED`
(`:307`). These are reasonable guards; keep them.

Risks:

- Fixed ports: `office-home-fixture.mjs:19` (5199),
  `office-home-visual-polish.mjs:18` (5201),
  `office-conversation-home.mjs:18` (5202); `delivery-policy.mjs:11` and
  `personal-access.mjs:6` both default to `127.0.0.1:8893`.
- `wave12-acceptance.mjs:26-28,142-146,1590-1600` writes screenshots/manifest
  into tracked `docs/evidence/...`; a rerun overwrites evidence.
- `personal-access.mjs:318-324` writes failure screenshots to fixed
  `/tmp/prC-*.png`.
- `intake-journey.mjs:658-677` waits for child exit with no timeout;
  `one-prompt-autonomy.mjs:75` applies a 30-minute default to every wait.
- `office-home-fixture.mjs:610-613` sends `SIGTERM` to Vite but never waits or
  verifies closure.
- `rust-journey.mjs:28-31` uses raw `tmpdir()`; `wave12-acceptance.mjs:29-32`
  defaults to `/tmp/opencode`.
- `autonomous-intake-journey.mjs:45` hard-codes a host-specific
  `/home/factory/.cache/ms-playwright/...` path.

**Action:** `MOVE` to unique temp/evidence roots, bound every child wait, and
verify cleanup. `KEEP` the browser serial guard until isolation is measured.

## 10. Test execution and cost findings

### 10.1 Canonical lanes

- Rust: `cargo test --workspace --locked --features test-support` (CI
  `.github/workflows/native-rust.yml:51`); container lane uses
  `cargo xtask check-container` (`xtask/src/check.rs:55`).
- Office: `npm --prefix office test` (Vitest jsdom), `npm run test:browser`,
  `npm run test:a11y`, `npm run lint:typed`, `npm run knip`.
- Python: `python3 -m unittest discover -s scripts/e2e/tests -v` and builder
  tests via `deploy/environment-builder/tests`.
- E2E: `cargo xtask e2e recovery|dispatch|negatives|provider|office|intake|
  intake-full|scenario`.

No nextest configuration exists. Do not introduce one as part of this plan;
use the existing Cargo/Vitest/unittest selectors.

### 10.2 Known cost/selection issues

- `xtask/src/check.rs:73-92` skips nine named tests in the container lane
  because the container lacks host user-namespace/bwrap capability. The host
  Rust lane runs them. This is intentional, but the skip is not surfaced as
  `NOT_TESTED`; it is a named exclusion.
- **Feature-gated targets:** `e2e_fixture_dispatch.rs`,
  `e2e_dispatch_negative.rs` and `e2e_cap014.rs` are intentionally empty
  without `--features test-support` (20 expected tests: 13 + 5 + 2). The
  required CI Tests lane includes the feature. `verify-candidate.sh` and the
  manual Podman lane omit it for different scopes and do not claim those
  guards; they must not be described as workspace/CI equivalence. The
  developer `cargo test --workspace --locked` documentation should add the
  feature; this is a documentation gap, not a universal P0 gate defect.
- Python `test_check_compose_policy.py` is executed three times with different
  generated Compose configs (`.github/workflows/native-rust.yml:81-90`), each
  run re-executing all 41 tests. Historical measured runs: 36 tests in 6.342 s
  and 7.739 s (`docs/evidence/quality-wave12-chaos-2026-11-10/acceptance.log:1456,1466`);
  this is historical, not a current-base claim.
- Manual-only lanes that look like coverage but are not in a required workflow:
  `deploy/environment-builder/tests` (113 tests), `office/e2e-browser`
  `test:close`/`test:launch`, `one-prompt-autonomy.contract.test.mjs`,
  `scripts/ci/semgrep.sh`, `scripts/ci/mutation-sample.sh`,
  `scripts/quality-wave12-acceptance.sh`, `scripts/reset-test-data.test.sh`,
  `wave12-acceptance.mjs` and `intake-full`.
- 24 Rust integration files / 19 targets exist under `native/tests/`; each
  links the library. The cost is plausible but **NOT_MEASURED** at this base.

### 10.3 Historical measurements (not current-base claims)

The only high-resolution recorded run is
`docs/evidence/quality-wave12-chaos-2026-11-10/acceptance.log` at historical
candidate `97690f48` (2026-11-10):

- `cargo test -p factory-native --lib`: 831 passed, 4 ignored, 150.97 s
  (`:873-875`);
- `factory-core` bin: 39 tests in 15.18 s (`:955`); runtime-broker bin:
  29 tests in 4.78 s (`:1068`); supervisor/verifier/worker bins under 0.1 s;
- bins overall: 20 s (`:1129`);
- targeted/filtered runs: 0–7 s each (`:1193-1320`);
- Office jsdom: 46 files / 317 tests, 9.75 s (`:1412-1428`);
- Compose policy: 6.342 s and 7.739 s (`:1456,1466`);
- overall manifest `durationSeconds: 228`
  (`docs/evidence/quality-wave12-chaos-2026-11-10/manifest.json`).

Older workspace logs record 236 tests in 5.19 s and 218 tests in 3.83 s
(`docs/evidence/managed-live-uat-2026-10-26/workspace-tests.log:312`,
`docs/evidence/f1-s4-live-uat-2026-10-25/workspace-tests.log:265`). Compose
browser UAT wall clock was about 35 s in three 2026-10 recordings
(`docs/evidence/compose-browser-uat-2026-11-08/compose-browser-uat.json`, etc.).

These are provenance, not current performance. The current tree has 57 Office
test files, 1,650 Rust annotations and additional tests; no current timing
exists.

### 10.4 Measurement plan, to run only in a Root-approved window

No full target-suite measurement is authorized while ownership `98` and
adapter `7695` are active. The authorized light window ran only the two
coordinator tests in the canonical Compose dev image; §14 records the exact
command, image ID, source/tree, test blob, exit and cleanup. The following
broader measurements are deferred:

1. `cargo test --workspace --locked --features test-support -- --list` and
   `cargo test --no-run` for inventory/compile cost.
2. Per-target wall time with the shell `time` builtin or `/usr/bin/time` in the
   canonical container; record target, filter, exit and skip status.
3. Office: existing Vitest reporter and `npm run test:browser`; record file
   durations, not estimates.
4. Python: `python3 -m unittest ... -v` with wall time per module.
5. Browser/E2E: `cargo xtask e2e ...` with wall time and cleanup evidence.
6. Store results as candidate-bound evidence; do not reuse historical durations
   as current proof.

## 11. Prioritized waves

### Wave 0 — inventory and guardrails (this document)

- Publish this plan and the machine-readable inventory.
- Publish the automation ownership map and safe-cutover actions.
- No test/source changes.

### Wave 1 — P0 isolation and truthful status (highest risk reduction)

1. Verify the required Rust lane includes `--features test-support`; add an
   expected-count guard only if a required lane is changed to omit it. Treat
   feature-off zero tests as intentional configuration, not a universal defect.
2. Guard or centralize process-global test environment mutation in
   `native/src/bin/core.rs`.
3. Move optional external tests from early-return “pass” to explicit
   ignored/opt-in lanes; make skip status truthful.
4. Replace real-time negative waits such as `Director.test.tsx:1353` with
   deterministic timers/deferred promises.
5. Fix fixed ports 18080/18081 in `provider_sandbox.rs`, shared
   `FACTORY_PROJECTS_ROOT = temp_dir()` roots, and leaked temp roots/fixed
   ports in Python/Office tests.

These changes preserve assertions and do not reduce coverage.

### Wave 2 — P1 structure and consolidation (fast feedback)

1. Split `core.rs`, `db/tests.rs` and `runtime_broker.rs` test modules by
   behavior; same assertions.
2. Split `Director.test.tsx`, `RequestWorkspace.test.tsx` and `Home.test.tsx`
   by concern.
3. Split `test_builder.py`, `test_real_recovery.py` and
   `test_start_path_contracts.py` by responsibility; add shared Python fixtures.
4. Consolidate the Python duplication list in §7.1 and the Office mock factory.
5. Extract shared browser launch/fixture helpers without merging journeys.

### Wave 3 — P2 replacement and retirement (only after evidence)

1. Replace the few implementation-mirror tests named in §7.2 and §8.3 with
   observable boundary tests.
2. Replace mock-only coordination tests where a cheap real temp/PATH boundary
   exists.
3. Retire only the `RETIRE-CANDIDATE` items whose substitute passes the gate in
   §12.

## 12. Demonstrable retirement gate

A test may be retired only when all of the following hold on an exact candidate:

1. The invariant and layer are recorded in the inventory, and the test is not
   the sole `KEEP-PROTECTED` negative.
2. A named substitute test exists in a canonical default lane (not skipped by
   an environment variable) and asserts the same behavior.
3. The substitute fails when the behavior is deliberately broken (mutation
   sample or a reviewed fault injection) and passes on the candidate.
4. The candidate has at least three consecutive recorded runs in the relevant
   lane without a unique failure attributable to the test; if no such history
   exists, the retirement waits.
5. Security, authority, idempotency, restart and cleanup negatives are
   explicitly reviewed by Reviewer70; they are not eligible for retirement by
   coverage math alone.
6. No coverage, assertion, risk or gate threshold is lowered. If a coverage
   tool is later introduced, before/after reports must be compared.
7. The removal is a normal reviewed change with rollback; no test is deleted in
   the same change that first introduces its substitute without a separate
   verification pass.

## 13. Suite selection and isolation rules

- Prefer the narrowest existing selector: `cargo test -p factory-native --lib`
  or `--test <target>`; `cargo test <filter>`; `npm --prefix office test --
  <path>`; `python3 -m unittest <module>`; `cargo xtask e2e <journey>`.
- New/changed tests must run in the same canonical lane as their peers; do not
  create a CI-only command.
- Unique temp root, port, Compose project, volume and browser profile per test
  run. Use ownership markers where the harness already provides them.
- Process-global environment mutation must be serialized or removed. A test
  that needs a different process environment belongs in a separate integration
  binary or an explicit opt-in lane.
- A skipped/blocked external test must be reported as skipped/`NOT_TESTED`, not
  as a green assertion.
- Keep independent assertions in the test suite; xtask may launch and aggregate
  but must not become the only oracle.

## 14. Automation ownership map and first cutover

The readable map is summarized below; exact callers/resources are in
[automation-ownership-map.json](automation-ownership-map.json).

| Script family | Current role | Target |
|---|---|---|
| `scripts/e2e/*.py` (`scenario`, `common`, `compose_intake`, `real_recovery`, `cassette`) | Active E2E coordination/test harness; already reachable via `cargo xtask e2e scenario` | Keep Python for stage logic/fixtures; keep assertions independent; do not port wholesale to Rust |
| `scripts/e2e/tests/*.py` | Independent test assertions | Keep; consolidate helpers, never move assertions into xtask only |
| `xtask/src/bin/factory-e2e.rs` | Host trusted bootstrap artifact, built in dev container | LEVEL B; only `up`/`down`/`restart-core`/read-only `status`; no socket, no product dependency; host run after Reviewer70 |
| `native/src/bin/e2e_coordinator.rs` | In-Compose Rust HTTP/readiness/JSON coordinator | Runs inside Compose; no Podman/Compose client or socket; Python oracles stay independent |
| `scripts/fixtures/*` | Model/cassette fixtures | Keep; contract-test them |
| `scripts/compose-e2e.sh` | **RETAINED** compatibility shim; delegates to the Python runner | Keep; canonical developer command is `cargo xtask e2e scenario`; host CI calls `python3 scripts/e2e/scenario.py` directly |
| `scripts/quality-wave12-acceptance.sh` | Cross-tool manual acceptance/evidence harness | Candidate for an xtask evidence command or archive; do not port before measurement and owner decision |
| `scripts/compose-oneprompt-uat.sh`, `compose-browser-uat.sh`, `developer-preview-uat.sh` | Manual Compose/browser UAT coordination | Candidate for existing/new xtask E2E command after a Root window; keep product/browser assertions in their own harness |
| `scripts/ci/*.sh` | CI entrypoints/canonical lanes | Keep; CI owns invocation |
| `scripts/reset-test-data.*` | Destructive test-data reset coordination | Product/operator command candidate in Rust `factory` CLI, not xtask; protected destructive semantics |
| `scripts/environment-builder*`, `environment-check-reproduce.sh` | Builder/forbidden ownership; `environment-check-reproduce.sh` remains `ACTIVE-MANUAL` | Retained; do not touch in this programme |
| `scripts/identity-facts-*` | Podman/identity evidence | Do not touch in this programme |
| `scripts/real-provider-uat.*` | Independent provider UAT | Keep Node/Shell; separate authorization lane |

### 14.1 Ownership findings

- `scripts/quality-wave12-acceptance.sh` is a second cross-tool runner
  duplicating `cargo xtask check`, `scripts/ci/quality-harness.sh` and CI. It
  has no workflow caller; archive/historical is the recommended target, but
  `quality-wave12-acceptance.test.sh` is its only semantic oracle and must be
  preserved.
- `scripts/ci/semgrep.sh`, `scripts/ci/mutation-sample.sh` and
  `scripts/ci/dependency-policy.sh` are documented but have no workflow caller
  (the workflow runs `cargo deny` inline). Decide one owner; do not add a new
  xtask umbrella.
- `scripts/sec01-poc-broker.sh` has no caller and no cleanup trap
  (`:16`, fixed container `:97`); it is historical under ADR-0035.
- `scripts/e2e/real-recovery-provision.sh:286` writes `operator.token` with no
  EXIT trap; this is a credential-cleanup risk, not a port candidate.
- `scripts/compose-office-smoke.mjs:79` and
  `scripts/compose-onboarding-smoke.mjs:62` reference an undefined `objective`
  after their assertions, so two gate-listed smoke paths cannot currently
  report PASS. Fix them before citing them as acceptance.
- `scripts/fixtures/s4a-ui`, `s4c-calculator` and `s4c-vlog` have no code
  caller (history doc only). Archive or explicitly wire; do not delete without
  a recorded owner decision.
- `scripts/reset-test-data.{sh,py}` is product/operator lifecycle logic, not
  xtask coordination. A future move belongs in the Rust `factory` CLI, with
  `scripts/reset-test-data.test.sh` preserved as the oracle until equivalent
  Rust coverage exists.
- `deploy/environment-builder/**`, `scripts/environment-builder*`,
  `scripts/environment-check-reproduce.sh` and `scripts/identity-facts-*` are
  outside this programme (forbidden builder/Podman ownership).

**First action (cutover implemented):** the Shell compatibility shim
`scripts/compose-e2e.sh` is **retained**; it only execs the authoritative
Python coordinator `scripts/e2e/scenario.py`. Developers use
`cargo xtask e2e scenario`, and the host-only Compose CI lane calls the Python
runner directly. There is no second scenario implementation.

`scripts/e2e/tests/test_coordinator_contract.py` now has three cutover checks:

1. positive canonical runner `--list`/`--help`: exit 0, non-empty output,
   known stages/usage;
2. the retained wrapper delegates to the runner with identical `--list` and
   `--help` output and exit codes;
3. a missing authoritative runner raises `AssertionError`, never `SkipTest`.

Canonical Compose evidence at source `1a6cc94e`, tree `dc68e93b`, coordinator
test blob `299eaaf4`, opt-in test blob `b7d901eb`, image
`software-factory-dev:local`
(`43cebaa1770f687c7b25edf457db0e0a54207ff04112a28b1e8fb1325ce69bdc`):
project `factory-unit-test-plan-cutover-1a6cc94e`, exit `0`; 2 coordinator
tests in `0.437 s` and 5 opt-in tests in `0.187 s`; down exit `0`; project
containers/networks/volumes empty. Log:
`/tmp/opencode/unit-test-plan/cutover-1a6cc94e/run.log`, SHA-256
`1115f2f1d2a911112450fa04671897a468d368ce58c8cb59e3c8249b12deb5b0`.

The earlier `048c082f` run covered wrapper/runner equivalence under the earlier
wrapper-retention state. It remains historical provenance for that earlier
blob; it is not evidence for this base. The current contract test restores the
equivalence check against the retained shim.

**Cutover applied:**

1. `office-parity.json` (CAP-011, CAP-045) and `capabilities.yaml:2211`
   reference `scripts/e2e/scenario.py` only as deterministic fixture/runtime
   acceptance. It never executes a browser, so it is not listed as Office
   browser acceptance; the browser lanes remain the `*.mjs` smoke scripts and
   Office component tests.
2. `.github/scripts/check-pr-architecture-impact.py` and its test now use a
   containerized `podman compose ... cargo xtask check` example instead of the
   removed wrapper.
3. `.github/workflows/compose-e2e.yml` calls `python3 scripts/e2e/scenario.py`
   directly; that host lane installs no Rust toolchain.
4. Current docs and `AGENTS.md` name `cargo xtask e2e scenario` as canonical.
5. Python stage assertions and independent tests are unchanged.
6. The coordinator contract test now enforces wrapper delegation equivalence
   and runner fail-closed behavior.

This is coordination consolidation, not a test migration; no protected
assertion or quality-policy rule was weakened.

### 14.2 Rust launcher first slice (LEVEL B)

Implemented two separated artifacts:

- **Host bootstrap:** `xtask/src/bin/factory-e2e.rs` (binary `factory-e2e`),
  built in the development container. It owns exactly the existing host
  Podman/Compose lifecycle: `up`, `down`, `restart-core` and read-only
  `status`, with unique project/port/run-root ownership and scoped cleanup.
  No Podman socket is mounted into a container, no privileged coordinator or
  second engine is added, and it is not a product dependency.
- **In-Compose coordinator:** `native/src/bin/e2e_coordinator.rs` (binary
  `factory-e2e-core`), running on the Compose control network. It owns
  readiness, dotted JSON-path lookup, typed expected-value checks and bounded
  waits. It has no Podman/Compose client and no socket.

Placement assessment: [e2e-rust-launcher-placement.md](e2e-rust-launcher-placement.md).
Host execution is optional development convenience and remains
`PENDING_REVIEW70`; the Python stage assertions remain independent oracles.
Container evidence at source `b1a29c1b` (tree `cd59780a`):

- host bootstrap `factory-e2e`: 7 Rust tests PASS, fmt/clippy PASS;
- in-Compose `factory-e2e-core`: 23 Rust tests PASS, fmt/clippy PASS;
- CLI `list`/`help` PASS.

Compiled coordination checkpoint at source `b1a29c1b` (tree `cd59780a`) with
`CARGO_TARGET_DIR=/target/automation`; status `COMPILED_NOT_HOST_EXECUTED`:

- `factory-e2e plan --from STAGE --to STAGE` for inclusive stage planning;
- shadow Rust stage bodies (not canonical): `prepare`, `import`, `settings`,
  `intake`, `assess`, `approve`, `gate`, `restart`, `summary`; Python remains
  canonical until atomic parity/cutover;
- shadow `summary` is diagnostic only and never Quality Gate acceptance;
- `factory-e2e-core cassette --path FILE` for provider-cassette shape,
  Python-compatible canonical hashing, secret redaction and byte bounds;
- `e2e-core` one-shot Compose profile on `factory-control`, read-only,
  `cap_drop: ALL`, no-new-privileges, no socket, running the built artifact;
  `podman compose config --profile e2e-core` PASS;
- host bootstrap has no arbitrary `run`/oracle command, validates ownership
  before `down -v`, and sets the required Git/model directories for `up`;
- in-Compose HTTP uses an allowlisted host, redirects disabled, bounded wait
  with transient retry.

No Python bridge is used. Python stage bodies and independent oracles remain
authoritative until cutover evidence. No product dependency on `xtask` was
introduced.

Repair checkpoint `0d0b6e1f` addresses reviewer AUT-F1…F11 in source: missing
`optional_flag`, one-shot Compose service, removal of arbitrary host `run`,
ownership check before `down -v`, Git/model directory provisioning, post-down
empty verification, Python-compatible cassette hashing, bounded retry, host
allowlist/redirect-off, cassette byte bounds and negative tests.

The later checkpoint `ba3dedff` adds shadow Rust `prepare`/`summary` stage
bodies and addresses addendum R1–R7: exact typed ownership lines with prefix
tests, read-only repo/target mounts plus non-root user and a shared scoped run
root, Python-canonical stage ownership until atomic cutover, summary as
`PARTIAL`/`DIAGNOSTIC_ONLY_NOT_QUALITY_GATE`, missing `dirty` as non-clean,
`--profile e2e-core` docs, Python float exponent hashing, and no
compile/service/cleanup claim.

These checkpoints are **compiled and unit-tested** at `b1a29c1b` with an
isolated target; they are **not host-executed and not container-validated as a
journey**. Do not treat them as PASS or acceptance. The post-review repair
commit adds fixture guards, run-root containment on every destructive/lifecycle
path, receipt-to-candidate commit binding (with a mock gate/summary test), and
root refusal on every lifecycle command.

## 15. Open questions for Root and Reviewer70

- Are any out-of-repo callers still invoking the retained
  `scripts/compose-e2e.sh` shim? In-repo callers use the canonical runner or
  the delegating shim.
- Which manual browser harnesses are still required for evidence? Which are
  dead/unwired?
- What measurement window is authorized for the Rust/Office/Python suites?
- Which of the `RETIRE-CANDIDATE` items have owner value despite overlapping
  tests?

## 16. Evidence for this cut

- Static inventory commands: `rg`, `find`, `wc`, `git blame`/`git log`, all
  read-only.
- Canonical Compose dev-image run at source `1a6cc94e`, tree `dc68e93b`,
  coordinator blob `299eaaf4`, opt-in blob `b7d901eb`, image ID
  `43cebaa1770f687c7b25edf457db0e0a54207ff04112a28b1e8fb1325ce69bdc`,
  project `factory-unit-test-plan-cutover-1a6cc94e`, exit `0`; 2 coordinator
  tests `0.437 s`; 5 opt-in tests `0.187 s`; down exit `0`; project
  containers/networks/volumes empty. Log/metadata under
  `/tmp/opencode/unit-test-plan/cutover-1a6cc94e/`.
- Historical `048c082f` canonical run (pre-cutover wrapper equivalence) is
  retained only as provenance; it is not evidence for the retirement.
- Rust launcher slice at source `6d34ea8e`: host bootstrap 4 tests PASS and
  in-Compose coordinator 3 tests PASS; both fmt/clippy PASS; CLI list/help
  PASS. Logs under `/tmp/opencode/unit-test-plan/rust-e2e/`.
- Host bootstrap execution is **not** claimed; it remains pending Reviewer70.
- No Office/browser/full-suite execution. Historical durations are read from
  existing evidence and are not attributed to this head.
- Base tree: `12f42093`.
- Candidate doc SHA/tree recorded in the handoff; a docs-only follow-up does
  not change the tested blob.
