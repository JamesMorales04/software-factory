# E2E fixture provider binding

**Status:** source binding report. Not runtime evidence; no paid model was run.

## Binding

The authorized Python E2E route keeps `provider: opencode`/`opencode-go` and is
redirected by the existing fixture transport when the process is explicitly in
fixture mode:

- `native/src/bin/worker.rs:974-979` — `FACTORY_PROVIDER_KIND=fixture` sets
  `fixture_override`; a stored live provider profile is not silently used.
- `native/src/bin/worker.rs:1342-1357` — the fixture transport may serve
  `opencode` and `opencode-go` assignments; Codex/non-matching providers fail
  closed.
- `native/src/bin/worker.rs:1651-1661` — container provider kind falls back to
  `FACTORY_PROVIDER_KIND` and accepts only `fixture` or `opencode`.
- `compose.yaml:443` — Worker receives `FACTORY_PROVIDER_KIND` from the
  environment.
- `compose.e2e.yaml:14` — Core is set to `FACTORY_PROVIDER_KIND=fixture` for
  the deterministic E2E override.
- `scripts/e2e/common.py` — the canonical scenario exports
  `FACTORY_PROVIDER_KIND=fixture` to Compose.
- `xtask/src/bin/factory-e2e.rs` — the Rust host bootstrap exports
  `FACTORY_PROVIDER_KIND=fixture` and `FACTORY_E2E_PROVIDER=fixture`.
- `native/src/bin/e2e_coordinator.rs` — `require_fixture_mode` rejects
  freeze/delegate/test-support admissions unless one of those fixture markers
  is explicit.

The Rust shadow does not change the authorized route payload: freeze uses
`provider: opencode`; delegation uses `route.provider: opencode`.

## Negative boundary

If Core/Worker are not explicitly in fixture mode, the fixture override is not
selected and the Rust shadow's `require_fixture_mode` fails before network. A
wrongly configured Core cannot be treated as a fixture run by this harness.
The real test-support admission boundary remains the Core `test-support` build
plus operator bearer; the client-side guard is defense in depth only.

## Remaining deterministic checks

When Cargo is available:

1. Build the fixture Core/Worker with `FACTORY_PROVIDER_KIND=fixture`.
2. Assert `worker.rs` fixture transport receives an `opencode` assignment and
   never contacts a real provider.
3. Run a negative with the fixture marker absent and assert fail-closed before
   admission/network.
4. Run the existing test-support fixture dispatch/recovery tests; no paid
   provider is authorized.
