# Codex ChatGPT authentication and native review

**Status:** protocol-only / **NOT_IMPLEMENTED** for the Compose deployment.
The host Rust protocol modules (`codex_auth`, `codex_review`) and their
fail-closed parsing tests exist, but the installed Compose stack does not
provide a Codex login/status flow or a native review activation path. Real
inference remains blocked until a separate bounded execution authorization is
issued and the missing Compose integration is implemented.

**Cutover — 2026-12-23 (amended 2026-12-24):** deployment uses one canonical
`reviewer` role, process, token and principal. Reviewer specializations are
Core-issued sessions/principals and skills, with optional per-specialization
route overrides and `COMBINED`/`INDEPENDENT` modes. See
[ADR-0051](../architecture/decisions/ADR-0051-agent-execution-cutover.md).
The `factory-reviewer` binary in this cutover is the deterministic final-diff
reviewer process; it does not implement `codex-login`, `codex-status` or
`FACTORY_CODEX_HOME` subcommands. Model-backed reviewer work runs through
Core-issued frozen session bundles.

## Current implementation boundary

- `compose.yaml` does **not** declare a `factory-codex-home` volume, a
  `codex-auth` service/profile or a `codex-status` service/profile. The Compose
  static policy therefore no longer requires `factory-codex-home`.
- `compose.yaml` does not set `FACTORY_CODEX_HOME` on the `reviewer` service and
  `compose.real-provider-uat.yaml` does not set `FACTORY_ENABLE_CODEX_REVIEW`.
  The retired `codex-auth`/`codex-status` Compose profile commands are **not
executable** and must not be used as an operator runbook.
- `native/src/codex_auth.rs` and `native/src/codex_review.rs` implement the
  protocol-level account/model/review boundary and fail-closed parsing,
  exercised by deterministic host tests with a restricted temporary
  `FACTORY_CODEX_HOME`. They are not wired into Compose.
- `factory-reviewer` only performs deterministic candidate inspection and
  submits a candidate-bound deterministic receipt. It selects no
  provider/model and renders no free-form role prompt.
- Containerized Codex stdio coding in the Worker remains unimplemented; the
  provider image pins Codex `0.156.1` for the Worker adapter experiments only.

Factory uses the official Codex App Server for authentication and review when
that integration is implemented in a future slice. It does not implement a
custom OAuth/token store, does not copy the host `~/.codex`, and does not
expose the credential to Workers, project workspaces, tools, prompts, browser
storage, logs or CI artifacts.

## Credential placement (target / host protocol only)

| Item | Location | Access |
|---|---|---|
| Codex home | **NOT_IMPLEMENTED in Compose.** Host protocol tests use a restricted temporary directory through `FACTORY_CODEX_HOME` only | protocol tests only; no Compose service receives it |
| Codex binary | `/usr/local/bin/codex` in the provider image | provider image only; reviewer image does not include a Codex login flow |
| Factory secrets | existing per-role `/config` volumes | unchanged |

The target `/codex-home` design is an absolute directory owned by UID/GID
`10001` and mode `0700`, read-only reviewer root apart from `/tmp`, `/state`
and the Codex volume. There is no host `CODEX_HOME`, host HOME, Podman socket or
arbitrary host path mount in that target.

The protocol implementation writes an official Codex permissions profile named
`factory-review` when driven by host tests. It extends `:read-only` and denies
tool-sandbox reads of the Codex home, `/config` (which holds the Core reviewer
token) and `/projects`. The app-server process loads auth/config before
applying that profile to tool execution. `codex sandbox -P factory-review` was
used in an earlier probe to verify that a denied file/directory is unreadable
while ordinary system files remain readable; see
[the isolation probe](../evidence/codex-review-isolation-2026-11-05.md).
The review features disable the shell, unified-exec, web-search and
collaboration tools. Trusted review policy and the exact SHA binding are in
developer instructions. The exact bounded diff is delivered as the user
message of an official `review/start` custom target, explicitly marked as
untrusted candidate source content. This is the only official lower-trust
content channel; the reviewer independently verifies the snapshot HEAD/tree,
generates the bounded diff from the exact SHA pair, and binds the receipt to
that candidate. Candidate text never enters the developer/system policy
channel and cannot execute code.

