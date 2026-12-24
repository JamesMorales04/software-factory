#!/usr/bin/env bash
# Read-only candidate self-test driver.
#
# This is NOT independent verification or Factory acceptance. It is a
# development diagnostic that a candidate can potentially alter; the Factory
# independent Verifier, reviewers and Quality Gate remain authoritative.
#
# Exports the exact git object to a disposable directory, removes write
# permission from the candidate, runs the Rust checks with a target directory
# outside the candidate, and strips most of the host environment. Limits that
# remain explicit: Rust/Cargo toolchain and cache paths (RUSTUP_HOME,
# CARGO_HOME, PATH) come from the host for this diagnostic, and their binary
# hashes plus versions are recorded in the output. With --office the Office
# dependencies are installed with `npm ci` inside a disposable copy of the
# exported `office/` directory; no host `node_modules` is linked or reused, and
# toolchain plus lockfile/node_modules hashes are recorded. This is development
# infrastructure, not Factory acceptance or isolation certification. Use the
# canonical container lanes for isolated tooling.
#
# Usage: scripts/ci/verify-candidate.sh <sha> [--skip-native] [--office]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SHA="${1:?usage: verify-candidate.sh <sha> [--skip-native] [--office]}"
shift
SKIP_NATIVE=0
OFFICE=0
for argument in "$@"; do
  case "$argument" in
    --skip-native) SKIP_NATIVE=1 ;;
    --office) OFFICE=1 ;;
    *) printf 'unknown argument: %s\n' "$argument" >&2; exit 2 ;;
  esac
done

WORK="$(mktemp -d /var/tmp/factory-verify-candidate.XXXXXXXX)"
TARGET="$(mktemp -d /var/tmp/factory-verify-target.XXXXXXXX)"
SCRATCH="$(mktemp -d /var/tmp/factory-verify-scratch.XXXXXXXX)"
cleanup() {
  chmod -R u+w "$WORK" "$SCRATCH/office" 2>/dev/null || true
  rm -rf "$WORK" "$TARGET" "$SCRATCH"
}
trap cleanup EXIT

cd "$ROOT"
git cat-file -e "${SHA}^{commit}"
git archive "$SHA" | tar -x -C "$WORK"
mkdir -p "$SCRATCH/home" "$SCRATCH/tmp"
chmod -R a-w "$WORK"

run() {
  env -i \
    PATH="$PATH" \
    HOME="$SCRATCH/home" \
    TMPDIR="$SCRATCH/tmp" \
    RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" \
    CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" \
    CARGO_TARGET_DIR="$TARGET" \
    CARGO_TERM_COLOR=never \
    NO_COLOR=1 \
    "$@"
}

record_tool() {
  local name="$1" resolved
  resolved="$(command -v "$name" 2>/dev/null || true)"
  if [[ "$name" == "cargo" || "$name" == "rustc" ]] && command -v rustup >/dev/null 2>&1; then
    resolved="$(rustup which "$name" 2>/dev/null || printf '%s' "$resolved")"
  fi
  if [[ -n "$resolved" && -x "$resolved" ]]; then
    printf 'provenance: tool=%s path=%s sha256=%s\n' \
      "$name" "$resolved" "$(sha256sum "$resolved" | awk '{print $1}')"
  else
    printf 'provenance: tool=%s NOT_FOUND\n' "$name"
  fi
}

record_toolchain() {
  record_tool cargo
  record_tool rustc
  if command -v rustup >/dev/null 2>&1; then
    record_tool rustup
  fi
  printf 'provenance: rustup_home=%s cargo_home=%s\n' \
    "${RUSTUP_HOME:-$HOME/.rustup}" "${CARGO_HOME:-$HOME/.cargo}"
  (cd "$WORK" && cargo --version && rustc --version) || true
  if ((OFFICE == 1)); then
    record_tool node
    record_tool npm
    printf 'provenance: node=%s npm=%s\n' \
      "$(node --version 2>/dev/null || printf unknown)" \
      "$(npm --version 2>/dev/null || printf unknown)"
  fi
}

cd "$WORK"
printf 'verify candidate %s in %s\n' "$SHA" "$WORK"
record_toolchain

run cargo test -p factory-cli --locked
run cargo test -p xtask --locked
if ((SKIP_NATIVE == 0)); then
  run cargo test -p factory-native --lib --locked
fi
if ((OFFICE == 1)); then
  OFFICE_COPY="$SCRATCH/office"
  mkdir -p "$OFFICE_COPY"
  cp -a "$WORK/office/." "$OFFICE_COPY/"
  chmod -R u+w "$OFFICE_COPY"
  printf 'provenance: office_copy=%s host_node_modules_linked=false\n' "$OFFICE_COPY"
  run npm --prefix "$OFFICE_COPY" ci --no-audit --no-fund
  printf 'provenance: package_lock_sha256=%s\n' \
    "$(sha256sum "$OFFICE_COPY/package-lock.json" | awk '{print $1}')"
  node_modules_lock="$OFFICE_COPY/node_modules/.package-lock.json"
  if [[ -f "$node_modules_lock" ]]; then
    printf 'provenance: node_modules_lock_sha256=%s\n' \
      "$(sha256sum "$node_modules_lock" | awk '{print $1}')"
  fi
  printf 'provenance: node_modules_tree_sha256=%s\n' \
    "$(tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
      -cf - -C "$OFFICE_COPY" node_modules | sha256sum | awk '{print $1}')"
  run npm --prefix "$OFFICE_COPY" run typecheck
  run npm --prefix "$OFFICE_COPY" run lint
  run npm --prefix "$OFFICE_COPY" run lint:typed
  run npm --prefix "$OFFICE_COPY" test -- --run
fi
if ((SKIP_NATIVE == 1 || OFFICE == 0)); then
  printf 'self-test candidate PARTIAL (native=%s office=%s)\n' "$((SKIP_NATIVE == 0))" "$OFFICE"
  exit 3
fi
printf 'self-test candidate PASS\n'
