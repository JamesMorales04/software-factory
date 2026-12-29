# Office Phase 2 UAT — 2026-12-28

**Branch:** `uat/main-pr128-2026-12-24`
**Base:** `1854e0be` (follows the 2026-12-24/25 real Office UAT report)
**Office:** `http://127.0.0.1:8893`
**Provider/model (real campaign lanes):** `opencode-go` / `deepseek-v4.1-flash` through the real OpenAI-compatible provider connection; fixture/test-support lanes are labelled explicitly.
**Scope:** execute Sprint 1 (findings #53 and #54), then Phase 2 live UAT for the flows not exercised in the 2026-12-25 report.

## Product fixes integrated in this phase

| Finding / gap | Commit | Summary | Regression evidence |
| --- | --- | --- | --- |
| #54 dependent/verify-only WorkGraph units | `2e219534` | Units attach candidates without succeeding or scheduling dependents; only deterministic Gate ACCEPTED succeeds a unit and schedules dependents atomically. Single dependent unit inherits the accepted parent candidate as its derived ActionSpec base; multiple dependencies fail closed; verification-only units rejected in Planner validation/materialization and prompts. | `db::agent_workgraph::tests` 42 passed; `agentic::tests` 21 passed; planner repair tests; live FormalSpec two-unit campaign evidence below. |
| Office planning policy + OpenSpec UI | `8b8041e3`, compile fix `f6ae70da` | ProjectDetail edits `planning.openspecRequired`, required reviewers/artifacts, max Planner repair attempts; `OpenSpecPanel` reads projection/hashes/validation/archive, archive requires confirmation and refreshed exact binding; generated DTO parity. | Office full suite 80 files / 671 tests passed; typecheck/lint/lint:typed/build passed. |
| #53 owner plan review blocked by environment lock | `1ad67624` | Split request planning lock from per-request environment lock; `review_agentic_plan` records owner decision under short lock without model/builder; `AutopilotFlight` remembers approval wakeup during active run; environment re-reads durable review; local-only preflight preserves typed blocker response; recompile uses environment→request lock order. | `owner_plan_review_records_while_environment_build_holds_the_environment_lock`, `approved_plan_waits_for_one_environment_build_and_never_starts_a_campaign_early`; full Core test-support suite 182 passed; live decision latency 54/50/51 ms (attempt 3; earlier 591/131/87 ms). |
| Profile `reviewPolicy` not propagated to frozen plan/participant/Gate | `dc0267f7` | `required_reviewers_for_profile`; frozen profile policy propagated into PLAN/DOD/readiness/participant plan/projection/portfolio; planner context gets `reviewPolicy` + effective `reviewFloor`. | `profile_review_policy_roles_reach_frozen_plan_participant_and_readiness`, `planner_review_floor_requires_and_persists_profile_extra_specialization`, `planning::route::tests` 19 passed; live six-role plan below. |
| #55 canonical review retry loop after Campaign cancel | `3142a32a` | Canonical queue/driver require authorized non-terminal Campaign with active Lead request; terminal/withdrawn Campaigns excluded; defensive skip before provider call. | `canonical_review_queue_excludes_terminal_and_withdrawn_campaigns`, `review_candidate_skips_terminal_campaign_without_provider_call`; live log check after restart 0 warnings. |
| COMBINED reviewer mode not wired in Core | `4837a330`, test fix `55d891c4` | Validated Planner `reviewPlan` preserved in WorkGraph and PLAN artifact; canonical driver selects COMBINED one-member fleet, one session/principal, combined receipt + aggregation + Gate; independence-requiring floors reject COMBINED before provider calls; independent path unchanged. | `agent_runtime::canonical_review` 4 passed (combined, floor rejection, independent legacy, terminal skip); `review_fleet::tests` 32 passed; live combined flow below. |
| Portfolio regression found by merged Core suite | `f287113b` | Portfolio skips a request whose frozen profile cannot be resolved instead of failing the entire `/agentic/portfolio` response (p1a fixture regression). | `p1a_seed_creates_v2_proposal_and_projection_states`; full Core test-support suite 182 passed. |
| #57 real-model triage below deterministic floor | `5b22626e` | Triage verdict validation accepts advisory raw model route/assurance below the deterministic floor; merge/promote still raises the floor before routing; regression test. | `triage_verdict_validation_accepts_advisory_model_below_floor`, `campaign_preparation_applies_the_core_route_floor_before_lead_routing`; live resume `formal-attempt2/phase2-formal-resume.json` (Prepare role runtime 200, WorkGraph materialized, no claim loop). |
| #58 multi-unit reviewer scope | `3b0fd4c6` | Canonical reviewer bundle spec is scoped to the candidate's materialized WorkUnit (`workUnitScope`, filtered requirements) and the review handoff binds `constraints.work_unit_id`; other units in the same WorkGraph are deferred, not findings for this candidate. | `review_bundle_is_scoped_to_the_candidate_work_unit_and_projects_reviewer_evidence`; `agent_runtime::canonical_review::tests` 5 passed; `review_fleet::tests` 32 passed; `agent_assets::tests` 16 passed; live FormalSpec attempt 3 PASS (`phase2-formal-finalize.json`). |
| #59 canonical reviewer evidence projection | `3b0fd4c6` | `reviewerEvidence` in the request projection decodes canonical `role_verdicts` (including COMBINED specialization expansion) instead of only legacy `quality_receipts`, so Office no longer reports zero/missing reviewer receipts after canonical review. | same regression test; live FormalSpec (6 independent receipts, `independentReviewerCount=6`) and COMBINED (4 specialization entries from one receipt/principal) PASS; `formal-attempt2/phase2-canonical-reviewer-evidence-projection.json`. |
| #60 premature request completion on multi-unit WorkGraph | `d4b061f5` | Request projection suppresses an `ACCEPTED` gate outcome for completion while materialized WorkGraph units still have active work (`PENDING` or non-settled `RUNNING` Runs); settled legacy blocked runs with a resolved Owner hold no longer keep old accepted requests executing. | extended `dependent_unit_waits_for_parent_gate_acceptance_and_inherits_accepted_base`, new `resolved_progress_hold_on_blocked_legacy_unit_keeps_accepted_projection`; live FormalSpec multi-unit transition and legacy request `3bc7ce85...` COMPLETED after final restart. |

## Flow matrix

| Flow | Status | Evidence / notes |
| --- | --- | --- |
| #53 owner plan review decoupled from environment prep | PASS | `phase2-formal-setup.json`, `phase2-formal-campaign.json` (attempt 3): CHANGES_REQUESTED 54 ms / REJECTED 50 ms / OWNER_APPROVED 51 ms HTTP 200 + `reviewRecorded:true`; Campaign started only after FROZEN environment + owner exception; earlier attempt 2 also recorded 591/131/87 ms. |
| #54 WorkGraph dependent unit lifecycle / inheritance | PASS | `formal-attempt2/phase2-formal-resume.json`, `phase2-formal-finalize.json`: `discount-policy-core` Gate ACCEPTED -> unit SUCCEEDED -> dependent `discount-policy-docs` scheduled on inherited accepted base `5aa504eea9c031510e4bd5fb42de577ccb20d89b` (!= root `30839fe1...`) -> its own Gate ACCEPTED (`9ef89293-...`, commit `66c1eeee...`) -> unit SUCCEEDED; 0 open holds; all units SUCCEEDED. |
| Formal Spec / OpenSpec / UAT Independent Six / Security+Operability real campaign | PASS | `phase2-formal-setup.json`, `phase2-formal-exception.json`, `phase2-formal-campaign.json`, `phase2-formal-finalize.json`: request `9c489d82-...` COMPLETED; Campaign `cbfd75c9-...`; six frozen roles in PLAN (`FUNCTIONAL`, `ARCHITECTURE`, `CODE_QUALITY`, `SECURITY`, `TESTING`, `OPERABILITY`), six independent reviewer sessions/receipts PASS on core candidate `19932f42...` and six PASS on final docs candidate `9ef89293...` (`independentReviewerCount=6`, `reviewerEvidence` projected); Security override `thinking=high` configured/used; OpenSpec projection `request-9c489d821f9c4f96` rev 1 validated and archived via Office UI; `formal-attempt2/phase2-formal-attempt2-diagnostics.json` archived failed pre-fix attempt. |
| OpenSpec `openspec validate --strict` Compose job | FAIL (finding #56) | `openspec-validate-output.json`: coreResponse/versionPinned/artifactHashesMatch/workspaceCleaned true; openspecValidate false (lowercase `must` instead of RFC 2119 `SHALL`/`MUST`). |
| Reviewer COMBINED mode live | PASS | `phase2-combined.json`: request `ed9c2849-...` COMPLETED, Campaign `b1513ce3-...`, PLAN lane `DELEGATED` `reviewPlan.requestedMode: "COMBINED"` with 4 required specializations; one reviewer session `session-3b830acf...` principal `reviewer-process` mode `COMBINED`, one combined receipt/verdict expanded in `reviewerEvidence` across all 4 roles; Gate ACCEPTED candidate `f9b184b2-...` commit `7a4fc768...`; project `Require OpenSpec` disabled via ProjectDetail UI; Prepare role runtime via UI; 0 browser/page errors. |
| Owner plan review changes / reject / re-approval | PASS | live via RequestWorkspace inline form (`phase2-formal-campaign.json`); stale revision covered by Core/Office tests. |
| Finding dispositions (RESOLVED/REFUTED) | NOT_TESTED live | Standard Office/Core tests pass; wave12 UI fixture blocked by fixture profile incompatibility (`stored execution profile content is invalid`), not product flow. |
| Progress hold resolution (`CANCELLED`) | PASS | `phase2-progress-hold.json`: resolved residual hold on Campaign `663adc1f...` via Office; empty-reason validation; reload persisted; zero open holds. |
| Local folder import + Project Files | PASS | `phase2-import-files.json`: directory picker stub fixture, skipped node_modules, tree/Markdown/source/filter/exact ref deep link + reload, no browser errors. |
| Cancel Campaign / withdraw Request / deep links | PASS | `phase2-cancel-links.json`: Campaign `e40cfc86...` cancelled via UI; request `9b4d6eb9...` withdrawn via UI; six deep links + reload + non-hash redirect; no errors. |
| Restart persistence | PASS | Final Core image `ed3890f3b137` restarted (preserving volumes): `phase2-restart-persistence-legacy-final.json` old accepted request `3bc7ce85...` COMPLETED + candidate `1c1bac09...` Gate ACCEPTED; `phase2-restart-persistence-final.json` FormalSpec request `9c489d82...` COMPLETED + final candidate `9ef89293...` Gate ACCEPTED; `phase2-restart-persistence-combined.json` COMBINED request `ed9c2849...` COMPLETED + candidate `f9b184b2...` Gate ACCEPTED. All UI-verified with 0 page errors. |
| Repair route / Repairer execution | NOT_TESTED live | Core/Office tests cover bounded repair/Repairer packets; V3 Repairer production wiring remains a gap; no live REPAIR_REQUIRED fixture this phase. |
| Tool grants policy/catalog UI | PASS (partial flow) | `phase2-tool-policy.json`, `phase2-tool-catalog.json`: owner-only classes locked, revision save + reason + audit + reload, untrusted catalog source registration + trust + reload, Runtime diagnostics truthfully shows gateway disabled in base Compose. |
| Tool grant owner requests / MCP gateway worker use | NOT_TESTED | No Office UI to issue a request; `FACTORY_TOOL_GATEWAY_CONFIG` absent in base Compose; not claimed. |
| GitHub local loopback stub (connect/bind/issues/PR) | PASS | `phase2-github-stub.json`: loopback stub fixture only (no external GitHub write/credential); connect UI `stub-owner`, bind `acme/widgets`, ETag issue sync + detail, candidate PR open/read/diff, comment persisted, review request, exact `merge_protected_branch` owner autonomy exception approved via Decision Inbox UI, merge with explicit head confirmation -> PR closed/merged; 0 browser/page errors. |
| Real external GitHub delivery / PR merge | BLOCKED | No safe external credentials/repo binding; not attempted. |
| Tailscale static config/projection checks | PASS | `phase2-tailscale-static.json`, `phase2-local-access-guard.json`, `phase2-boundaries-baseline.json`: compose render, private HTTPS/unix socket/no Funnel/no ports/no caps, bad Origin 403, identity headers ignored, UI DISABLED state. |
| Live Tailscale Serve / remote tailnet device | BLOCKED | No tailnet credentials/provisioned tailnet. |

## New findings

### #58 — Multi-unit WorkGraph candidate reviewed against another unit's requirements (FIXED)
- Live FormalSpec attempt 2 request `fed5a8dd-eb17-4bb5-a767-9eb1ed5e4200`, Campaign `08fa45a4-8a92-41bf-99af-f54fc348e545`, candidate `ab186a1a-8e9e-4d7e-81b4-0465c0b533b4` for unit `discount-policy-core`: verifier PASS; functional/code_quality/security/testing/operability PASS; architecture `CHANGES_REQUESTED` because `REQ-007/ASR-007-ACC-01` (assigned to dependent unit `discount-policy-docs`) lacked `docs/architecture/discount-policy.md`. Gate `REPAIR_REQUIRED` -> repair denied (`autonomy_disabled`) -> request `BLOCKED`.
- Root cause: `review_candidate` loaded campaign-wide `agent_campaign_spec` without filtering requirements by the materialized WorkUnit, and review handoffs carried `work_unit_id: null`; every unit candidate of a multi-unit FormalSpec WorkGraph was judged against later dependent units' requirements while #54 blocks those units until the parent Gate ACCEPTED.
- Fix `3b0fd4c6`: resolve the candidate's exact materialized WorkUnit (`agent_candidate_work_unit_scope`), filter `reviewBundle.spec.requirements` to that unit (keeping requirements without `workUnitId`), include `workUnitScope` in the bundle, bind `constraints.work_unit_id`/`handoffInputs.workUnitId`, and update reviewer prompt/skill wording. Regression test + existing review fleet/asset/workgraph/handoff tests pass. Full evidence archived in `formal-attempt2/`.

### #59 — Office request projection hid canonical reviewer receipts (FIXED)
- After canonical review persisted six valid `role_verdicts`, `/agentic/requests/{id}` still returned `reviewerEvidence.receipts: []` and `independentReviewerCount: 0` because it read only retired `quality_receipts` reviewer rows; Office Director/Request surfaces showed missing reviews.
- Fix `3b0fd4c6`: `canonical_reviewer_evidence_view` decodes fresh canonical role verdicts (independent roles and COMBINED specialization expansion) under the same Gate validation; projection falls back to legacy receipts only when no canonical evidence exists. Covered by the new regression test; live retest: failed attempt 2 projection now shows all 6 canonical receipts (`formal-attempt2/phase2-canonical-reviewer-evidence-projection.json`), FormalSpec attempt 3 shows `independentReviewerCount: 6` with six PASS role receipts, COMBINED shows one receipt/principal expanded across four PASS roles (`phase2-combined.json`).

### #60 — Request reported COMPLETED while dependent WorkGraph unit still running (FIXED)
- Live FormalSpec Campaign `cbfd75c9-5366-4475-b781-03b0400790eb` (request `9c489d82-1f9c-4f96-a78d-81719bc3137e`): after `discount-policy-core` Gate ACCEPTED scheduled dependent `discount-policy-docs`, `GET /intake/requests/{id}` immediately reported `COMPLETED` ("Quality Gate recorded ACCEPTED") while `discount-policy-docs` was `RUNNING` with its own candidate still in review.
- Root cause: `lead_request_projection`, `campaign_status_and_gate` and `load_intake_state_in_tx` treated the newest candidate Gate outcome (`ACCEPTED`) as request completion without checking active work in the materialized WorkGraph.
- Fix `d4b061f5`: `campaign_workgraph_complete` (backed by `workgraph_units_complete_in_tx`) returns `None` for legacy campaigns without materialized units, `false` while any unit is `PENDING` or `RUNNING` on an active Run, and `true` when no active unit remains; `ACCEPTED` is suppressed while incomplete, preserving non-accepted blockers. A legacy residual `RUNNING` unit whose Run is `BLOCKED` by a progress hold already resolved by the Owner stays settled so old accepted request `3bc7ce85-...` remains `COMPLETED` after restart. Regression tests: extended `dependent_unit_waits_for_parent_gate_acceptance_and_inherits_accepted_base`, added `resolved_progress_hold_on_blocked_legacy_unit_keeps_accepted_projection`; live request transitions observed across the two-unit FormalSpec campaign and the legacy accepted request.

### #57 — Real-model triage recommendation below deterministic floor rejected before merge (FIXED)
- Live request `fed5a8dd-eb17-4bb5-a767-9eb1ed5e4200`, Campaign `08fa45a4-8a92-41bf-99af-f54fc348e545`: `Prepare role runtime` returned `409 HANDOFF_OUTPUT_INVALID: triage output lowers a deterministic floor`. Semantic triage recommended `DELEGATED/STANDARD` while deterministic signals floor was `FORMAL_SPEC/CRITICAL` (multi-unit work); `run_triage`/`merge_model_decision` already raise the advisory route to the floor, but `validate_output_for_schema` rejected the raw model output before the merged outcome could be recorded. The Campaign stayed without a materialized WorkGraph/V3 tool pack, leaving Worker claims in a 403 `AGENT_V3_TOOL_PACK_REQUIRED` loop.
- Fix `5b22626e`: triage verdict validation checks schema/domain and requires deterministic signals but records advisory output below floor; merge and explicit lane-floor promotion enforce the deterministic floor. Regression test `triage_verdict_validation_accepts_advisory_model_below_floor`. After image rebuild (`801435ac817b`) and Core recreate, live Office `Prepare role runtime` returned 200, materialized the WorkGraph, and the assignment validation loop stopped (`formal-attempt2/phase2-formal-resume.json`).

### #55 — Canonical review driver retried terminal Campaign after cancellation (FIXED)
- Observed live after cancelling authorized Campaign `e40cfc86-aa4b-4fa3-8fd7-80275efd7750` (candidate `64a86048-...` had verifier PASS and no Gate): Core logged every ~5s `canonical review driver failed ... the Campaign has no active Lead session`.
- Root cause: `candidates_awaiting_canonical_review` did not filter terminal Campaigns/withdrawn Lead requests.
- Fix `3142a32a`; tests above; post-restart live check showed 0 repeats.

### #56 — OpenSpec strict CLI validation fails on generated spec normative wording (OPEN)
- Repro request `fed5a8dd-eb17-4bb5-a767-9eb1ed5e4200` (attempt 1: `b1a925b0-...`): Core generated a structurally valid projection (`request-fed5a8ddeb174bb5`, revision 1, validated true) whose requirement statements use lowercase "must"; pinned `openspec validate <change> --strict` exited 1 with warnings for REQ-001..REQ-009 (`should contain SHALL or MUST (RFC 2119 best practice for English specs)`).
- Compose job evidence: `openspec-validate-output.json` — `openspecValidate:false`, everything else PASS.
- Impact: Core's `validated` bit is structural; Office allows archive while the independent strict OpenSpec CLI job fails. Recommended fix: require uppercase RFC 2119 `MUST`/`SHALL` in Spec Manager prompt/skill/validation and add regression test, then retest on a fresh FormalSpec request. Not weakened or hidden.

### Infrastructure note — stale environment-builder-bundle after full stack restart
- Attempt 1 (`b1a925b0...`, archived under `evidence/formal-attempt1/`) failed `ENVIRONMENT_HASH_MISMATCH` because the restarted Compose stack reused an old `environment-builder-bundle` one-shot container/image missing commit `23bdf91f` (frozen environment workspace path fix). Recreating the stack (`up -d --no-build --force-recreate`) regenerated the bundle from the current builder image (`digest 6700b080...`); the next request used the fixed builder. This is UAT infrastructure state, not a product regression.
- Per-flow evidence details, commands and residual limitations are recorded below.


## Live FormalSpec campaign result (attempt 3, final image)

| Item | Value |
| --- | --- |
| Request | `9c489d82-1f9c-4f96-a78d-81719bc3137e` — state `COMPLETED`, detail `Quality Gate recorded ACCEPTED for the exact candidate.` |
| Profile / project | `UAT Independent Six` rev 2 / `pricing-rs` (`21fef9be-351d-4dfb-8b67-381af8079418`) |
| Plan review | CHANGES_REQUESTED (54 ms), REJECTED (50 ms), OWNER_APPROVED (51 ms) via RequestWorkspace UI; same revision revisited after changes/rejection; Campaign created only after approval + frozen environment |
| Autonomy exception | `public_contracts` exception `120859dc-3ece-46e5-9efb-57dc4a454b7d` approved via RequestWorkspace UI (`phase2-formal-exception.json`) |
| Environment | Real environment prep/frozen builder digest `sha256:6700b080...`; wait 1,321,674 ms; `ENVIRONMENT_HASH_MISMATCH` not observed after builder recreation |
| Campaign | `cbfd75c9-5366-4475-b781-03b0400790eb`, authorized via real provider path, risk R0 |
| Runtime preparation | `Prepare role runtime` via Campaign Agent runtime tab returned UI success and materialized the WorkGraph |
| WorkGraph units | `discount-policy-core`: SUCCEEDED, candidate `19932f42-0236-49f4-8533-64b361c14358`, commit `5aa504eea9c031510e4bd5fb42de577ccb20d89b`, base root `30839fe1...`; `discount-policy-docs`: SUCCEEDED, candidate `9ef89293-0a03-4a0e-8483-24456c821ddf`, commit `66c1eeee7696225f7558313f274dfaa3b24b241c`, base inherited `5aa504ee...`, depends on `discount-policy-core` |
| Reviewer fleet | Six frozen roles `FUNCTIONAL`, `ARCHITECTURE`, `CODE_QUALITY`, `SECURITY`, `TESTING`, `OPERABILITY`; six independent sessions/principals per candidate; all six PASS/EXECUTED on core candidate (`phase2-formal-campaign.json`) and six PASS/EXECUTED on final docs candidate (`phase2-formal-finalize.json`, `independentReviewerCount: 6`); Security override `thinking=high` configured and used |
| Final Gate / request | Final candidate `9ef89293-...` Gate `ACCEPTED` at `2026-12-29T02:13:51.140196974+00:00`, reason `independent executed evidence accepts exact candidate`; request `COMPLETED`; 0 open progress holds |
| OpenSpec projection | Change `request-9c489d821f9c4f96`, revision 1, validated structurally, archived through RequestWorkspace `OpenSpecPanel` UI (`openspecBefore/AfterArchive.archived: true`) |
| Caveat #56 | `openspec validate <change> --strict` still FAIL on lowercase "must"; archive/projection validation is structural and not claimed as CLI strict pass |
| Live #60 observation | Request projection briefly returned `COMPLETED` after the parent unit was accepted while `discount-policy-docs` was still `RUNNING`; fixed in `d4b061f5`, final image keeps request authoritative until no active units remain, while legacy resolved-hold campaign stays `COMPLETED` |

## Live COMBINED campaign result

| Item | Value |
| --- | --- |
| Request | `ed9c2849-4f42-4b84-9b41-9730eae0423d` — `COMPLETED` |
| Profile / project | `UAT Combined` rev 2 / `pricing-rs`; `Require OpenSpec` disabled via ProjectDetail UI for Delegated lane |
| Plan | PLAN revision 1, lane `DELEGATED`, `reviewPlan.requestedMode: "COMBINED"`, required specializations `FUNCTIONAL`, `ARCHITECTURE`, `CODE_QUALITY`, `TESTING` |
| Campaign | `b1513ce3-29cf-4a66-85a9-fe84a3456007`; Prepare role runtime via UI |
| Reviewer | One session `session-3b830acf-8df2-45a7-8cae-2d082ce4d3f9`, identity `reviewer-specialization:combined`, principal `reviewer-process`, mode `COMBINED`, single verdict `verdict-c229707b-e51b-41c1-8aac-17ff477b9edb` expanded across four PASS specialization entries in `reviewerEvidence` (`independentReviewerCount: 1`) |
| Final Gate / request | Candidate `f9b184b2-3d6a-43a7-97f0-b1f3b10afd5b`, commit `7a4fc7682e1c8c56ca6d7db2a1d57a6e8a0edb71`; Gate `ACCEPTED` at `2026-12-29T02:59:02.082243365+00:00`; request `COMPLETED`; 0 page errors |

## GitHub local loopback stub result

- `phase2-github-stub.json` (PASS): local stub bound to Core loopback `127.0.0.1:18090` via shared network namespace, disposable dummy token only; no external GitHub write/credential.
- UI verified: GitHub connect (`Connected as stub-owner`), project repository binding `acme/widgets`, ETag issue sync (`#7 Fix the widget`) with detail dialog, candidate PR open from exact branch/head, fresh PR read (`matches Candidate`), PR diff, comment persisted through Core API, review request `stub-reviewer`, protected-branch merge gate `AUTONOMY_EXCEPTION_REQUIRED` pending exact exception `97649c49-...` (`merge_protected_branch`), exception approved in Decision Inbox UI, fresh read + explicit head confirmation + squash merge -> PR closed/merged; 0 page/console errors on final passing run.
- Residual: **real external GitHub delivery/PR merge is BLOCKED** — no safe external credentials/repo bound; not attempted.

## Commands and results

All commands run from `/home/james/Escritorio/Development/software-factory` unless noted.

- `CARGO_NET_OFFLINE=true cargo test -p factory-native --bin factory-core --features test-support -- --test-threads=8` → **182 passed; 0 failed** (final run after `d4b061f5`, log `/tmp/opencode/core-test-merged5.log`).
- `cargo test -p factory-native --lib db::agent_workgraph::tests` → **42 passed** (after #54/#58/#60).
- `cargo test -p factory-native --lib agent_runtime::canonical_review::tests` → **5 passed**.
- `cargo test -p factory-native --lib agent_runtime::review_fleet::tests` → **32 passed**.
- `cargo test -p factory-native --lib agent_assets::tests` → **16 passed**; `agent_handoff::tests` → **16 passed**.
- `cargo fmt --all -- --check` → **clean**.
- `FACTORY_RP_UAT_GIT_DIR=/tmp/opencode/uat-2026-12-24/git-server FACTORY_PORT=8893 PODMAN_COMPOSE_PROVIDER=/usr/bin/podman-compose /usr/bin/podman-compose -p software-factory -f compose.yaml -f compose.real-provider-uat.yaml build core` → **Successfully tagged localhost/software-factory-core:dev**, image `ed3890f3b1379478f139612273df64c859470bde07f8c7841a2c05e1492e8b77`.
- Compose recreate/restart core preserving volumes; health `READY`, environment-builder digest `sha256:6700b08015273a600b44394a81dfac08ac836c722b55b16f8b8cab313df2cfdf`.
- `cd office && npm test -- --run` → **80 test files, 671 tests passed**.
- `cd office && npm run typecheck && npm run lint && npm run lint:typed && npm run build` → **clean** (lint 284 files; Vite build succeeded).
- `cd office && npm run test:browser` → **7 files, 10 tests passed**.
- `cd office && FACTORY_OFFICE_URL=http://127.0.0.1:8893 FACTORY_A11Y_OUTPUT=/tmp/opencode/office-a11y-live.json npm run test:a11y` → **0 violations, 0 blocking** (axe automated floor only).
- Live UI scripts (real Chromium/Playwright; all product mutations via Office, console only diagnostics):
  - `node /tmp/opencode/uat-2026-12-24/scripts/flow_formal_setup.mjs` → PASS request `9c489d82...`.
  - `node .../flow_formal_review.mjs` (with real `flow_await_exception.mjs` approval) → PASS Campaign `cbfd75c9...`, six independent PASS reviewers, Gate ACCEPTED, OpenSpec archived.
  - `node .../flow_formal_finalize.mjs` → PASS dependent unit inheritance/no holds/final six reviewers/OpenSpec.
  - `node .../flow_combined.mjs` → PASS COMBINED single session/principal/receipt, Gate ACCEPTED/COMPLETED.
  - `node .../flow_github_stub.mjs` → PASS local loopback stub connect/bind/issues/PR/read/diff/comment/review/merge exception approval.
  - `node .../flow_restart_persist.mjs` (three env variants) → PASS legacy/FormalSpec/COMBINED after final Core restart.
  - Existing flow scripts re-run in this phase: `flow_import_files.mjs`, `flow_cancel_links.mjs`, `flow_hold_resolve.mjs`, `flow_tool_policy.mjs`, `flow_tool_catalog.mjs`, `flow_profile_autostart.mjs`, `flow_boundaries.mjs` → PASS (evidence JSONs listed above).

## Evidence index

- Committed evidence directory: [`docs/evidence/office-phase2-uat-2026-12-28/`](office-phase2-uat-2026-12-28/) — copied JSON evidence, `manifest.json`, curated 1440px screenshots under `screenshots/`, and archived formal attempt 1/2 JSONs under `formal-attempt1/` / `formal-attempt2/`.
- Original working evidence root: `/tmp/opencode/uat-2026-12-24/evidence/phase2/` (JSONs, screenshots, failure archives).
- Scripts used for real Playwright flows: `/tmp/opencode/uat-2026-12-24/scripts/` (`phase2_lib.mjs`, `flow_*.mjs`, `github_stub.py`, `compose.github-stub.yaml` in `/tmp/opencode/uat-2026-12-24/`).
- Key evidence files:
  - FormalSpec: `phase2-formal-setup.json`, `phase2-formal-exception.json`, `phase2-formal-campaign.json`, `phase2-formal-finalize.json`, `formal-attempt2/phase2-formal-attempt2-diagnostics.json`, `formal-attempt2/phase2-canonical-reviewer-evidence-projection.json`.
  - COMBINED: `phase2-combined.json`.
  - GitHub stub: `phase2-github-stub.json`.
  - Restart persistence: `phase2-restart-persistence-legacy-final.json`, `phase2-restart-persistence-final.json`, `phase2-restart-persistence-combined.json`.
  - Other flows: `phase2-import-files.json`, `phase2-cancel-links.json`, `phase2-progress-hold.json`, `phase2-tool-policy.json`, `phase2-tool-catalog.json`, `phase2-profile-autostart.json`, `phase2-boundaries-baseline.json`, `phase2-tailscale-static.json`, `phase2-local-access-guard.json`, `phase2-findings-ui.json`, `openspec-validate-output.json`.
- Residual limitations remain as recorded in the flow matrix: finding dispositions live (fixture blocker), Repair route/Repairer live (V3 wiring gap), tool grant owner requests/MCP gateway worker use (not configured), OpenSpec strict CLI finding #56 (OPEN FAIL), real external GitHub delivery, live Tailscale tailnet device.