## Login and status — NOT_IMPLEMENTED

There is no Compose login or status command in this tree. The retired profile
commands for Codex login/status fail because no such services exist. Do not
invent replacement commands or mount a host `~/.codex` manually.

The target login flow remains an official ChatGPT device-code or browser login
(`account/login/start`) that prints a verification URL/user code and never
prints tokens or the auth file. Device code is the default; browser mode is
optional and still requires the operator to open the returned URL. API-key
login is rejected for this review profile. Do not set `OPENAI_API_KEY` or use
`codex login --with-api-key`.

The target status flow calls `account/read` and `model/list` and reports the
account type, whether `gpt-6-luna` appears exactly once and
`configurationReady`. Logged out, API-key, unsupported-account, hidden-model,
duplicate-model and missing-model states are not ready. `modelAccess` remains
`NOT_VERIFIED`: `model/list` is a catalog check, not proof that the plan can
use Luna. Implementing these checks as supported operator commands requires a
future Action, Compose service/volume policy, reviewer entry point and tests;
none of that is present today.

The single `reviewer` service is built from the dedicated `reviewer` image
target; it is not the verifier image. It authenticates with its canonical
process token and principal. Reviewer specialization sessions are derived by
Core from the frozen review assignment, not from separate processes or roles.

## Native review activation — NOT_IMPLEMENTED in Compose

The installed default keeps Codex review disabled. There is no Compose
`FACTORY_ENABLE_CODEX_REVIEW` toggle wired to Core or the reviewer in this
cutover, and `compose.real-provider-uat.yaml` does not set one. Do not add
`FACTORY_ENABLE_CODEX_REVIEW=1` to a local `.env` and assume Compose native
review works: the reviewer binary does not read it and does not implement the
Codex review flow.

Enabling native review in a future slice requires all of the following with
candidate-bound evidence: a dedicated `factory-codex-home` volume and
`FACTORY_CODEX_HOME` wiring, a supported login/status command or service, a
Core-owned activation/configuration contract, the reviewer App Server transport
and Compose policy/tests. Until then, model-backed reviewer behavior is the
Core-orchestrated `reviewer` role with frozen bundles; deterministic receipts
remain the supported reviewer process path.

## Evidence and failure behavior (protocol target)

- A clean Codex review must contain the canonical `No findings.` marker. Prose
  such as an overall-correctness sentence is not sufficient.
- `P0`/`P1` findings are blocking, `P2` warnings, `P3` informational.
- The target review receipt uses mechanism `CODEX_APP_SERVER`, provider
  `codex`, model `gpt-6-luna`, no model reservation and a request hash binding
  the candidate, tree, thread, turn and review text.
- Missing token usage is preserved as `usageKnown: false`; a PASS receipt is
  rejected. The reviewer submits `NOT_TESTED` instead.
- Logged-out, API-key, expired/changed credential, missing Luna, wrong
  provider/model, interrupted review, failed terminal status, changed candidate
  and unreadable output all produce `NOT_TESTED` or no receipt, never PASS.
- Each target review clones a disposable snapshot under `/state`, removes the
  remote, makes the tree read-only and removes it after the review. The frozen
  candidate is never modified.

## Remaining Owner actions

1. Treat the Compose ChatGPT login/status/review flow as `NOT_IMPLEMENTED`;
   schedule a separate Action if the product needs it.
2. Enter the OpenCode Go credential through the configured provider settings.
3. Issue a separate bounded live-execution authorization before any real
   inference. No real inference is performed by this runbook.

Do not claim provider-verified subscription status from this flow. OpenCode Go
Extra Usage remains the Owner-managed assumption recorded by ADR-0031.
