# Protocol crate review: MCP client, JSON-RPC and SSE framing

**Status:** `IMPLEMENTED` for the deterministic slice; live MCP servers and the
container/browser lanes remain `NOT_TESTED`. This note records the crate
evaluation required by [dependency selection](../engineering/dependency-selection.md).
It is not independent acceptance and grants no authority.

**Base:** `12f420936224c3553745020e9d6385007b499d98`. **Date:** 2026-11-24.

## Capability actually needed

| Path | Need | Current implementation at base |
| --- | --- | --- |
| `native/src/tool_gateway.rs` | MCP client over Streamable HTTP and stdio: JSON-RPC envelopes, `initialize`, session id, request/response correlation, cancellation, bounded responses | hand-rolled `HttpMcpClient`, `StdioProcess`, `StdioMcpClient`, `parse_sse_messages` |
| `native/src/context7.rs` | the same MCP client for the read-only Context7 source | a second hand-rolled copy (`post`, `open`, `call_tool`, `parse_sse`) |
| `native/src/sse.rs` | incremental, bounded SSE framing for OpenCode event streams | hand-rolled byte/line state machine |
| `native/src/provider_stream.rs` | reconnect cursor and duplicate suppression over the SSE framing | own policy (retained) |

The domain invariants (catalog, roles, audit, rate limit, timeout, response
bound, reconnect budget, replay window, session identity) are **not** a library
capability and stay in Factory code.

## Candidates and evidence

Primary sources fetched on 2026-11-24: the crates.io sparse index
(`index.crates.io`), the published `.crate` manifests, OSV (`api.osv.dev`) and
the RustSec advisory database.

