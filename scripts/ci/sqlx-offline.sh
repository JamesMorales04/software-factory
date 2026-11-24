#!/usr/bin/env bash
# Canonical SQLx offline-metadata pipeline.
#
# Runs only inside the pinned development image (SQLx CLI 0.8.6 is installed
# there). It never installs host tooling and never touches a real Factory
# database: migrations run against a disposable SQLite file under $TMPDIR.
#
#   bash scripts/ci/sqlx-offline.sh check     # CI gate; fails on drift
#   bash scripts/ci/sqlx-offline.sh prepare   # regenerate .sqlx for review
#
# `check` re-describes every compiled query against a freshly migrated schema
# and compares the result with the committed workspace `.sqlx` directory. A
# schema change without regenerated metadata, or a changed query string without
# regenerated metadata, fails the gate.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
MODE="${1:-check}"

case "$MODE" in
  check | prepare) ;;
  *)
    printf 'usage: %s [check|prepare]\n' "$0" >&2
    exit 2
    ;;
esac

if ! command -v sqlx >/dev/null 2>&1; then
  printf 'BLOCKED: sqlx-cli 0.8.6 is not installed; run this script in the pinned development container\n' >&2
  exit 2
fi

WORKDIR="$(mktemp -d "${TMPDIR:-/tmp}/factory-sqlx-offline.XXXXXX")"
trap 'rm -rf "$WORKDIR"' EXIT

DATABASE_URL="sqlite:$WORKDIR/migrations.sqlite"
export DATABASE_URL

cd "$ROOT"
sqlx database create
sqlx migrate run --source migrations

# The SQLx CLI regenerates metadata under the workspace root `.sqlx` in
# `prepare` mode. In `check` mode it regenerates into the target directory and
# compares that output with the committed `.sqlx` directory. `--all-targets`
# must compile the repository's feature-gated test targets with the same
# `test-support` seam used by the test gate.
if [ "$MODE" = "prepare" ]; then
  cargo sqlx prepare --workspace -- --workspace --all-targets --features factory-native/test-support
else
  cargo sqlx prepare --workspace --check -- --workspace --all-targets --features factory-native/test-support
fi
