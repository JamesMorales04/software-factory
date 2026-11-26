-- S2c-1: bridge the frozen per-role WorkGraph/spec into the existing Worker
-- execution path. Each bridge row owns one exact frozen unit and, once ready,
-- one Run/Attempt/attempt_specs row the existing Worker claims.
--
-- 0103/0104 are not rewritten.

CREATE TABLE agent_campaign_work_units (
  campaign_id TEXT NOT NULL REFERENCES campaigns(id) ON DELETE RESTRICT,
  graph_revision INTEGER NOT NULL CHECK (graph_revision > 0),
  unit_id TEXT NOT NULL CHECK (length(trim(unit_id)) > 0),
  sequence INTEGER NOT NULL CHECK (sequence >= 0),
  status TEXT NOT NULL
    CHECK (status IN ('PENDING','RUNNING','SUCCEEDED','FAILED','CANCELLED')),
  spec_revision INTEGER CHECK (spec_revision IS NULL OR spec_revision > 0),
  spec_sha256 TEXT NOT NULL
    CHECK (length(spec_sha256) = 64 AND spec_sha256 NOT GLOB '*[^0-9a-f]*'),
  unit_spec_json TEXT NOT NULL,
  unit_spec_sha256 TEXT NOT NULL
    CHECK (length(unit_spec_sha256) = 64 AND unit_spec_sha256 NOT GLOB '*[^0-9a-f]*'),
  paths_json TEXT NOT NULL,
  depends_on_json TEXT NOT NULL,
  run_id TEXT,
  attempt_id TEXT,
  candidate_id TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  PRIMARY KEY (campaign_id, unit_id),
  UNIQUE (attempt_id)
);

CREATE INDEX agent_campaign_work_units_claim_idx
  ON agent_campaign_work_units(campaign_id, status, sequence);
CREATE INDEX agent_campaign_work_units_attempt_idx
  ON agent_campaign_work_units(attempt_id);

CREATE TRIGGER agent_campaign_work_units_identity_immutable
BEFORE UPDATE ON agent_campaign_work_units
WHEN OLD.campaign_id <> NEW.campaign_id
  OR OLD.unit_id <> NEW.unit_id
  OR OLD.graph_revision <> NEW.graph_revision
  OR OLD.spec_revision IS NOT NEW.spec_revision
  OR OLD.spec_sha256 <> NEW.spec_sha256
  OR OLD.unit_spec_json <> NEW.unit_spec_json
  OR OLD.unit_spec_sha256 <> NEW.unit_spec_sha256
  OR OLD.paths_json <> NEW.paths_json
  OR OLD.depends_on_json <> NEW.depends_on_json
  OR OLD.created_at <> NEW.created_at
BEGIN SELECT RAISE(ABORT, 'agent work unit identity is immutable'); END;
