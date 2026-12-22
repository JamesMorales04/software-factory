# Phase 4 Waves 2–4 — integrated progress slice

**Status:** implementer self-tests only; several acceptance items remain
explicitly pending. **Date:** 2026-12-22.

## Office Lead/autonomy UX
- Home no longer exposes raw Environment constraints JSON; objective/project/
  profile submission remains.
- Request Workspace now loads and displays durable `PlanSummary` and Lead
  questions: plain-language what/changes/tools/verification/risk/external/budget
  fields, “Prepare plan summary” derived from objective/proposal/checks,
  free-text/choice question answering with validation and answered state, and
  non-blocking errors if these endpoints are unavailable.
- Project Detail includes an Autonomy Charter panel with scope, exclusions,
  budgets, allowed external effects and reserved actions, plus create/save
  defaults derived from the Project.
- Settings runtime policy shows semantic review as always enabled; the off
  checkbox/save path is removed (backend also rejects disabling).
- EN/ES catalogs updated; 610 jsdom tests pass.

## Worker context/handoff
- Assignment optionally carries `context_policy` and `context_window_tokens`;
  fallback is `ContextPolicy::default()` and a numeric
  `FACTORY_PROVIDER_MODEL_CONTEXT` value or 128k tokens.
- Both `run_provider_tool_loop` and `run_codex_tool_loop` run the deterministic
  clear→compact (max 2)→handoff cycle at turn boundaries using the existing
  context library. Handoff probes validate the frozen Git base/commit identity,
  candidate evidence and deterministic facts; probe mismatch fails closed.
- Compaction/handoff notes are fed to the next prompt in the same provider
  session; only counts/flags/digests are posted as `tool="context"` events (no
  prompts/source/secret bodies).
- Read-only `read_file`, `list_dir` and `grep` are accepted by validation and
  scope/grant checks, but execution fails closed because Supervisor has no
  sandbox read endpoint yet (no host-filesystem fallback).

## Quality: oracle digest and semantic review
- Migration `0114_quality_oracle_enforcement.sql` adds
  `quality_receipts.oracle_digest` and enables semantic review.
- `CandidateInspection` loads a frozen acceptance oracle when present; Verifier
  and Reviewer validate identity/checks/digest and submit `oracleDigest`.
  Verifier runs action and oracle check suites independently and only reports
  PASS if both pass. Core ingestion rejects missing/mismatched digests with
  `ORACLE_DIGEST_REQUIRED`/`ORACLE_DIGEST_MISMATCH`; the Gate/reevaluation
  requires matching verifier oracle digest (oracle tamper → BLOCKED). Legacy
  candidates without a frozen oracle remain compatible.
- Semantic review can no longer be disabled through settings; missing model
  route or frozen-profile route failure fails closed/NotTested instead of
  silently accepting deterministic-only evidence. Legacy fixtures without a
  frozen Execution Profile and without a configured reviewer route retain
  deterministic pre-review compatibility.

## Windows
- Added `factory.ps1`: PowerShell launcher mirroring `./factory open|recover`
  (build/start with `podman compose`, bounded Core health wait, one-time
  enrollment/recovery code, open Office). It holds no authority or credentials.
- Real Windows 11/Podman Machine execution remains `NOT_TESTED`; no Windows
  CI/E2E host was available in this environment. SEC-01 isolation remains out
  of scope.

## Still pending / NOT_TESTED
- Full conversational Lead chat that edits/changes the plan and executes a
  single autonomous mode for all providers; provider-agnostic route validation
  replacing hardcoded `opencode-go` assumptions; automatic plan→policy grant
  and exception-gating UI for irreversible/budget decisions.
- Independent model Oracle role derivation before Worker dispatch (currently
  oracle digest enforcement applies to a frozen oracle; deterministic/owner
  oracle creation remains, independent derivation pending).
- Fresh provider-session rotation on context handoff and sandbox read-only tool
  execution (Supervisor read capability).
- Windows real-host verification and the full Playwright browser journey with
  no console/API shortcuts (project creation/configure, chat objective, Go/Edit,
  autonomous completion); not added/run in this slice.
