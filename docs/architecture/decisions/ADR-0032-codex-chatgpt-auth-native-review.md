# ADR-0032 — Dedicated Codex ChatGPT authentication and native review

**Status:** Accepted by the Product Owner on 2026-11-05.
**Amended by:** ADR-0052 (cutover implementation-status clarification; accepted target decision unchanged).
**Relates to:** ADR-0010 (frozen candidate quality pipeline), ADR-0018
(native Rust), ADR-0024/0025 (container-native and Office parity), ADR-0031
(Owner-confirmed subscription admission).

## Context

The Wave 3 acceptance suite needs an independent model review, but Factory must
not copy or mount the host's complete `CODEX_HOME`, expose a provider credential
to generic Workers or project tools, or fabricate a review through a generic
chat-completions endpoint. Codex supports an official App Server with
`account/read`, `account/login/start`, `model/list`, `review/start` and
`thread/read`.

## Decision

1. **One dedicated credential boundary.** Factory uses a dedicated
   `factory-codex-home` volume mounted only into the reviewer and the one-shot
   `codex-auth`/`codex-status` services. The reviewer image contains the pinned
   Codex App Server. No host `CODEX_HOME`, host HOME, Worker, project workspace,
   browser storage or CI artifact receives the credential.
2. **Official authentication.** Login uses `account/login/start` with the
   official ChatGPT device-code or browser flow. Status uses `account/read`.
   API-key authentication and unsupported or ambiguous account states are
   rejected for the acceptance profile.
3. **Exact model identity.** `model/list` must contain exactly one visible
   `gpt-6-luna` entry. Review threads request that exact model and the `openai`
   App Server provider, with provider-model fallback disabled.
4. **Native review transport.** A fresh disposable snapshot is created from
   the frozen repository and exact candidate commit. The reviewer starts a new
   read-only App Server thread and calls `review/start` with an exact-SHA-bound
   custom target. Trusted developer policy names the candidate SHA/tree; the
   verified bounded diff is the lower-trust user message. This is the official
   channel that keeps candidate content out of developer/system policy. It
   requires terminal completion, exact thread/turn identity, unchanged
   candidate HEAD/tree and a bounded timeout/interrupt. It never edits the
   candidate and removes the snapshot afterwards.
5. **Candidate content is not policy.** Trusted review policy and the exact
   candidate SHA/tree binding live in developer instructions. The bounded
   unified diff is delivered as the user message of an official
   `review/start` custom target and explicitly marked untrusted. Candidate
   comments, documentation or filenames never enter the developer/system
   policy channel and cannot execute tools or independently produce a receipt.
6. **Fail-closed receipts.** Review output is converted conservatively into
   Factory findings. A clean result requires exactly one canonical
   `No findings.`/`No issues found.` line; any additional text, including a
   contradictory finding, is `NOT_TESTED`. Recognised priority headings become
   findings. The quality receipt
   uses mechanism `CODEX_APP_SERVER`, provider `codex`, model `gpt-6-luna`, no
   model reservation and a request hash. Missing usage remains `UNKNOWN` and
   cannot produce `PASS`.
7. **Opt-in activation.** Codex review is enabled by
   `FACTORY_ENABLE_CODEX_REVIEW=1`; the default Compose stack keeps it off. The
   reviewer is the only permanent service granted `factory-egress` in addition
   to the control network, because it owns the ChatGPT credential and must
   reach the official endpoints.

### Trust boundary

Core cannot independently attest a Codex App Server turn without provider-issued
evidence. A `CODEX_APP_SERVER` PASS receipt is authored by the dedicated
reviewer role; Core validates candidate binding, mechanism, exact
`codex/gpt-6-luna` provenance, the no-reservation rule, known usage and the
request-hash shape. A compromised reviewer token is therefore equivalent to a
compromised reviewer process, exactly as for other reviewer-authored receipts.
The receipt is not described as provider-verified. A candidate or model output
never becomes authority.

## Consequences

- Native review requires the reviewer image and the dedicated Codex volume.
- The Owner must complete the official ChatGPT login once per Factory volume;
  this is a CLI/Compose bootstrap, not a browser-stored credential.
- Real Codex inference still requires a separate bounded execution
  authorization. Deterministic fixture tests and local protocol probing do not
  prove real-provider behavior.
- The OpenCode Go Extra Usage assumption remains governed by ADR-0031 and is
  not upgraded to provider-verified evidence by this ADR.

## Amendment (2026-12-24 cutover clarification)

The Compose `codex-auth`/`codex-status` profiles, the `factory-codex-home`
Compose volume and the `FACTORY_ENABLE_CODEX_REVIEW` Compose activation are
**NOT_IMPLEMENTED** in the current agent-execution cutover. The single
`factory-reviewer` binary is the deterministic final-diff reviewer process and
does not implement `codex-login` or `codex-status` subcommands. The Rust
`codex_auth`/`codex_review` modules and host tests remain protocol-level
coverage only; the reviewer Compose service does not receive
`FACTORY_CODEX_HOME` and `compose.real-provider-uat.yaml` does not set
`FACTORY_ENABLE_CODEX_REVIEW`. Implementing the historical login/status/native
review flow requires a new Action, Compose policy update, supported operator
command and candidate-bound evidence. See
[codex-review-auth.md](../../operations/codex-review-auth.md).
