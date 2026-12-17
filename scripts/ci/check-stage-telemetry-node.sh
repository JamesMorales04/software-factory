#!/usr/bin/env bash
# Focused Node checks for the stage-telemetry Office surface.
#
# Requires the container-installed office/node_modules from a prior npm ci.
# It does not run npm ci, Cargo, the ts-rs gate or a browser. 1 CPU / 2 GiB.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
image="${FACTORY_DEV_IMAGE:-localhost/software-factory-dev:local}"
network="${FACTORY_DEV_NETWORK:-software-factory_factory-egress}"

if [[ ! -d "$root/office/node_modules" ]]; then
  echo "BLOCKED: office/node_modules is absent; run npm ci inside Compose." >&2
  exit 2
fi

checks='./node_modules/.bin/biome check src/stageTelemetryValidation.ts src/stageTelemetryValidation.test.ts src/components/office/StageTelemetry.tsx src/components/office/StageTelemetry.test.tsx src/components/office/StageTelemetryPanel.tsx src/components/office/StageTelemetryPanel.test.tsx src/views/CampaignDetail.tsx src/views/CampaignDetail.test.tsx src/i18n/catalog.en.ts src/i18n/catalog.es.ts src/coreApi.ts && npm run typecheck && npm run test -- --run src/stageTelemetryValidation.test.ts src/components/office/StageTelemetry.test.tsx src/components/office/StageTelemetryPanel.test.tsx src/views/CampaignDetail.test.tsx'

if [[ -f /run/.containerenv || -f /.dockerenv ]]; then
  (cd "$root/office" && bash -c "$checks")
  exit 0
fi

if ! podman image exists "$image"; then
  echo "BLOCKED: development image $image is not present." >&2
  exit 2
fi

podman run --rm \
  --network "$network" \
  --cpus 1 --memory 2g \
  --userns=keep-id \
  -v "$root:/workspaces/software-factory:Z" \
  -e HOME=/home/factory \
  -w /workspaces/software-factory/office \
  "$image" \
  bash -c "$checks"
