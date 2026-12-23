#!/bin/sh
set -eu

case "${FACTORY_PROVIDER_KIND:-}" in
  fixture)
    exec /usr/local/bin/factory-fixture-provider
    ;;
  openai-chat-completions)
    /usr/local/bin/factory-egress-bridge &
    /usr/local/bin/factory-provider-bridge &
    exec /usr/local/bin/opencode serve \
      --hostname 127.0.0.1 \
      --port 18081 \
      --pure
    ;;
  codex-app-server)
    echo "factory-provider: containerized codex-app-server transport is not implemented" >&2
    exit 78
    ;;
  *)
    echo "factory-provider: unsupported FACTORY_PROVIDER_KIND '${FACTORY_PROVIDER_KIND:-}'" >&2
    exit 78
    ;;
esac
