# Agent-role Office option matrix

Candidate: `014defb68e9961bdaed5ff5b6658206119ac65f3` (updated after the source commit).
Environment: real Office Vite app + real Chromium; `/core-api` is a stateful
deterministic fixture. Implementer self-test only; not independent acceptance.

Legend: `C` = `office/src/views/AgentRoles.test.tsx` / `Settings.test.tsx`,
`B` = `office/e2e-browser/agent-roles-acceptance.mjs` check, `R` = real-browser
component test, `X` = axe scan, `N` = manual/visual review. A row marked
`NOT_TESTED` has no evidence and is not claimed.

## Discovery and matrix

| ID | Surface / control | Expected result | Evidence | Result |
|---|---|---|---|---|
| UI-001 | Settings → Agents tab | tab is present, selectable and updates `?tab=agents` | C `Settings` | PASS |
| UI-002 | Deep link `/settings?tab=agents&role=lead` | loads the surface with Lead selected | B `matrix` | PASS |
| UI-003 | Role matrix | all 16 canonical roles render from Core | B `matrix` | PASS |
| UI-004 | Matrix enabled/default/executable state | badges reflect the role view; no invented state | C/B `matrix` | PASS |
| UI-005 | Matrix provider/model/thinking | exact effective route values | C `renders…` | PASS |
| UI-006 | Matrix token/timeout/retry limits | effective input/output, timeout and retries | C `renders…` | PASS |
| UI-007 | Matrix concurrency | effective and configured values differ visibly; source label | C/B `matrix` | PASS |
| UI-008 | Matrix fallback | fail-closed or declared route shown | C `renders…` | PASS |
| UI-009 | Matrix tool pack | read-only pack with source badge | C/B `editor-fields` | PASS |
| UI-010 | Matrix capability | declared/verified state and last probe | C/B `matrix` | PASS |
| UI-011 | Matrix sources | source badges for state/route/limits/runtime/fallback/tool pack | C `renders…` | PASS |
| UI-012 | Matrix Edit | selects the role and opens its editor | C/B `edits every…` | PASS |
| UI-013 | Matrix Probe | selects the role and calls the probe endpoint | C/B `probe-success` | PASS |
| UI-014 | Responsive matrix | table at >900 px; cards at ≤900 px | R/B `responsive` | PASS |
| UI-015 | Empty registry | explicit empty state; no role is inferred | C/B `empty-state` | PASS |
| UI-016 | Initial load failure | error state with retry; retry recovers | C `initial load error` | PASS |
| UI-017 | Refresh failure after load | last projection stays visible with stale warning and retry | C/B `offline-recovery` | PASS |

## Role route editor

| ID | Surface / control | Expected result | Evidence | Result |
|---|---|---|---|---|
| UI-020 | Enabled | toggles local draft; save requires capability for enabled route | C `edits every…` | PASS |
| UI-021 | Provider select | Core capability providers plus exact current value | C `edits every…` | PASS |
| UI-022 | Model select | models filtered by provider | C `edits every…` | PASS |
| UI-023 | Thinking select | default/low/medium/high | C `edits every…` | PASS |
| UI-024 | Base URL | HTTPS or loopback HTTP; malformed value rejected inline | C/B `inline-validation` | PASS |
| UI-025 | Max input tokens | boundary 10,000,000 accepted / 10,000,001 rejected; capability context bound | C `enforces the exact…boundaries`; B `inline-validation` | PASS |
| UI-026 | Max output tokens | boundary 1,000,000 accepted / 1,000,001 rejected; model bound | C `enforces the exact…boundaries` | PASS |
| UI-027 | Timeout seconds | boundary 3600 accepted / 3601 rejected | C `enforces the exact…boundaries` | PASS |
| UI-028 | Max retries | boundary 10 accepted / 11 rejected | C `enforces the exact…boundaries` | PASS |
| UI-029 | Max concurrency | boundary 32 accepted / 33 rejected; global ceiling shown as effective | C `enforces the exact…boundaries` | PASS |
| UI-030 | Fallback policy | fail-closed or declared route | C/B `inline-validation` | PASS |
| UI-031 | Fallback provider/model/thinking | required, different from primary, declared capability | C `inline-validation` | PASS |
| UI-032 | Per-field source/effective value | every field shows its `fieldSources` and effective value | C `renders…`/`edits every…` | PASS |
| UI-033 | Tool pack authority | read-only with the code-owned reason and allowed packs | C/B `editor-fields` | PASS |
| UI-034 | Default route values | exact default revision values, including `baseUrl`, are visible | C `shows default route values…` | PASS |
| UI-035 | Save revision | PUT exact `expectedRevision`; no `toolPack`; success notice | B `save-route` | PASS |
| UI-036 | Stale revision | typed 409, clear reload action, exact reload | C/B `stale-revision` | PASS |
| UI-037 | CSRF failure | bodyless 403 shown as `HTTP 403 (—)`; draft preserved; retry succeeds | C/B `csrf-recovery` | PASS |
| UI-038 | Disable confirmation | cancel path and explicit disable path; save only after confirm | C `requires confirmation…` | PASS |
| UI-039 | Reset confirmation | cancel path and reset path; default revision explained | C/B `reset-role` | PASS |
| UI-040 | Role audit entries | entries load and render | C `loads and renders role audit` | PASS |
| UI-040b | Role audit error/empty/retry | explicit error, empty and retry states | — | NOT_TESTED |
| UI-041 | Role switch with unsaved edits | explicit confirmation; cancel keeps the draft | C `warns before switching roles…` | PASS |
| UI-042 | Refresh with unsaved edits | explicit discard confirmation; cancel keeps the draft | C `warns before a refresh…` | PASS |
| UI-043 | Concurrent refresh | guard disables refresh and issues one request | B `refresh-guard` | PASS |

