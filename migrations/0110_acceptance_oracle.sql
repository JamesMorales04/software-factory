-- Independent acceptance oracle frozen for an exact Action and base commit.
-- The oracle digest binds verifier/reviewer evidence to the exact acceptance
-- and negative checks; rows are append-only and never grant execution, review
-- or merge authority on their own.
CREATE TABLE IF NOT EXISTS acceptance_oracles (
  oracle_id TEXT PRIMARY KEY,
  schema_version INTEGER NOT NULL CHECK (schema_version = 1),
  action_id TEXT NOT NULL REFERENCES actions(id),
  project_id TEXT NOT NULL REFERENCES projects(id),
  campaign_id TEXT REFERENCES campaigns(id),
  request_id TEXT REFERENCES intake_requests(id),
  base_commit TEXT NOT NULL,
  request_sha256 TEXT NOT NULL,
  quality_profile TEXT NOT NULL,
  source TEXT NOT NULL CHECK (source IN ('OWNER', 'INDEPENDENT_MODEL', 'DETERMINISTIC')),
  checks_json TEXT NOT NULL,
  digest TEXT NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE (action_id, base_commit)
);
CREATE INDEX IF NOT EXISTS acceptance_oracles_action_idx
  ON acceptance_oracles(action_id, base_commit);
CREATE TRIGGER IF NOT EXISTS acceptance_oracles_immutable_update
BEFORE UPDATE ON acceptance_oracles
BEGIN SELECT RAISE(ABORT, 'acceptance oracle is immutable'); END;
CREATE TRIGGER IF NOT EXISTS acceptance_oracles_immutable_delete
BEFORE DELETE ON acceptance_oracles
BEGIN SELECT RAISE(ABORT, 'acceptance oracle is immutable'); END;
