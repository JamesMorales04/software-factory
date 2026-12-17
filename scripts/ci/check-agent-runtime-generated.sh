#!/usr/bin/env bash
# Drift gate and generator for the per-role agent-runtime TypeScript surface.
#
# Runs the Rust ts-rs export INSIDE the canonical development container. The
# S2b codegen test writes module-local declarations; this Office-owned wrapper
# prefixes `export` so the generated file is an ES module. Core source is not
# edited. It never invokes Cargo on the host. Exit 2 means NOT_TESTED/BLOCKED;
# it is not a passing gate.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
source_file="$root/native/src/agent_runtime/api.rs"
generated_file="office/src/generated/agentRuntime.ts"
image="${FACTORY_DEV_IMAGE:-localhost/software-factory-dev:local}"
network="${FACTORY_DEV_NETWORK:-software-factory_factory-egress}"
cpus="${FACTORY_CODEGEN_CPUS:-4}"
memory="${FACTORY_CODEGEN_MEMORY:-8g}"

if [[ ! -f "$source_file" ]]; then
  echo "NOT_TESTED: $source_file is not present in this baseline." >&2
  exit 2
fi

if ! grep -q 'derive(.*TS' "$source_file"; then
  echo "BLOCKED: AgentRuntime Rust DTO has no ts-rs derive." >&2
  exit 2
fi

inside_container=0
if [[ -f /run/.containerenv || -f /.dockerenv ]]; then
  inside_container=1
fi

cd "$root"
export TS_RS_EXPORT_DIR="$root/office/src/generated"
if ((inside_container == 1)); then
  cargo test -p factory-native --lib export_agent_runtime_bindings -- --nocapture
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
    bash -c 'cargo test -p factory-native --lib export_agent_runtime_bindings -- --nocapture'
fi

if [[ ! -f "$generated_file" ]]; then
  echo "FAIL: the Rust codegen test did not write $generated_file." >&2
  exit 1
fi

# The Core codegen test emits bare `type X = ...` declarations. This Office
# wrapper makes the file a module without editing the Rust source or writing
# any type by hand.
sed -i 's/^type /export type /' "$generated_file"

if grep -q 'bigint' "$generated_file"; then
  echo "FAIL: generated u64/i64 fields use bigint; use u32 or a safe-integer boundary." >&2
  exit 1
fi
if ! grep -Eq 'export (type|interface) AgentRuntimeStatusDto' "$generated_file"; then
  echo "FAIL: generated file does not export AgentRuntimeStatusDto." >&2
  exit 1
fi
if ! grep -Eq 'export (type|interface) AgentHandoffDetailDto' "$generated_file"; then
  echo "FAIL: generated file does not export AgentHandoffDetailDto." >&2
  exit 1
fi
if ! grep -Eq 'export (type|interface) AgentSupervisionDto' "$generated_file"; then
  echo "FAIL: generated file does not export AgentSupervisionDto." >&2
  exit 1
fi
if ! git diff --exit-code -- "$generated_file"; then
  echo "FAIL: $generated_file is stale; regenerate from the Rust DTO." >&2
  exit 1
fi

echo "PASS: $generated_file matches the Rust-derived bindings."
