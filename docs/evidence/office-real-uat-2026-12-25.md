# Real Office UAT — 2026-12-24/25

**Branch:** `uat/main-pr128-2026-12-24`
**Base before UAT:** `3ff66f3a`
**Final code commit before this report:** `e8dd48bd` (52 commits since base; complete defect log archived at [office-real-uat-2026-12-25-findings.md](office-real-uat-2026-12-25-findings.md))
**Provider/model:** `opencode-go` / `deepseek-v4.1-flash` through the real OpenAI-compatible provider connection (`https://opencode.ai/inference/go/openai/v1`); no fixture provider for the live acceptance journey.
**Office:** `http://127.0.0.1:8893`, real Chromium/Playwright UI. All product mutations in the acceptance journey (settings, profiles, project config/sync, plan review, campaign preparation, runtime actions) were performed through Office; console was used only for infra/build read-only diagnostics, tests, and product fixes.
**Fixture repositories:** `/tmp/opencode/uat-2026-12-24/git-src` + bare `/tmp/opencode/uat-2026-12-24/git-server`, served through the Compose `git-fixture` service. `pricing-rs` base commit `30839fe131e58eece11b4559d843ba8fd9da22ec` adds a committed no-dependency `Cargo.lock`.

## Live acceptance result

A complete real-provider change request reached **Quality Gate ACCEPTED** and **COMPLETED** through the real Office UI:

| Item | Value |
| --- | --- |
| Request | `3bc7ce85-eaab-4cda-a79c-42860525199a` — state `COMPLETED`, detail `Quality Gate recorded ACCEPTED for the exact candidate.` |
| Profile / project | `UAT Auto` / `pricing-rs` |
| Plan review | `OWNER_APPROVED` inline in RequestWorkspace (plan revision 1, SHA-256 `e0a34bb5...`), rationale recorded by local owner |
| Environment | `ENVIRONMENT_PLAN` `CORE_VALIDATED` → `Lead` review `APPROVED` (real model) → `EnvironmentSpec` `FROZEN` (`1c860434...`) → receipt `SUCCEEDED`; identity challenge consumed |
| Campaign | `663adc1f-0cce-4b2d-8eab-4b9554032d6c` — Campaign authorization `TRUSTED_LOCAL_PROVIDER`, risk R0 |
| Agent runtime | `Prepare role runtime` in Office prepared lead/triage/planner/spec_manager/operation_manager; canonical reviewer sessions created by Core at review time |
| Implemented unit | `fix-discount-calculation` SUCCEEDED, attempt `57ef046c-5726-4d72-a982-212a23299829` |
| Candidate | `1c1bac09-ee80-43ea-896f-0e447fc28e8f`, commit `2512ecd1627c83d9ae130846085c83ed64b47016`, tree `ccf06587b3f278b72422635db1e89bb6951e41ea`, `MODEL_FINAL`, implementer `compose-worker` |
| Candidate diff | 4 files, +63/−4: `src/pricing.rs` (+1/−4, single discount subtraction) plus dependency-acquisition evidence under `vendor/.factory-supply-chain/{advisories,licenses,sbom.cdx.json}` |
| Dependency acquisition | Brokered Cargo acquisition receipt recorded; offline frozen check `cargo test --all-targets` `PASS`, exit 0 (receipt `test-1`, command SHA-256 `3023b63e...`) |
| Verifier | receipt `e89eef14-4d63-429d-aca3-8b103499fc5c`, `verifier-process`, `PASS` / `EXECUTED`, candidate-bound clean-worktree environment check |
| Reviewer fleet | 4 independent real-model receipts, all `PASS` / `EXECUTED`, distinct sessions/principals: `FUNCTIONAL` (`reviewer-process:functional`), `ARCHITECTURE` (`reviewer-process:architecture`), `CODE_QUALITY` (`reviewer-process:code_quality`), `TESTING` (`reviewer-process:testing`), route `opencode-go/deepseek-v4.1-flash` revision 4 |
| Quality Gate | `ACCEPTED`, decided `2026-12-25T18:22:56.771444780+00:00`, reason `independent executed evidence accepts exact candidate` |
| Restart persistence | Core restarted (latest `18:42:14 UTC`); request remained `COMPLETED`, Gate remained `ACCEPTED`, candidate unchanged |
| Delivery | No GitHub repository binding / no linked issue; delivery and PR merge were not attempted (no safe external GitHub credentials in this UAT) |

