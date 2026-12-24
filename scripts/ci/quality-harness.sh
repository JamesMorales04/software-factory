#!/usr/bin/env bash
# Local/CI quality lane for the stage-addressed harness and the Office typed
# lint/browser checks. It does not start Compose, a model or GitHub.
#
# Environment:
#   QUALITY_HARNESS_SKIP_AGENT_ROLES_GENERATED=1  skip the Rust role-DTO drift check
#   QUALITY_HARNESS_SKIP_AGENT_RUNTIME_GENERATED=1 skip the Rust runtime-DTO drift check
#   QUALITY_HARNESS_SKIP_AGENT_TOOLS_GENERATED=1 skip the Rust tool-grant DTO drift check
#   QUALITY_HARNESS_SKIP_BROWSER=1  skip the real-Chromium component lane
#   QUALITY_HARNESS_SKIP_A11Y=1     skip the axe floor
#   QUALITY_HARNESS_BROWSER_REPEAT  browser-component repeats (default 1; CI uses 20)
#   CHROMIUM_EXE=/path/to/chrome     browser executable for the component lane
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

log() { printf '\n== %s ==\n' "$*"; }

for tool in python3 npm curl; do
  command -v "$tool" >/dev/null 2>&1 || {
    printf 'BLOCKED: required tool is missing: %s\n' "$tool" >&2
    exit 2
  }
done

log "Python scenario-runner unit tests"
python3 -m unittest discover -s scripts/e2e/tests -v

log "Active execution-cutover and Refactor 2 vocabulary audits"
python3 scripts/ci/audit-agent-execution-cutover.py --quiet-exclusions
python3 scripts/ci/audit-refactor-2.py --quiet-exclusions
python3 -m unittest scripts.ci.test_audit_refactor_2
python3 -m unittest scripts/ci/test_container_build_context.py

log "Markdown relative links"
python3 scripts/ci/check-markdown-links.py --root .

if [[ "${QUALITY_HARNESS_SKIP_AGENT_RUNTIME_GENERATED:-0}" != "1" ]]; then
  log "Agent runtime DTO drift"
  bash scripts/ci/check-agent-runtime-generated.sh
fi

if [[ "${QUALITY_HARNESS_SKIP_AGENT_TOOLS_GENERATED:-0}" != "1" ]]; then
  log "Agent tool-grant DTO drift"
  bash scripts/ci/check-agent-tools-generated.sh
fi

if [[ "${QUALITY_HARNESS_SKIP_OFFICE_API_GENERATED:-0}" != "1" ]]; then
  log "Office API DTO drift"
  bash scripts/ci/check-office-api-generated.sh
fi

if [[ "${QUALITY_HARNESS_SKIP_AGENT_ROLES_GENERATED:-0}" != "1" ]]; then
  log "Agent role DTO drift"
  if command -v cargo >/dev/null 2>&1; then
    TS_RS_EXPORT_DIR="$ROOT/office/src/generated" \
      cargo test --locked -p factory-native --lib export_agent_role_bindings
    git diff --exit-code -- office/src/generated/agentRoles.ts
  elif command -v podman >/dev/null 2>&1 \
    && podman image exists "${FACTORY_DEV_IMAGE:-localhost/software-factory-dev:local}"; then
    bash scripts/ci/check-agent-roles-generated.sh
  else
    printf 'BLOCKED: agent role DTO drift requires cargo or the development image\n' >&2
    exit 2
  fi
fi

log "Scenario runner interface smoke"
python3 scripts/e2e/scenario.py --list >/dev/null
python3 scripts/e2e/scenario.py --help >/dev/null
python3 scripts/e2e/cassette.py scripts/fixtures/provider-cassette.example.json >/dev/null

if [[ ! -d office/node_modules ]]; then
  printf 'office/node_modules is missing; run npm ci in office first\n' >&2
  exit 2
fi

cd office
log "Office typecheck and production build"
npm run typecheck
npm run build

log "Office Biome and typed lint"
npm run lint
npm run lint:typed

log "Office dead-code/dependency check"
npm run knip

log "Office jsdom tests"
npm test -- --run

if [[ "${QUALITY_HARNESS_SKIP_BROWSER:-0}" != "1" ]]; then
  repeat="${QUALITY_HARNESS_BROWSER_REPEAT:-1}"
  for ((run = 1; run <= repeat; run += 1)); do
    log "Office real-browser component tests (${run}/${repeat})"
    npm run test:browser
  done
fi

if [[ "${QUALITY_HARNESS_SKIP_A11Y:-0}" != "1" ]]; then
  log "Office automated accessibility floor"
  a11y_port="${FACTORY_A11Y_PORT:-$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()')}"
  a11y_log="${TMPDIR:-/tmp}/factory-quality-a11y-vite-$$.log"
  a11y_probe="$(python3 -c 'import secrets; print(secrets.token_hex(16))')"
  FACTORY_A11Y_PROBE="$a11y_probe" npm run dev -- --port "$a11y_port" --strictPort >"$a11y_log" 2>&1 &
  a11y_pid=$!
  cleanup_a11y() {
    kill "$a11y_pid" 2>/dev/null || true
    wait "$a11y_pid" 2>/dev/null || true
  }
  trap cleanup_a11y EXIT
  ready=0
  for _ in $(seq 1 100); do
    if [[ "$(curl -fsS "http://localhost:${a11y_port}/__factory_a11y_probe" 2>/dev/null || true)" == "$a11y_probe" ]]; then
      ready=1
      break
    fi
    sleep 0.1
  done
  if ((ready != 1)); then
    printf 'BLOCKED: Office Vite server did not become ready; see %s\n' "$a11y_log" >&2
    exit 2
  fi
  FACTORY_OFFICE_URL="http://localhost:${a11y_port}/" npm run test:a11y
  cleanup_a11y
  trap - EXIT
fi

if [[ "${QUALITY_HARNESS_STAGE_TELEMETRY:-0}" == "1" ]]; then
  log "Stage telemetry focused checks"
  cargo xtask stage-telemetry node
fi

log "Quality harness lane PASS"
