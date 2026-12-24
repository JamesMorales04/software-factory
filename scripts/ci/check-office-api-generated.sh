#!/usr/bin/env bash
# Drift gate for the generated Office API wire-DTO surface.
#
# Runs the Rust ts-rs export INSIDE the canonical development container. The
# source contract lives in native/src/office_api.rs; Office imports the
# generated declarations through office/src/generated/officeApi.ts. Exit 2
# means NOT_TESTED/BLOCKED; it is not a passing gate.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
source_file="$root/native/src/office_api.rs"
generated_file="office/src/generated/officeApi.ts"
image="${FACTORY_DEV_IMAGE:-localhost/software-factory-dev:local}"
network="${FACTORY_DEV_NETWORK:-software-factory_factory-egress}"
cpus="${FACTORY_CODEGEN_CPUS:-4}"
memory="${FACTORY_CODEGEN_MEMORY:-8g}"

if [[ ! -f "$source_file" ]]; then
  echo "NOT_TESTED: $source_file is not present in this baseline." >&2
  exit 2
fi

if ! grep -q 'derive(.*TS' "$source_file"; then
  echo "BLOCKED: Office API Rust DTO has no ts-rs derive." >&2
  exit 2
fi

inside_container=0
if [[ -f /run/.containerenv || -f /.dockerenv ]]; then
  inside_container=1
fi

cd "$root"
export TS_RS_EXPORT_DIR="$root/office/src/generated"
if ((inside_container == 1)); then
  cargo test -p factory-native --lib export_office_api_bindings -- --nocapture
else
  if ! podman image exists "$image"; then
    echo "BLOCKED: development image $image is not present." >&2
    exit 2
  fi
  podman run --rm \
    --network "$network" \
    --cpus "$cpus" --memory "$memory" \
    --userns=keep-id \
    -v "$root:/workspaces/software-factory:Z" \
    -e HOME=/home/factory \
    -e CARGO_TARGET_DIR=/workspaces/software-factory/target \
    -e TS_RS_EXPORT_DIR=/workspaces/software-factory/office/src/generated \
    -w /workspaces/software-factory \
    "$image" \
    bash -c 'cargo test -p factory-native --lib export_office_api_bindings -- --nocapture'
fi

if [[ ! -f "$generated_file" ]]; then
  echo "FAIL: the Rust codegen test did not write $generated_file." >&2
  exit 1
fi

if grep -q 'bigint' "$generated_file"; then
  echo "FAIL: generated Office API fields use bigint; keep wire integers number-safe." >&2
  exit 1
fi
if ! grep -Eq 'export type Project = ' "$generated_file"; then
  echo "FAIL: generated file does not export Project." >&2
  exit 1
fi
if ! grep -Eq 'export type ToolGatewayStatus = ' "$generated_file"; then
  echo "FAIL: generated file does not export ToolGatewayStatus." >&2
  exit 1
fi
if ! git diff --exit-code -- "$generated_file"; then
  echo "FAIL: $generated_file is stale; regenerate from native/src/office_api.rs." >&2
  exit 1
fi

echo "PASS: $generated_file matches the Rust-derived bindings."
