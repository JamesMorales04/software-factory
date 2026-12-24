# SQLite migrations

The canonical schema is owned by SQLx versioned migrations in this directory.
Fresh databases apply every file in numeric order; existing databases apply only
pending versions. Applied migration files are checksummed by SQLx and must not be
edited after a database has recorded them.

## Numbering gaps

The file-name prefix is the SQLx migration version. The following versions are
intentionally absent from this tree and must not be reused for unrelated work:

- `0032`
- `0071`
- `0074`
- `0102`
- `0115`–`0122`

The last pre-cutover baseline is **`0114_quality_oracle_enforcement.sql`**. The
agent-execution cutover starts at `0123_agent_execution_topology.sql`; the
skill-registry work lives in `0124`/`0127`, reviewer override thinking in
`0125`, canonical Quality Gate receipts in `0126`, and the convergent
database/planning integrity migration is `0128_db_planning_integrity.sql`.

## Upgrade notes

- `0123` converts the pre-cutover single-supervisor/legacy-reviewer topology to
  the ten canonical roles, policy-only execution profiles (schema version 3),
  reviewer specialization overrides and always-active supervision. It fails
  closed if legacy profile `roles`/`semanticReviewer` content is present
  unconverted; the Core preflight (`execution_profiles::prepare_legacy_profiles`)
  performs that lossless SHA-256 conversion before SQLx runs migrations.
- `0123` and `0128` remap every role-bearing column and role-list JSON column,
  including historical ledgers (`quality_receipts`, `intervention_proposals`,
  `tool_gateway_calls`, `campaign_review_requirements`,
  `agent_tool_catalog_entries` and `environment_plan_reviews`) idempotently.
- `0126` maps legacy `model_call_reservations.role = SEMANTIC_REVIEWER` to
  `AGENT` and retains the original attribution in `legacy_role`; it never
  relabels legacy rows as `LEAD` or `EVALUATION`.
- `0128` adds the execution-profile archive marker and plan-review sequence,
  makes the obsolete issue-intake legacy cap columns nullable (V2 stores NULL),
  removes the orphaned `factory_settings` table, validates reviewer-only Gate
  verdict links, and recreates the idempotent legacy-role remaps/guards.
