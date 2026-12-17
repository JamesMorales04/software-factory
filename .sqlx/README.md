# SQLx offline query metadata

This directory is generated build evidence for SQLx `query!`/`query_as!`/
`query_scalar!` macros. Do not hand-edit `query-*.json` files.

Regenerate and review the diff inside the pinned development image:

```sh
podman compose --profile sqlx -f compose.yaml -f compose.dev.yaml \
  run --rm --no-deps sqlx-metadata bash scripts/ci/sqlx-offline.sh prepare
```

Verify without writing:

```sh
podman compose --profile sqlx -f compose.yaml -f compose.dev.yaml \
  run --rm --no-deps sqlx-metadata
```

The pipeline migrates a disposable SQLite database, re-describes every compiled
query and compares the result with this directory. A schema change or a changed
query string without regenerated metadata fails the gate.

Metadata proves only SQL shape, parameter count and column nullability at build
time. It is not runtime authorization, acceptance evidence or a substitute for
migrations, integration tests or the Quality Gate.

See [SQLx offline metadata](../docs/engineering/sqlx-offline.md).
