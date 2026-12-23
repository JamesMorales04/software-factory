-- W2 project policy/verification taxonomy.
--
-- Clean breaking schema change (legacy compatibility is explicitly not
-- required): project_configs stores open capability tokens, a configurable
-- quality policy object and a configurable license policy object; the closed
-- quality_profile vocabulary is removed. acceptance_oracles binds the frozen
-- quality policy object and open check kind/tag tokens. Rows from the removed
-- closed-taxonomy schema are not converted.

DROP TABLE IF EXISTS project_configs;
CREATE TABLE project_configs (
  project_id TEXT PRIMARY KEY REFERENCES projects(id),
  revision INTEGER NOT NULL CHECK (revision > 0),
  config_hash TEXT NOT NULL,
  repository TEXT NOT NULL,
  base_commit TEXT NOT NULL,
  allowed_paths_json TEXT NOT NULL DEFAULT '[]',
  excluded_paths_json TEXT NOT NULL DEFAULT '[]',
  capabilities_json TEXT NOT NULL DEFAULT '[]',
  quality_policy_json TEXT NOT NULL,
  license_policy_json TEXT NOT NULL,
  forbidden_paths_json TEXT NOT NULL DEFAULT '[]',
  active INTEGER NOT NULL CHECK (active IN (0, 1)),
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS project_configs_hash_idx
  ON project_configs(config_hash);

DROP TABLE IF EXISTS acceptance_oracles;
CREATE TABLE acceptance_oracles (
  oracle_id TEXT PRIMARY KEY,
  schema_version INTEGER NOT NULL CHECK (schema_version = 1),
  action_id TEXT NOT NULL REFERENCES actions(id),
  project_id TEXT NOT NULL REFERENCES projects(id),
  campaign_id TEXT REFERENCES campaigns(id),
  request_id TEXT REFERENCES intake_requests(id),
  base_commit TEXT NOT NULL,
  request_sha256 TEXT NOT NULL,
  quality_policy_json TEXT NOT NULL,
  source TEXT NOT NULL CHECK (source IN ('OWNER', 'INDEPENDENT_MODEL', 'DETERMINISTIC')),
  checks_json TEXT NOT NULL,
  digest TEXT NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE (action_id, base_commit)
);
CREATE INDEX acceptance_oracles_action_idx
  ON acceptance_oracles(action_id, base_commit);
CREATE TRIGGER acceptance_oracles_immutable_update
BEFORE UPDATE ON acceptance_oracles
BEGIN SELECT RAISE(ABORT, 'acceptance oracle is immutable'); END;
CREATE TRIGGER acceptance_oracles_immutable_delete
BEFORE DELETE ON acceptance_oracles
BEGIN SELECT RAISE(ABORT, 'acceptance oracle is immutable'); END;