## Capability probe

| ID | Surface / control | Expected result | Evidence | Result |
|---|---|---|---|---|
| UI-050 | Declared vs verified facts | both columns and declaration/verification source | C/B `probe-success` | PASS |
| UI-051 | Missing capability | probe disabled; explicit explanation | C `shows default route values…`; B `probe-disabled` | PASS |
| UI-052 | Run probe | exact provider/model POST | C/B `probe-success` | PASS |
| UI-053 | Probe success | status, applied flag, detail, no credential | C/B `probe-success` | PASS |
| UI-054 | Authorization | max calls/input/output/cost, issue/expiry | C/B `probe-success` | PASS |
| UI-055 | Measured usage | calls/input/output/cost/usageKnown/actor | C/B `probe-success` | PASS |
| UI-056 | Probe credential failure | 409 with `AGENT_CAPABILITY_PROBE_CREDENTIAL_REQUIRED`; no invented result | C/B `probe-failure` | PASS |
| UI-056b | Probe in flight | 429 with `AGENT_CAPABILITY_PROBE_IN_FLIGHT` | C `shows a typed probe-in-flight failure` | PASS |
| UI-056c | Probe unavailable/unsupported transport | typed Core error path | — | NOT_TESTED |
| UI-057 | Credential redaction | no provider credential is rendered | B content assertion | PASS |
| UI-058 | Probe target/disabled reason | explains that the saved route is probed and why the action is disabled | C/B `probe-disabled` | PASS |
| UI-059 | Probe result invalidation | route save clears the result; a mismatched result is not rendered | C/B `probe-stale` | PASS |

## Runtime policy

| ID | Surface / control | Expected result | Evidence | Result |
|---|---|---|---|---|
| UI-060 | Implementer concurrency | 1…32, source/revision, save | C/B `runtime-policy` | PASS |
| UI-061 | Reviewer concurrency | 1…32, source/revision, save | C/B `runtime-policy` | PASS |
| UI-062 | Default timeout | boundary 3600/3601; liveness-not-cap explanation | C `enforces the exact…boundaries`; B `runtime-policy` | PASS |
| UI-063 | Default retries | boundary 10/11 | C `enforces the exact…boundaries` | PASS |
| UI-064 | Handoff TTL | boundary 86,400/86,401 | C `enforces the exact…boundaries` | PASS |
| UI-065 | No-progress threshold | boundary 100/101; cannot weaken deterministic breaker | C `enforces the exact…boundaries` | PASS |
| UI-066 | Fallback mode | fail-closed or per-role declared | C/B `runtime-policy` | PASS |
| UI-067 | Inline range error | invalid value rejected before Core | C/B `runtime-validation` | PASS |
| UI-068 | Reset runtime | confirmation, default revision, audit | — | NOT_TESTED |
| UI-069 | Default runtime values | all seven default values visible | manual visual N | PASS |
| UI-070 | Runtime audit | entries/error/empty/retry states | — | NOT_TESTED |

## Supervisor policy