| Crate | Version selected | License | MSRV | OSV advisories | Verdict |
| --- | --- | --- | --- | --- | --- |
| `rmcp` (official MCP Rust SDK) | `3.11.0` | Apache-2.0 | 1.88 | 9 reported for the crate, all fixed at ≤ 3.9.0 (`RUSTSEC-2026-0189/0457/0461/0462`, GHSA-…); none affects 3.11.0 | **ADOPTED** for MCP transport/handshake |
| `sse-core` (SSE state machine) | `0.2.3` | MIT OR Apache-2.0 | 1.79 | 0 | **ADOPTED** for SSE framing |
| `reqwest` (aliased `reqwest-rmcp`, required by the SDK's Streamable HTTP client) | `0.13.5` | MIT OR Apache-2.0 | 1.85 | 0 | **ADOPTED** (see residual risk: second major) |
| `rustls` (process TLS provider for that client) | `0.23.46` | Apache-2.0 OR ISC OR MIT | 1.71 | advisories fixed at or below 0.23.46; none affects 0.23.46 | **ADOPTED** with the existing ring provider |
| `process-wrap` (rmcp stdio dependency) | `10.0.2` (transitive) | MIT | 1.87 | 0 | **ADOPTED transitive** |
| `sse-stream` (rmcp SSE decoding) | `0.2.6` (rmcp's `^0.2.4`) | MIT OR Apache-2.0 | not declared | 0 | **ADOPTED transitive** |

### Rejected alternatives

- **Keep the hand-rolled transports.** Rejected: two independent JSON-RPC/SSE
  implementations, no request cancellation, no session-expiry recovery and
  unbounded SSE record accounting on the MCP path.
- **`eventsource-stream 0.2.3`.** Rejected: last release is edition-2018 era, no
  payload bound, and framing would still need a custom size limiter.
- **`sse-stream 0.2.4` directly.** Rejected as the primary parser: no payload
  limit, and it errors on extension fields and repeated `event:`/`id:` lines,
  which is stricter than the SSE dispatch rules. It remains as rmcp's internal
  decoder only.
- **A new bespoke JSON-RPC framework.** Rejected: `rmcp` is the protocol's
  official implementation and already models the envelopes, handshake and
  session. Factory adds no protocol types of its own.
- **Migrating every `reqwest` caller to 0.13.** Rejected for this slice as
  unrelated blast radius; the alias confines the second major to the adapter.

## Implemented shape

- `native/src/mcp_client.rs` (new) is the only place that names `rmcp`. It
  exposes `HttpMcpClient` and `StdioMcpClient` with a domain result
  (`serde_json::Value`) and typed errors (`Config`, `InvalidArguments`,
  `Transport`, `ResponseTooLarge`, `Protocol`).
- The handshake is pinned to `2025-03-26`; the negotiated answer must be a known
  handshake version or the call fails closed before any tool call.
- HTTP: HTTPS only (loopback HTTP only when the caller explicitly allows it for
  a test), no redirects, no embedded credentials, one session per client,
  bounded JSON body and SSE event size, bounded error diagnostics.
- The endpoint check is not a general SSRF boundary: it rejects a non-HTTPS
  scheme and embedded credentials but does not resolve or pin the destination
  address. Destination restriction comes from the gateway's immutable trusted
  endpoint table (`context7` and `github-read` exact URLs, or explicit loopback
  for tests) enforced by `tool_gateway::GatewayConfig::validate`; the adapter
  must not be reused as a general outbound HTTP client.
- When the per-call client deadline expires, the adapter cancels the in-flight
  request, drops the SDK session and makes the next call re-handshake instead of
  reusing a wedged session. Dropping the caller's future without deadline expiry
  does not reset the session: an already-bound session remains and the next call
  reuses it; only the timeout branch resets.
- stdio: explicit argv, cleared environment plus the configured map, stderr
  discarded, child killed on drop/timeout/reset.
- `tool_gateway.rs` keeps the immutable catalog, role filter, argument digest,
  rate limiter, audit log and per-tool timeout/bound. The removed code is the
  hand-rolled HTTP/stdio/JSON-RPC/SSE transport (about 500 lines).
- `context7.rs` keeps only Context7 request bounds and text parsing; it reuses
  one SDK session instead of reopening one per operation.
- `sse.rs` delegates framing and the payload limit to `SseDecoder::with_limit`
  and keeps the OpenCode session identity envelope. The decoder exposes the SSE
  id as sticky, as the standard requires; `provider_stream.rs` keeps its
  reconnect policy and bounded replay window. Duplicate suppression is a
  best-effort, id-keyed filter, not exactly-once: a replayed id still in the
  window is skipped for the first resumed frame and a same-id/same-payload frame
  inside one stream is skipped, but a sticky-id frame with a new payload is
  delivered. An effect can therefore be applied at least once around a
  reconnect, and callers must be idempotent or reconcile duplicates.
- An SSE event with no `data:` field is not dispatched; a present but empty
  `data:` field dispatches an empty payload, which the OpenCode envelope then
  rejects as non-JSON. The parser does not silently drop the empty-payload
  frame.

## Negative and equivalence coverage

| Test | Invariant |
| --- | --- |
| `context7::resolves_ranks_and_fetches_bounded_docs_on_one_session` | SSE response framing, session header binding, one `initialize`, protocol version `2025-03-26` |
| `context7::rejects_a_server_that_negotiates_an_unsupported_protocol_version` | handshake fails closed on an unknown version |
| `context7::rejects_non_https_endpoints` | HTTPS-only egress |
| `mcp_client::rejects_plaintext_non_loopback_and_credential_endpoints` | non-HTTPS and embedded-credential rejection (destination allowlisting belongs to the gateway) |
| `mcp_client::response_bound_cannot_exceed_the_hard_ceiling` | 256 KiB hard ceiling |
| `mcp_client::only_object_arguments_reach_the_sdk` | argument shape validation |
| `tool_gateway::http_streamable_sse_response_is_parsed` | Streamable HTTP SSE path |
| `tool_gateway::http_malformed_response_fails_closed` | malformed response is not accepted |
| `tool_gateway::http_rejects_a_mismatched_json_rpc_id` | foreign JSON-RPC id is never the call result |
| `tool_gateway::http_applies_the_tool_response_bound_while_reading` | per-tool response bound |
| `tool_gateway::http_oversized_sse_event_fails_closed` | transport-level SSE ceiling |
| `tool_gateway::http_tool_timeout_covers_initialization` | one deadline covers handshake and call |
| `tool_gateway::stdio_transport_initializes_and_calls_a_tool` | stdio initialize/tool path with an interleaved notification |
| `tool_gateway::stdio_rejects_an_oversized_line` | stdio response bound |
| `tool_gateway::stdio_child_does_not_inherit_the_gateway_environment` | environment isolation |
| `tool_gateway::stdio_malformed_line_fails_closed` | malformed stdio framing |
| `tool_gateway::stdio_timeout_resets_and_kills_the_child` | timeout, reset and process cleanup |
| `sse::rejects_oversized_records_with_explicit_limit` | bounded SSE payload |
| `sse::event_without_a_data_field_is_not_dispatched` | a `data`-less frame is dropped while an empty `data:` frame is dispatched |
| `sse::sticky_id_is_inherited_by_a_frame_without_its_own_id` | parser-level sticky id inheritance |
| `sse::handles_split_crlf_and_multiline_data`, `every_byte_chunk_boundary_is_supported` | framing equivalence |
| `sse::ignores_unknown_fields_and_retry_only_events` | extension fields do not break the stream |
| `sse::invalid_utf8_data_is_bounded_and_never_becomes_a_valid_envelope` | invalid bytes never become a valid envelope |
| `provider_stream::replayed_event_is_not_reapplied_after_a_reconnect` | same-id/same-payload replay suppression after reconnect |
| `provider_stream::sticky_id_replay_after_a_reconnect_can_repeat_a_payload` | at-least-once boundary: a sticky-id payload can repeat after reconnect (asserts the inherited ids) |
| `provider_stream::duplicate_ids_with_the_same_payload_do_not_repeat_effects` | duplicate id + payload suppression |
| `provider_stream::sticky_id_does_not_suppress_events_without_their_own_id` | sticky-id semantics |
| `provider_stream::missing_terminal_exhausts_reconnect_budget` | reconnect budget fails closed |
| `tool_gateway::http_timeout_cancels_the_in_flight_request_and_reconnects` | client deadline cancels the request and the next call re-handshakes |

## Verification

Candidate-bound commands run in the isolated worktree at this revision (Cargo
lane coordinated with the owner's build window and a lane-private target
directory). The exact `sha`, `tree`, `dirty_count`, `CARGO_TARGET_DIR`,
start/end UTC and exit codes are recorded in
`protocol-gates-0bffe007e6b7-20261125T164333Z.log`:

| Command | Result |
| --- | --- |
| `cargo check -p factory-native --lib` | `PASS` |
| `cargo clippy -p factory-native --locked --all-targets --all-features -- -D warnings` | `PASS` (exit 0) |
| `cargo test -p factory-native --locked --lib` | `PASS` — 1209 passed, 0 failed, 4 ignored |
| `cargo test -p factory-native --locked --test provider_chaos` | `PASS` — 16 passed |
| `cargo fmt --all --check` | `PASS` |

The following gates are **not** candidate-bound for `0bffe007` and are not
presented as a `PASS` for this SHA:

| Command | Status |
| --- | --- |
| `cargo deny check licenses bans sources` | `NOT_RUN for this candidate` — inherited from `409e0453` (author-reported; not re-run here) |
| `cargo audit` | `NOT_RUN for this candidate` — inherited from `409e0453` (author-reported; its two allowed warnings were not re-observed here) |
| `cargo check -p factory-cli -p xtask --all-targets --locked` | `NOT_RUN for this candidate` — no candidate-bound log; not re-run here |

`cargo check --workspace --all-targets` without `test-support` is not a
supported lane: the pre-existing `tests/test_support_environment_optin_store.rs`
references a helper gated on `any(test, feature = "test-support")`. The
canonical `clippy --all-features` lane above covers that target and passed.

Edition/alias check: `rmcp 3.11.0` is edition 2024, `sse-core 0.2.3` and the
aliased `reqwest 0.13.5` are edition 2021 with Rust 1.85 MSRV; cross-edition
dependencies are supported by this edition-2024 crate, and the `reqwest-rmcp`
package alias keeps the SDK transport distinct from the existing `reqwest 0.12`
import path.

`NOT_TESTED`: live Context7, GitHub read-only MCP and Playwright MCP calls; the
canonical Compose image build with the new dependencies (no Dockerfile/topology
change, but the image was not rebuilt here); browser/Office lanes; independent
verification and the Quality Gate.

## Office and parity impact

`impact: none`. No route, control, form, state, action, filter, dialog, label,
Core projection or capability state changes. Gateway status/catalog/audit
projections and Office Diagnostics are unchanged; the transport swap is
invisible to the operator. Runtime/Compose topology, mounts, networks and egress
destinations are unchanged.

## Residual risks

1. **Two `reqwest` majors.** The crate keeps `0.12` for the other 200+ call
   sites and adds `0.13` only for the SDK transport. Duplicate versions are
   allowed by `deny.toml` (`multiple-versions = "warn"`) but increase build time
   and binary size.
2. **TLS provider.** The MCP transport is built with `rustls-no-provider`; the
   adapter installs the existing ring provider once (`rustls::crypto::ring`).
   This avoids `aws-lc-rs`/`aws-lc-sys`, a native CMake build step in the
   container builder image, and a second crypto backend. If another component
   installs a process-wide provider first, that provider is kept.
3. **stdio line ceiling.** `rmcp`'s default 16 MiB line cap is higher than the
   previous 256 KiB read clamp; the per-tool 256 KiB bound is still enforced on
   the decoded result, so memory stays bounded but the transient peak is larger.
4. **Version negotiation.** A server that answers with `2025-06-18` or
   `2025-11-25` is accepted (known handshake versions). Live Context7 and
   Playwright behavior beyond the deterministic fakes is `NOT_TESTED`.
5. **No live or browser evidence.** This note does not claim a real MCP call,
   independent verification, acceptance or merge.
6. **At-least-once reconnect.** `provider_stream` deduplicates by event id over a
   bounded window; a sticky-id payload can be delivered again after a reconnect.
   The Worker must keep effects idempotent or reconcile them. No exactly-once
   delivery is claimed.