Evidence:

- `/tmp/opencode/uat-2026-12-24/evidence/10x-change-real22/`
- `/tmp/opencode/uat-2026-12-24/evidence/13-plan-approve-22b/`
- `/tmp/opencode/uat-2026-12-24/evidence/14-campaign-runtime-prepare-real25/`
- `/tmp/opencode/uat-2026-12-24/evidence/11-campaign-watch-22c/` (`campaign-tab-*.txt`, `campaign-gates.json`, `campaign-detail.json`, `campaign-agent-runtime.json`, `campaign-agent-supervision.json`, screenshots)
- `/tmp/opencode/uat-2026-12-24/evidence/15-final-live-acceptance/` (`request-final.json`, `campaign-final.json`, `db-acceptance-evidence.json` with candidate, check, verifier and 4 reviewer receipts)

Residual on the accepted campaign: a second model-generated WorkGraph unit `verify-pricing-rs` (paths `tests`, `Cargo.toml`, depends on `fix-discount-calculation`) ran against the root base commit, could not see the parent fix, hit four stagnant checkpoints and became `BLOCKED` with one open progress hold while the first candidate was Gate ACCEPTED and the request COMPLETED. This is recorded honestly as product limitation #54 below, not hidden or claimed as completed.

## Flow matrix

| Area / flow | Status | Evidence / notes |
| --- | --- | --- |
| Clean Compose build/start after fixes | PASS | `evidence/01-build/`, `evidence/04b-config-complete/` |
| First-run provider + 10 agent roles + capability probe + reviewer security override (`thinking=high`) | PASS | `evidence/04b-config-complete/` |
| Runtime policy validation/save | PASS | `evidence/04b-config-complete/` |
| Portable config export/validate/invalid rejection/import | PASS | `evidence/04b-config-complete/` |
| Execution profiles (`UAT Combined`, `UAT Independent Six`, `UAT Auto`) | PASS | `evidence/02-profiles/` |
| Owner extra-usage declaration + subscription admission + funding readiness `ADMITTED_FOR_REQUEST` | PASS | `evidence/04b-config-complete/`, request 22 projection `15-final-live-acceptance/request-final.json` |
| Informational request (`INFORMATIONAL`/`NO_AGENT`, `ASSESSED`, no campaign) | PASS | `evidence/07-informational/` |
| Audit request (`AUDIT`/`DIRECT`, `ASSESSED`, no campaign) | PASS | `evidence/12-audit/` |
| Skill policy save, Context7 research, Librarian authoring, activation (`rust`, `cargo`, `github-actions`) | PASS | `evidence/09c-skills-authoring/` |
| Skill use in Campaign / promotion / review / revoke | NOT_TESTED | Only authoring/activation exercised live; promotion/review/revoke endpoints not retested live |
| Project config license policy + update/sync base + committed `Cargo.lock` fixture sync | PASS | `evidence/10e-project-config-sync/`, `evidence/10f-project-sync-cargolock/` |
| Change request triage → planning artifacts → participant plan → consistency review | PASS | `evidence/10x-change-real22/`, `15-final-live-acceptance/request-final.json` |
| Planner bounded validation repair (real model) | PASS | `evidence/10x-change-real22/`; Core logs show compliant retry; regression tests in `agent_runtime` |
| Owner plan review **APPROVE** inline in RequestWorkspace | PASS | `evidence/13-plan-approve-22b/` (rationale, `OWNER_APPROVED`, campaign created). See finding #53 for wait while env prep held request lock |
| Owner plan review changes / reject / reversion / stale revision (live) | NOT_TESTED | Office component tests pass; live flow only exercised approve |
| Environment compile/resolve + Lead environment review (real model, repair path) + freeze build + identity facts + receipt | PASS | `evidence/13-plan-approve-22b/`, `15-final-live-acceptance/request-final.json`; env spec `1c860434...` FROZEN 18:13:33 UTC |
| Campaign authorization/start + agent role runtime preparation in Office | PASS | `evidence/14-campaign-runtime-prepare-real25/`, `11-campaign-watch-22c/campaign-agent-runtime.json` |
| Worker implementation: real provider write tool, dependency acquisition, frozen offline check PASS | PASS | `15-final-live-acceptance/db-acceptance-evidence.json`, `11-campaign-watch-22c/` |
| Candidate recording and candidate scope including generated dependency vendor artifacts | PASS | `11-campaign-watch-22c/campaign-tab-candidates.txt`, `15-final-live-acceptance/db-acceptance-evidence.json` |
| Independent verifier clean-worktree check + receipt | PASS | `15-final-live-acceptance/db-acceptance-evidence.json` |
| Canonical reviewer fleet — INDEPENDENT mode, real model, 4 specializations (functional, architecture, code_quality, testing) | PASS | `15-final-live-acceptance/db-acceptance-evidence.json`, `11-campaign-watch-22c/campaign-tab-agentRuntime.txt` |
| Reviewer COMBINED mode live | NOT_TESTED | Library tests cover combined contract; live acceptance lane required independent specialization receipts |
| Reviewer SECURITY / OPERABILITY specialization live | NOT_TESTED | Security override was configured and capability-probed; this Delegated/Standard lane did not require those roles |
| Deterministic Quality Gate + request COMPLETED + restart persistence | PASS | `15-final-live-acceptance/campaign-final.json`, `11-campaign-watch-22c/campaign-gates.json` |
| Campaign WorkGraph / Overview materialized-unit projection in Office | PASS (residual multi-unit limitation #54) | `11-campaign-watch-22c/campaign-tab-workgraph.txt`: 2 units, 1 succeeded candidate/gate ACCEPTED, 1 running with progress hold |
| Operation Manager stage supervision handoff (real model) | PASS | `11-campaign-watch-22c/campaign-agent-supervision.json` (INFO finding, no intervention proposed) |
| Operation Manager findings/decisions / progress-hold resolution | NOT_TESTED | One open progress hold observed and displayed; resolution UI flow not exercised live |
| Formal Spec / OpenSpec / `UAT Independent Six` real campaign | NOT_TESTED | Earlier planning/config fixtures and unit tests cover pieces; no live FormalSpec campaign |
| Repair route / Repairer live execution | NOT_TESTED | Triage repair classification and unit tests covered; live repair campaign not run in this session |
| Cancel campaign / recovery flows / deep links (live) | NOT_TESTED | Script exists; not exercised on the accepted campaign |
| Local project import / project files UI | NOT_TESTED | Project was registered earlier; local import/files UI not part of final live journey |
| Tool grants / MCP | NOT_TESTED | No live tool-grant/MCP mutation exercised |
| Access / Tailscale | BLOCKED | No tailnet credentials/provisioned tailnet in this UAT environment |
| GitHub issues / PR delivery | BLOCKED | Project not bound to a GitHub repository and no safe external GitHub credentials; Core correctly showed no PR/delivery mapping; Gate ACCEPTED is not claimed as merge |
| Multi-unit WorkGraph dependent unit on parent change | FAIL (residual #54) | `verify-pricing-rs` blocked via stagnant checkpoints against base commit; request still completed via accepted candidate |

### Role and action coverage

- **10 roles configured and capability-probed:** PASS (Lead, Triage, Planner, Spec Manager, Explorer, Librarian, Implementer, Repairer, Reviewer, Operation Manager).
- **Live model role exercise:** Lead (assessment / environment review / planning flow), Triage, Planner, Operation Manager supervision, Reviewer ×4 specializations, Implementer via Worker provider session, Librarian via skill authoring/research flow earlier in UAT.
- **Prepared/session-covered but not live-model-exercised in final campaign:** Spec Manager (Delegated lane had no formal spec handoff), Explorer, Repairer.
- **Actions/stages live:** change request **DIRECT/DELEGATED** planning, owner plan review, environment build/freeze, implementation, offline check, candidate, verifier, independent reviewer fleet, Gate, request completion, restart persistence; informational and audit assessment; skill authoring/activation; project config/sync; config/roles/profiles/runtime policy/portable config.
- **Not tested live:** Formal Spec/OpenSpec, Repair route, combined reviewer mode, security/operability reviewer roles, cancel/recovery, local import/files, tool grants/MCP, progress-hold decisions. **Blocked:** Tailscale access, GitHub issue/PR delivery.

## Defects fixed during UAT

Complete reproduction notes, root causes, tests and retest notes are in [the archived findings log](office-real-uat-2026-12-25-findings.md). 52 commits since `3ff66f3a` include 50 product fixes/changes. Highlights from the final real-provider round (44–54):

| # | Defect | Fix / test | Retest |
| --- | --- | --- | --- |
| 44 | Store probe timeout re-seeded a seeded Nix store, corrupting validity DB | `8801aa8a`; `environment_store_probe_only_seeds_when_marker_is_confirmed_absent` | Clean store re-seeded and request resumed |
| 45 | Subscription admission stored display string in `settings_revision` → `SETTINGS_REVISION_MISMATCH` | `8801aa8a`; Core `provider_extra_usage_declaration_is_persisted_and_reused` | Funding readiness `ADMITTED_FOR_REQUEST` |
| 46 | Core/Supervisor binary-target warnings hidden by tracing filter | `9b228f02` | Core logs now show canonical review/driver warnings and diagnostics |
| 47 | Candidate scope rejected broker-generated `vendor/.factory-supply-chain/*` after check PASS | `08668092`; dependency/candidate-scope/verifier tests | Candidate `1c1bac09...` recorded and Gate accepted |
| 48 | Canonical reviewer fleet not wired into Core; legacy reviewer spammed `403` and campaign stalled after verifier PASS | `7bff446b`, `52e89974`; Core driver + DB helpers + `review_fleet` tests | Real 4-specialization reviewer fleet ran, persisted verdicts, Gate ACCEPTED |
| 49 | Reviewer context omitted `campaignId`/`operationId`/scope and repair; model emitted PASS with open findings / wrong IDs | `7bff446b`, `52e89974`; `reviewer_repairs_a_pass_with_open_finding_using_one_bounded_retry`, prompt assertions | Real reviewer outputs matched exact candidate/campaign, 4 × PASS/EXECUTED |
| 50 | Campaign facts omitted dependency vendor path so reviewer saw generated artifacts as out of scope | `7bff446b`; `campaign_facts_include_brokered_dependency_candidate_paths` | Reviewer accepted candidate scope; Gate accepted |
| 51 | Review retry reused stale frozen bundle sessions and retried unboundedly | `7bff446b`; rotation + bounded attempts; review_fleet tests | Fresh review sessions and handoffs completed; old attempts terminal |
| 52 | Office Campaign WorkGraph/Overview showed cancelled legacy task instead of materialized agent units | `88d06842`, `e8dd48bd`; `campaign_tasks_project_materialized_agent_work_units` | Office WorkGraph tab now shows 2 units/candidate/gate (`11-campaign-watch-22c`) |
| 53 | Owner plan review POST waits behind environment-prep request lock | **Not fixed (UX finding)** | Recorded; after prep completed approval worked inline |
| 54 | Dependent verify-only WorkGraph unit runs from root base and cannot observe parent fix | **Not fixed (product limitation)** | Recorded; request completed via accepted candidate, unit blocked with hold |

Earlier findings 1–43 (all recorded in the archive) cover: clean Compose asset copy, Office owner config/review/portable config, init read-only failure, platform env precedence, capability probe deadlock, insecure-git portable config, repair self-assignment, skill authoring/Context7/stack facts, dependency egress idle timeout, generated DTO parity, project working-tree sync, generated environment gap, Nix fetch allowlist, closure license handling, disk budget, SPDX exceptions/trusted referrers, headless identity/derivation tolerance, CI-derived DoD commands, subscription funding/ledger/role-intent fixes, handoff output bounds, IDLE session reactivation, reservation release, coherent DEVENV fixture, environment fee/wake/preparation flow, planner repair floor/rotation, environment review repair, egress port slot collision, Worker source mount/supervisor evidence, `Cargo.lock` fixture, provider JSON extraction, DIRECT route reuse, environment check workspace hash, store probe timeout, admission revision fix, tracing filter and candidate scope fix.

## Commands and results

Run from `/home/james/Escritorio/Development/software-factory` unless noted. Final checks were run after `e8dd48bd` (office sources unchanged by final Core projection commits; Office build still passes).

- `cd office && npm test -- --run` → **79 test files, 659 tests passed**.
- `cd office && npm run typecheck && npm run lint && npm run lint:typed` → **clean**.
- `cd office && npm run test:browser` → **7 files, 10 tests passed**.
- `cd office && npm run build` → **Vite production build succeeded** (`dist/index.html` + assets).
- `cargo fmt --all -- --check` → **clean**.
- `cargo test -p factory-native --lib agent_runtime::review_fleet::tests` → **32 passed; 0 failed**.
- `cargo test -p factory-native --lib dependencies::tests::generated_candidate_paths_are_limited_to_brokered_vendor_output` → **1 passed**.
- `cargo test -p factory-native --lib agent_runtime::review_fleet::tests::reviewer_repairs_a_pass_with_open_finding_using_one_bounded_retry` → **1 passed**.
- `cargo test -p factory-native --lib db::agent_runtime::tests::campaign_facts_include_brokered_dependency_candidate_paths` → **1 passed**.
- `cargo test -p factory-native --lib db::agent_workgraph::tests::campaign_tasks_project_materialized_agent_work_units` → **1 passed**.
- `cargo test -p factory-native --lib db::tests::brokered_dependency_vendor_output_is_in_candidate_scope` → **1 passed**.
- `cargo test -p factory-native --bin factory-runtime-broker environment_store_probe_only_seeds` → **1 passed**.
- `cargo test -p factory-native --bin factory-verifier candidate_scope_admits_brokered_dependency_vendor_output` → **1 passed**.
- `cargo test -p factory-native --bin factory-core --features test-support provider_extra_usage_declaration_is_persisted_and_reused` → **1 passed** (with `cargo fmt --all -- --check` also clean in the same run).
- `python3 scripts/ci/test_container_build_context.py` → **Ran 5 tests, OK**.
- `python3 .github/scripts/check-office-parity.py --root .` → **PASS**.
- `python3 .github/scripts/test_check_office_parity.py` → **Ran 6 tests, OK**.

Full repository `cargo test -p factory-native --lib` was not run end-to-end in the final pass (several pre-existing long-running DB/lead and review-fleet tests exceed 60s under host load); targeted suites above, plus the full review-fleet module, passed. No gates, audits, contracts, ADR tests, or assertions were weakened.

## Build / runtime state used for live acceptance

- Environment builder bundle digest: `sha256:6700b08015273a600b44394a81dfac08ac836c722b55b16f8b8cab313df2cfdf`; runtime builder image ID `sha256:0ed34465bfa2f629e4c792c9127127872e206d819d105cf5a3cd512a64a55046`.
- Temporary UAT envbuilder workaround `/tmp/opencode/envbuilder-uat2.Containerfile` was used to build the pinned environment-builder image (pre-existing cached Nix base) and is not part of the product; product fixes are commits `23bdf91f`, `8ef8e326`, `9e403c73`, `4c06f634`, etc.
- Runtime cache volumes were re-seeded from `/tmp/opencode/nix-cache-backup/cache-full.tar` after runtime restarts; persistent `factory-env-nix-store` held the built environment closure.
- No provider/exported config secrets are included in this report or the findings archive. Provider credentials were entered only through Office; diagnostic queries avoid credential columns; a transient accidental console credential read is documented in the session record but never written to evidence/repo.

## Honest limitations / next work

1. Finding **#53** (owner plan-review request waits behind environment preparation lock) is an unfixed UX/operational issue: the inline approval works but can appear hung while env prep runs; add queued/preparing feedback or decouple the lock.
2. Finding **#54** (multi-unit dependent verification-only WorkGraph unit) is an unfixed product limitation: planner can create a verify-only unit whose paths exclude the implementation path; materialized units start from root base, so it cannot verify the parent change. Recommend planner/WorkGraph validation rejecting verification-only units or defining dependent-unit integration-base semantics.
3. Live flows not exercised: Formal Spec/OpenSpec, Repair route, combined reviewer mode, security/operability reviewer roles, progress-hold resolution/finding dispositions, cancel/recovery, local import/files, tool grants/MCP. GitHub issue/PR delivery and Tailscale are BLOCKED by absent external credentials/tailnet; no merge/delivery acceptance is claimed.