| ID | Surface / control | Expected result | Evidence | Result |
|---|---|---|---|---|
| UI-080 | Enabled | confirmation before enable; disabled means no calls | C/B `supervisor-policy` | PASS |
| UI-081 | Stage transition trigger | editable boolean | C/B `supervisor-policy` | PASS |
| UI-082 | Reviewer-blocked trigger | editable boolean | C/B `supervisor-policy` | PASS |
| UI-083 | Failed-attempts threshold | enable/disable + bounded threshold | C/B `supervisor-policy` | PASS |
| UI-084 | Repair threshold | enable/disable + bounded threshold | C/B `supervisor-policy` | PASS |
| UI-085 | No-progress percent | boundary 100/101 | C `enforces the exact…boundaries`; B `supervisor-policy` | PASS |
| UI-086 | Trigger-required validation | enabled with no trigger is rejected inline | C/B `supervisor-policy` | PASS |
| UI-087 | Max interventions | boundary 100/101; positive when enabled | C `enforces the exact…boundaries`; B `supervisor-policy` | PASS |
| UI-088 | Intervention mode | proposal-only or bounded pause | C/B `supervisor-policy` | PASS |
| UI-089 | Cooldown | boundary 86,400/86,401; positive for bounded pause | C `enforces the exact…boundaries`; B `supervisor-policy` | PASS |
| UI-090 | Escalate to Owner | editable boolean | C/B `supervisor-policy` | PASS |
| UI-091 | Route executable check | enabling fails with a route blocker | C `rejects enabling…` | PASS |
| UI-092 | Reset Supervisor | confirmation, default revision, audit | C/B `supervisor-policy` | PASS |
| UI-093 | Default Supervisor values | all defaults visible | manual visual N | PASS |
| UI-094 | Supervisor audit | entries/error/empty/retry states | — | NOT_TESTED |
| UI-095 | Supervisor route CTA | policy links to the Supervisor role editor; route can be configured/probed | C/B `supervisor-route` | PASS |

## Cross-cutting states

| ID | Surface / control | Expected result | Evidence | Result |
|---|---|---|---|---|
| UI-100 | Loading | labelled busy state | — | NOT_TESTED |
| UI-101 | Typed 4xx/CSRF | HTTP status is shown; code appears only when Core supplies one; no invented code | C/B `csrf-recovery` | PASS |
| UI-101b | Core error fidelity | CSRF is 403 without body/code; stale revision 409 has no code; probe credential failure is 409 with code | C/B `csrf-recovery`/`stale-revision`/`probe-failure` | PASS |
| UI-101c | First invalid field focus | focus moves to the first field with `aria-invalid` | C `moves focus…` | PASS |
| UI-101d | Hidden table headers | cell labels remain accessible at ≤900/≤720 px; axe at 834/390/320 | R responsive assertions; B responsive axe | PASS |
| UI-111 | Cross-role feedback isolation | a stale notice/error from role A is not shown on role B or after refresh | C `does not leak…`; B `cross-role-feedback` | PASS |
| UI-112 | Code-owned role flags | all fixtures require tool calls; explorer/librarian/implementer/repairer do not require structured output | C `keeps the fixture faithful…` | PASS |
| UI-113 | Supervisor seeded default | exact `Supervisor` name, disabled/unconfigured default route, no capability, policy no-progress 80% | C `keeps the fixture faithful…` + B `supervisor-route` | PASS |
| UI-114 | Core error shapes | bodyless CSRF 403, code-less stale 409, probe credential 409 with code; UI invents no code | C/B `csrf-recovery`/`stale-revision`/`probe-failure` | PASS |
| UI-115 | Reload with unsaved edits | confirmation before reloading the current revision | C `surfaces a stale revision…` (now dirty + confirmReload) | PASS |
| UI-116 | Policy drafts | refresh warns before discarding runtime/Supervisor edits; cancel preserves them | C `warns before refresh discards runtime…` | PASS |
| UI-117 | Probe concurrency | one probe in flight; another role cannot start a second; matrix explains disabled Probe | C `keeps a single probe in flight…`; B `probe-disabled` | PASS |
| UI-118 | Late response isolation | a late save of role A cannot clear role B's dirty flag, feedback or audit | C `keeps a role's dirty state and audit…` | PASS |
| UI-119 | Refresh lock | the role editor and matrix are disabled while refresh is in flight | C `disables the editor and matrix…` | PASS |
| UI-120 | Language change | changing only the locale does not reload or drop the role draft | C `keeps the role draft when only the language changes` | PASS |
| UI-102 | Keyboard focus | Tab reaches the matrix actions with visible focus | B `keyboard-focus` | PASS |
| UI-103 | English/Spanish | all new strings translated; layout reflows | C `Spanish`; B `spanish` | PASS |
| UI-104 | Responsive | no page overflow at 1440/834/390/320 px | R/B `responsive` | PASS |
| UI-105 | Axe | 0 serious/critical WCAG 2.2 A/AA automated violations | B `axe`; manifest | PASS |
| UI-106 | Console/network | no unexpected errors; expected 403/409/503 only | B `console` | PASS |
| UI-107 | Real Core browser journey | not run; fixture Core only | — | NOT_TESTED |
| UI-108 | Live capability probe | not run; no provider/credential authorization | — | NOT_TESTED |
| UI-109 | Default revision editing | not exposed; defaults visible + reset only | — | NOT_APPLICABLE |
| UI-110 | Handoff ledger / Supervisor runtime | not implemented by this slice | — | NOT_TESTED |
