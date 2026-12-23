# W8 evidence — 2026-12-23

All evidence is candidate-local and deterministic. Model/provider responses in
the browser journey are deterministic fixture HTTP data; no paid/live provider
inference, real-agent evaluation, real Compose stack, host Tailscale transport
or Windows host was exercised (`NOT_TESTED`).

## Artifacts

- `browser-lead-exceptions-journey.json` — real Core + Vite + Chromium
  (`FACTORY_W8_JOURNEY=1`, full deterministic fixture Worker/verifier/reviewers)
  covering UI Project registration/configuration, PlanSummary preparation,
  Planner consistency review bound to the summary digest, Decision Inbox
  approval of a pending request-bound delivery exception, autonomous fixture
  completion to `ACCEPTED` Gate, Core restart persistence, UI follow-up child
  creation with parent/source message linkage, and 1440/834/390 responsive
  overflow checks.
- `config-restore-e2e.json` — real Core source config + work state, `./factory
  config export` to a mode-0600 file (secrets never logged), stop source Core,
  fresh database volume, `./factory config validate` (non-mutating) and
  `./factory config import`, restored runtime/provider (secret redacted)/
  execution profile/autonomy charter/planner agent role (re-probed capability),
  proof that old intake/campaign/events are absent, and Office browser
  verification of restored Project/charter/provider Settings.
- `fixture-evals.json` — deterministic `factory-fixture-evals` report over the
  embedded Cargo/Node/Python/Go/generic fixture corpus
  (`W8-MULTI-STACK-FIXTURE-1`). `fixtureOnly: true`, `liveProvider: NOT_TESTED`,
  `productivityCapsApplied: false`. Explicitly authored fixture data, not live
  inference or real-agent evaluation.

## Exact local commands

```sh
# real browser lead/exceptions/follow-up journey (full fixture line)
CARGO_TARGET_DIR=/home/james/Escritorio/Development/software-factory/target \
FACTORY_BROWSER_NO_SANDBOX=1 FACTORY_W8_JOURNEY=1 \
CHROMIUM_EXE=/home/james/.cache/ms-playwright/chromium-1248/chrome-linux64/chrome \
node office/e2e-browser/intake-journey.mjs

# fresh-volume config restore E2E
CARGO_TARGET_DIR=/home/james/Escritorio/Development/software-factory/target \
FACTORY_BROWSER_NO_SANDBOX=1 \
CHROMIUM_EXE=/home/james/.cache/ms-playwright/chromium-1248/chrome-linux64/chrome \
node office/e2e-browser/config-restore-journey.mjs

# deterministic fixture evaluation report
CARGO_TARGET_DIR=/home/james/Escritorio/Development/software-factory/target \
cargo run --locked -p factory-native --bin factory-fixture-evals -- \
w8-fixture-matrix-2026-12-23
```
