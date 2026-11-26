# Agent-role Office option matrix

Candidate: `0386932b0c1be228f97dcf3db8628a1822073b04`.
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
| UI-025 | Max input tokens | 1…10,000,000; capability context bound | C/B `inline-validation` | PASS |
| UI-026 | Max output tokens | 1…1,000,000; model output/context bound | C `inline-validation` | PASS |
| UI-027 | Timeout seconds | 1…3600 | C `edits every…` | PASS |
| UI-028 | Max retries | 0…10 | C/B `csrf-recovery` | PASS |
| UI-029 | Max concurrency | 1…32; global ceiling shown as effective | C `edits every…` | PASS |
| UI-030 | Fallback policy | fail-closed or declared route | C/B `inline-validation` | PASS |
| UI-031 | Fallback provider/model/thinking | required, different from primary, declared capability | C `inline-validation` | PASS |
| UI-032 | Per-field source/effective value | every field shows its `fieldSources` and effective value | C `renders…`/`edits every…` | PASS |
| UI-033 | Tool pack authority | read-only with the code-owned reason and allowed packs | C/B `editor-fields` | PASS |
| UI-034 | Default route values | exact default revision values are visible | C `default`/manual N | PASS |
| UI-035 | Save revision | PUT exact `expectedRevision`; no `toolPack`; success notice | B `save-route` | PASS |
| UI-036 | Stale revision | typed 409, clear reload action, exact reload | C/B `stale-revision` | PASS |
| UI-037 | CSRF failure | typed 403, draft preserved, retry succeeds | C/B `csrf-recovery` | PASS |
| UI-038 | Disable confirmation | cancel path and explicit disable path; save only after confirm | C `requires confirmation…` | PASS |
| UI-039 | Reset confirmation | cancel path and reset path; default revision explained | C/B `reset-role` | PASS |
| UI-040 | Role audit entries | entries load and render | C `loads and renders role audit` | PASS |
| UI-040b | Role audit error/empty/retry | explicit error, empty and retry states | — | NOT_TESTED |

## Capability probe

| ID | Surface / control | Expected result | Evidence | Result |
|---|---|---|---|---|
| UI-050 | Declared vs verified facts | both columns and declaration/verification source | C/B `probe-success` | PASS |
| UI-051 | Missing capability | probe disabled; explicit explanation | implementation review only | NOT_TESTED |
| UI-052 | Run probe | exact provider/model POST | C/B `probe-success` | PASS |
| UI-053 | Probe success | status, applied flag, detail, no credential | C/B `probe-success` | PASS |
| UI-054 | Authorization | max calls/input/output/cost, issue/expiry | C/B `probe-success` | PASS |
| UI-055 | Measured usage | calls/input/output/cost/usageKnown/actor | C/B `probe-success` | PASS |
| UI-056 | Probe in flight/denied/unavailable | typed status + code, no invented result | C/B `probe-failure` | PASS |
| UI-057 | Credential redaction | no provider credential is rendered | B content assertion | PASS |

## Runtime policy

| ID | Surface / control | Expected result | Evidence | Result |
|---|---|---|---|---|
| UI-060 | Implementer concurrency | 1…32, source/revision, save | C/B `runtime-policy` | PASS |
| UI-061 | Reviewer concurrency | 1…32, source/revision, save | C/B `runtime-policy` | PASS |
| UI-062 | Default timeout | 1…3600, liveness-not-cap explanation | C/B `runtime-policy` | PASS |
| UI-063 | Default retries | 0…10 | C/B `runtime-policy` | PASS |
| UI-064 | Handoff TTL | 1…86,400 | C/B `runtime-policy` | PASS |
| UI-065 | No-progress threshold | 1…100; cannot weaken deterministic breaker | C/B `runtime-policy` | PASS |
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
| UI-083 | Failed-attempts threshold | enable/disable + 1…100 | C/B `supervisor-policy` | PASS |
| UI-084 | Repair threshold | enable/disable + 1…100 | C/B `supervisor-policy` | PASS |
| UI-085 | No-progress percent | enable/disable + 1…100 | C/B `supervisor-policy` | PASS |
| UI-086 | Trigger-required validation | enabled with no trigger is rejected inline | C/B `supervisor-policy` | PASS |
| UI-087 | Max interventions | 0…100; positive when enabled | C/B `supervisor-policy` | PASS |
| UI-088 | Intervention mode | proposal-only or bounded pause | C/B `supervisor-policy` | PASS |
| UI-089 | Cooldown | 0…86,400; positive for bounded pause | C/B `supervisor-policy` | PASS |
| UI-090 | Escalate to Owner | editable boolean | C/B `supervisor-policy` | PASS |
| UI-091 | Route executable check | enabling fails with a route blocker | C `rejects enabling…` | PASS |
| UI-092 | Reset Supervisor | confirmation, default revision, audit | C/B `supervisor-policy` | PASS |
| UI-093 | Default Supervisor values | all defaults visible | manual visual N | PASS |
| UI-094 | Supervisor audit | entries/error/empty/retry states | — | NOT_TESTED |

## Cross-cutting states

| ID | Surface / control | Expected result | Evidence | Result |
|---|---|---|---|---|
| UI-100 | Loading | labelled busy state | — | NOT_TESTED |
| UI-101 | Typed 4xx/CSRF | typed HTTP status + code; no success claim | C/B `csrf-recovery` | PASS |
| UI-102 | Keyboard focus | Tab reaches the matrix actions with visible focus | B `keyboard-focus` | PASS |
| UI-103 | English/Spanish | all new strings translated; layout reflows | C `Spanish`; B `spanish` | PASS |
| UI-104 | Responsive | no page overflow at 1440/834/390/320 px | R/B `responsive` | PASS |
| UI-105 | Axe | 0 serious/critical WCAG 2.2 A/AA automated violations | B `axe`; manifest | PASS |
| UI-106 | Console/network | no unexpected errors; expected 403/409/503 only | B `console` | PASS |
| UI-107 | Real Core browser journey | not run; fixture Core only | — | NOT_TESTED |
| UI-108 | Live capability probe | not run; no provider/credential authorization | — | NOT_TESTED |
| UI-109 | Default revision editing | not exposed; defaults visible + reset only | — | NOT_APPLICABLE |
| UI-110 | Handoff ledger / Supervisor runtime | not implemented by this slice | — | NOT_TESTED |
