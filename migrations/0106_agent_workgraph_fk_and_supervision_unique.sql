-- S2c-1 review repairs. 0105 is already integrated; rebuild its bridge table
-- with exact run/attempt/candidate foreign keys, status/attempt checks and
-- delete protection, and add the supervision handoff uniqueness indexes.

CREATE TABLE agent_campaign_work_units_new (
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
  run_id TEXT REFERENCES runs(id) ON DELETE RESTRICT,
  attempt_id TEXT REFERENCES attempts(id) ON DELETE RESTRICT,
  candidate_id TEXT REFERENCES candidates(id) ON DELETE RESTRICT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  PRIMARY KEY (campaign_id, unit_id),
  UNIQUE (attempt_id),
  CHECK ((run_id IS NULL) = (attempt_id IS NULL)),
  CHECK (
    (status = 'PENDING' AND run_id IS NULL AND attempt_id IS NULL)
    OR (status = 'RUNNING' AND run_id IS NOT NULL AND attempt_id IS NOT NULL)
    OR (status IN ('SUCCEEDED','FAILED') AND attempt_id IS NOT NULL)
    OR (status = 'CANCELLED')
  )
);

INSERT INTO agent_campaign_work_units_new
  (campaign_id,graph_revision,unit_id,sequence,status,spec_revision,spec_sha256,
   unit_spec_json,unit_spec_sha256,paths_json,depends_on_json,run_id,attempt_id,
   candidate_id,created_at,updated_at)
SELECT campaign_id,graph_revision,unit_id,sequence,status,spec_revision,spec_sha256,
       unit_spec_json,unit_spec_sha256,paths_json,depends_on_json,run_id,attempt_id,
       candidate_id,created_at,updated_at
FROM agent_campaign_work_units;

DROP TABLE agent_campaign_work_units;
ALTER TABLE agent_campaign_work_units_new RENAME TO agent_campaign_work_units;

CREATE INDEX agent_campaign_work_units_claim_idx
  ON agent_campaign_work_units(campaign_id, status, sequence);
CREATE INDEX agent_campaign_work_units_attempt_idx
  ON agent_campaign_work_units(attempt_id);
CREATE INDEX agent_campaign_work_units_run_idx
  ON agent_campaign_work_units(run_id);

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

CREATE TRIGGER agent_campaign_work_units_immutable_delete
BEFORE DELETE ON agent_campaign_work_units
BEGIN SELECT RAISE(ABORT, 'agent work units are never deleted'); END;


-- Deduplicate any pre-0104 duplicate handoff binding before enforcing
-- uniqueness. The oldest row keeps the binding; later rows remain readable with
-- a NULL binding instead of being deleted.
DROP TRIGGER IF EXISTS supervision_findings_immutable_update;
DROP TRIGGER IF EXISTS supervision_findings_handoff_immutable;
DROP TRIGGER IF EXISTS intervention_proposals_handoff_immutable;

UPDATE supervision_findings
SET handoff_id=NULL
WHERE handoff_id IS NOT NULL
  AND rowid NOT IN (
    SELECT MIN(rowid) FROM supervision_findings
    WHERE handoff_id IS NOT NULL GROUP BY handoff_id
  );
UPDATE intervention_proposals
SET handoff_id=NULL
WHERE handoff_id IS NOT NULL
  AND rowid NOT IN (
    SELECT MIN(rowid) FROM intervention_proposals
    WHERE handoff_id IS NOT NULL GROUP BY handoff_id
  );

CREATE TRIGGER supervision_findings_immutable_update
BEFORE UPDATE ON supervision_findings
BEGIN SELECT RAISE(ABORT, 'supervision findings are append-only'); END;
CREATE TRIGGER supervision_findings_handoff_immutable
BEFORE UPDATE ON supervision_findings
WHEN OLD.handoff_id IS NOT NEW.handoff_id
BEGIN SELECT RAISE(ABORT, 'supervision finding handoff identity is immutable'); END;
CREATE TRIGGER intervention_proposals_handoff_immutable
BEFORE UPDATE ON intervention_proposals
WHEN OLD.handoff_id IS NOT NEW.handoff_id
BEGIN SELECT RAISE(ABORT, 'intervention proposal handoff identity is immutable'); END;

-- SQLite cannot add a foreign key without rebuilding these tables; enforce the
-- exact handoff reference with triggers instead, including updates of the
-- binding column.
CREATE TRIGGER supervision_findings_handoff_fk_insert
BEFORE INSERT ON supervision_findings
WHEN NEW.handoff_id IS NOT NULL
 AND NOT EXISTS (SELECT 1 FROM agent_handoffs WHERE handoff_id=NEW.handoff_id)
BEGIN SELECT RAISE(ABORT, 'supervision finding references an unknown handoff'); END;
CREATE TRIGGER supervision_findings_handoff_fk_update
BEFORE UPDATE OF handoff_id ON supervision_findings
WHEN NEW.handoff_id IS NOT NULL
 AND NOT EXISTS (SELECT 1 FROM agent_handoffs WHERE handoff_id=NEW.handoff_id)
BEGIN SELECT RAISE(ABORT, 'supervision finding references an unknown handoff'); END;
CREATE TRIGGER intervention_proposals_handoff_fk_insert
BEFORE INSERT ON intervention_proposals
WHEN NEW.handoff_id IS NOT NULL
 AND NOT EXISTS (SELECT 1 FROM agent_handoffs WHERE handoff_id=NEW.handoff_id)
BEGIN SELECT RAISE(ABORT, 'intervention proposal references an unknown handoff'); END;
CREATE TRIGGER intervention_proposals_handoff_fk_update
BEFORE UPDATE OF handoff_id ON intervention_proposals
WHEN NEW.handoff_id IS NOT NULL
 AND NOT EXISTS (SELECT 1 FROM agent_handoffs WHERE handoff_id=NEW.handoff_id)
BEGIN SELECT RAISE(ABORT, 'intervention proposal references an unknown handoff'); END;

-- A durable supervisor event/assessment is bound to one handoff. Existing
-- rows from before 0104 remain readable with a NULL binding; new assessments
-- are unique by handoff.
CREATE UNIQUE INDEX IF NOT EXISTS supervision_findings_handoff_unique
  ON supervision_findings(handoff_id) WHERE handoff_id IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS intervention_proposals_handoff_unique
  ON intervention_proposals(handoff_id) WHERE handoff_id IS NOT NULL;
