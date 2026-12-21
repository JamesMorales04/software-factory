# Security/operability P1 hardening (initial slice)

**Status:** Core/binary/deployment deterministic slice; implementer self-tests
only, not independent verification or security certification. **Date:**
2026-12-21.

**Source:** audit findings AUD-01, AUD-03, AUD-06 and AUD-08 (check container
capability), plus AUD-05 direct-log redaction.

## Changes

- **AUD-01 bounded runtime entrypoint waits:** `deploy/runtime-entrypoint.sh`
  now waits for `/config/.ready` with a hard bound (default 120s, exit 78 if
  absent) and waits only bounded intervals for the provider (300s), dependency
  (120s) and environment-builder (120s) rootfs bundles. Missing optional
  bundles log an explicit warning and let the runtime broker start degraded
  instead of blocking the whole stack on a failed optional one-shot bundle.
  Timeouts are overrideable through `FACTORY_RUNTIME_*_TIMEOUT_SECS`.
- **AUD-03 provider session lifetime reaper restored:** the Worker no longer
  sends `Duration::ZERO`; it defaults to a bounded 3600s provider lifetime and
  accepts `FACTORY_PROVIDER_MAX_LIFETIME_SECS` in `1..=3600`. The runtime broker
  now rejects `timeout_secs = 0` at `/v1/providers/start` so the reaper is
  always armed, and performs a startup epoch sweep of leftover
  `factory-provider-*` containers with the provider owner label.
- **AUD-08 check container capability removed:** the offline check container no
  longer adds `NET_ADMIN`; it already runs with `--network=none`,
  `--cap-drop=all` and `no-new-privileges`.
- **AUD-05/06 direct-log redaction and broader sensitive context filtering:**
  Worker, Verifier and Reviewer direct `eprintln!` diagnostics now pass through
  `telemetry::redact` (`log_line!` macro). The Worker source-context filter adds
  common token forms (`ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_`, `github_pat_`,
  `xox[baprs]-`, `AKIA`, JWT `eyJhbGciOi`), additional private-key markers and
  sensitive path components/files (`.git`, `.ssh`, `.aws`, `.kube`, `.docker`,
  `.gnupg`, `.env.*`, `.p12`, `.pfx`).

## Verification and limits

- Runtime broker unit test
  `startup_epoch_sweep_removes_leftover_provider_containers` covers the sweep;
  Worker sensitivity-pattern unit test covers token/path filtering; Worker,
  Verifier and Reviewer bin test suites pass.
- **NOT_TESTED / still open:** aggregate memory/disk/provider-session quotas and
  Compose resource limits (AUD-04), per-role Codex home isolation (AUD-07),
  read-only `/nix` for check phases or non-root check UID (AUD-09), centralized
  `hardened_git` and token-leak env scrubbing for `git push` (D-01), real
  Compose/Podman failure injection for an absent optional bundle, and live
  log-secret canaries.
