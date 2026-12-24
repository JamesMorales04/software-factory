-- Skill Registry integrity, dedupe keys and refresh-request lifecycle (0127).
--
-- The canonical 0124 tables are repaired in place (no new tables): revision
-- events get deterministic transition/status/actor guards, skill uses bind the
-- validated request project with a unique dedupe key, session pins enforce one
-- revision per skill per session, gaps get a natural dedupe key, and the
-- refresh queue becomes a real QUEUED/CLAIMED/DONE/FAILED state machine.

PRAGMA defer_foreign_keys = ON;

-- ---------------------------------------------------------------------------
-- 1. Backfill legacy licence reviewer identity on append-only revision events.
-- ---------------------------------------------------------------------------
DROP TRIGGER IF EXISTS skill_revision_events_append_only_update;
UPDATE skill_revision_events
SET license_reviewed_by = COALESCE(NULLIF(trim(actor), ''), 'legacy:migration-0124')
WHERE license_reviewed_at IS NOT NULL
  AND (license_reviewed_by IS NULL OR length(trim(license_reviewed_by)) = 0);
CREATE TRIGGER skill_revision_events_append_only_update
BEFORE UPDATE ON skill_revision_events
BEGIN
  SELECT RAISE(ABORT, 'skill_revision_events are append-only');
END;

-- ---------------------------------------------------------------------------
-- 2. Revision event actor, licence-reviewer and lifecycle coherence guards.
-- ---------------------------------------------------------------------------
CREATE TRIGGER skill_revision_events_identity_guard
BEFORE INSERT ON skill_revision_events
WHEN length(trim(NEW.actor)) = 0
  OR (
    NEW.license_reviewed_at IS NOT NULL
    AND (NEW.license_reviewed_by IS NULL OR length(trim(NEW.license_reviewed_by)) = 0)
  )
  OR (NEW.license_reviewed_at IS NULL AND NEW.license_reviewed_by IS NOT NULL)
BEGIN
  SELECT RAISE(ABORT, 'skill revision event has an incoherent actor or licence reviewer');
END;

CREATE TRIGGER skill_revision_events_transition_guard
BEFORE INSERT ON skill_revision_events
WHEN
  NOT EXISTS (SELECT 1 FROM skill_revisions WHERE revision_id = NEW.revision_id)
  OR NEW.sequence <> COALESCE((
       SELECT MAX(sequence) FROM skill_revision_events WHERE revision_id = NEW.revision_id
     ), 0) + 1
  OR (
    NEW.event_type = 'CREATED'
    AND EXISTS (SELECT 1 FROM skill_revision_events WHERE revision_id = NEW.revision_id)
  )
  OR (
    NEW.event_type <> 'CREATED'
    AND NOT EXISTS (SELECT 1 FROM skill_revision_events WHERE revision_id = NEW.revision_id)
  )
  OR (NEW.event_type = 'CREATED' AND NEW.status NOT IN ('CANDIDATE','ACTIVE','REVOKED','EXPIRED'))
  OR (NEW.event_type = 'LICENSE_REVIEWED' AND NEW.status NOT IN ('CANDIDATE','ACTIVE'))
  OR (NEW.event_type IN ('ACTIVATED','PROMOTED','REVIEWED') AND NEW.status <> 'ACTIVE')
  OR (NEW.event_type = 'REVOKED' AND NEW.status <> 'REVOKED')
  OR (NEW.event_type = 'EXPIRED' AND NEW.status <> 'EXPIRED')
  OR (
    NEW.event_type = 'REVOKED'
    AND COALESCE((
      SELECT status FROM skill_revision_events
      WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
    ), (SELECT initial_status FROM skill_revisions WHERE revision_id = NEW.revision_id)) = 'REVOKED'
  )
  OR (
    NEW.event_type <> 'REVOKED'
    AND COALESCE((
      SELECT status FROM skill_revision_events
      WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
    ), (SELECT initial_status FROM skill_revisions WHERE revision_id = NEW.revision_id)) = 'REVOKED'
  )
  OR (
    NEW.event_type = 'EXPIRED'
    AND COALESCE((
      SELECT status FROM skill_revision_events
      WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
    ), (SELECT initial_status FROM skill_revisions WHERE revision_id = NEW.revision_id)) NOT IN ('CANDIDATE','ACTIVE')
  )
  OR (
    NEW.event_type = 'ACTIVATED'
    AND COALESCE((
      SELECT status FROM skill_revision_events
      WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
    ), (SELECT initial_status FROM skill_revisions WHERE revision_id = NEW.revision_id)) <> 'CANDIDATE'
  )
  OR (
    NEW.event_type = 'LICENSE_REVIEWED'
    AND NEW.status <> COALESCE((
      SELECT status FROM skill_revision_events
      WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
    ), (SELECT initial_status FROM skill_revisions WHERE revision_id = NEW.revision_id))
  )
  OR (
    NEW.event_type = 'REVIEWED'
    AND COALESCE((
      SELECT status FROM skill_revision_events
      WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
    ), (SELECT initial_status FROM skill_revisions WHERE revision_id = NEW.revision_id)) <> 'ACTIVE'
  )
  OR (
    NEW.event_type = 'PROMOTED'
    AND (
      COALESCE((
        SELECT status FROM skill_revision_events
        WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
      ), (SELECT initial_status FROM skill_revisions WHERE revision_id = NEW.revision_id)) <> 'ACTIVE'
      OR NOT (
        (
          COALESCE((
            SELECT scope FROM skill_revision_events
            WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
          ), (SELECT initial_scope FROM skill_revisions WHERE revision_id = NEW.revision_id)) = 'RUN'
          AND NEW.scope = 'PROJECT'
        )
        OR (
          COALESCE((
            SELECT scope FROM skill_revision_events
            WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
          ), (SELECT initial_scope FROM skill_revisions WHERE revision_id = NEW.revision_id)) = 'PROJECT'
          AND NEW.scope = 'GLOBAL'
        )
      )
    )
  )
BEGIN
  SELECT RAISE(ABORT, 'skill revision event status/scope transition is incoherent');
END;

-- ---------------------------------------------------------------------------
-- 3. skill_uses: non-null validated project, unique dedupe key and coherence.
-- ---------------------------------------------------------------------------
DROP TRIGGER IF EXISTS skill_uses_append_only_update;
DROP TRIGGER IF EXISTS skill_uses_append_only_delete;
CREATE TABLE skill_uses_new (
  id TEXT PRIMARY KEY,
  revision_id TEXT NOT NULL REFERENCES skill_revisions(revision_id),
  content_sha256 TEXT NOT NULL CHECK (length(content_sha256) = 64),
  project_id TEXT NOT NULL REFERENCES projects(id) CHECK (length(trim(project_id)) > 0),
  request_id TEXT NOT NULL REFERENCES intake_requests(id),
  session_id TEXT,
  role TEXT NOT NULL CHECK (length(trim(role)) > 0),
  outcome TEXT NOT NULL CHECK (outcome IN ('SUCCESS','FAILURE')),
  verified INTEGER NOT NULL CHECK (verified IN (0,1)),
  evidence TEXT NOT NULL CHECK (length(trim(evidence)) > 0),
  dedupe_key TEXT NOT NULL UNIQUE CHECK (length(dedupe_key) > 0),
  created_at TEXT NOT NULL
);
INSERT OR IGNORE INTO skill_uses_new
  (id,revision_id,content_sha256,project_id,request_id,session_id,role,outcome,
   verified,evidence,dedupe_key,created_at)
SELECT
  id,revision_id,content_sha256,project_id,request_id,session_id,role,outcome,
  verified,evidence,
  revision_id || char(31) || request_id || char(31) || COALESCE(session_id,'') || char(31) ||
  role || char(31) || outcome || char(31) || CAST(verified AS TEXT) || char(31) || evidence,
  created_at
FROM skill_uses
ORDER BY rowid ASC;
DROP TABLE skill_uses;
ALTER TABLE skill_uses_new RENAME TO skill_uses;
CREATE INDEX skill_uses_revision_idx
  ON skill_uses(revision_id, created_at DESC);
CREATE INDEX skill_uses_request_idx
  ON skill_uses(request_id, created_at DESC);

CREATE TRIGGER skill_uses_coherence_insert
BEFORE INSERT ON skill_uses
WHEN
  NEW.project_id IS NOT (SELECT project_id FROM intake_requests WHERE id = NEW.request_id)
  OR NEW.content_sha256 IS NOT (
    SELECT content_sha256 FROM skill_revisions WHERE revision_id = NEW.revision_id
  )
  OR (
    COALESCE((
      SELECT scope FROM skill_revision_events
      WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
    ), (SELECT initial_scope FROM skill_revisions WHERE revision_id = NEW.revision_id)) = 'RUN'
    AND (
      NEW.request_id IS NOT (
        SELECT request_id FROM skill_revisions WHERE revision_id = NEW.revision_id
      )
      OR NEW.project_id IS NOT (
        SELECT project_id FROM skill_revisions WHERE revision_id = NEW.revision_id
      )
    )
  )
  OR (
    COALESCE((
      SELECT scope FROM skill_revision_events
      WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
    ), (SELECT initial_scope FROM skill_revisions WHERE revision_id = NEW.revision_id)) = 'PROJECT'
    AND NEW.project_id IS NOT (
      SELECT project_id FROM skill_revisions WHERE revision_id = NEW.revision_id
    )
  )
BEGIN
  SELECT RAISE(ABORT, 'skill use is incoherent with request, project and revision scope');
END;

CREATE TRIGGER skill_uses_append_only_update
BEFORE UPDATE ON skill_uses
BEGIN
  SELECT RAISE(ABORT, 'skill_uses are append-only');
END;

CREATE TRIGGER skill_uses_append_only_delete
BEFORE DELETE ON skill_uses
BEGIN
  SELECT RAISE(ABORT, 'skill_uses are append-only');
END;

-- ---------------------------------------------------------------------------
-- 4. skill_session_pins: one revision per skill per session and validation.
-- ---------------------------------------------------------------------------
DROP TRIGGER IF EXISTS skill_session_pins_immutable_update;
DROP TRIGGER IF EXISTS skill_session_pins_immutable_delete;
DELETE FROM skill_session_pins
WHERE rowid NOT IN (
  SELECT MIN(rowid) FROM skill_session_pins GROUP BY session_id, skill_id
);
CREATE UNIQUE INDEX skill_session_pins_session_skill_unique
  ON skill_session_pins(session_id, skill_id);

CREATE TRIGGER skill_session_pins_identity_guard
BEFORE INSERT ON skill_session_pins
WHEN
  length(trim(NEW.session_id)) = 0
  OR length(NEW.session_id) > 200
  OR NEW.session_id GLOB '*[^ -~]*'
  OR length(trim(NEW.skill_id)) = 0
  OR NEW.content_sha256 IS NOT (
    SELECT content_sha256 FROM skill_revisions WHERE revision_id = NEW.revision_id
  )
  OR NEW.skill_id IS NOT (
    SELECT skill_id FROM skill_revisions WHERE revision_id = NEW.revision_id
  )
  OR (
    NEW.request_id IS NOT NULL
    AND NEW.project_id IS NOT (
      SELECT project_id FROM intake_requests WHERE id = NEW.request_id
    )
  )
  OR (
    COALESCE((
      SELECT scope FROM skill_revision_events
      WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
    ), (SELECT initial_scope FROM skill_revisions WHERE revision_id = NEW.revision_id)) = 'RUN'
    AND (
      NEW.request_id IS NOT (
        SELECT request_id FROM skill_revisions WHERE revision_id = NEW.revision_id
      )
      OR NEW.project_id IS NOT (
        SELECT project_id FROM skill_revisions WHERE revision_id = NEW.revision_id
      )
    )
  )
  OR (
    COALESCE((
      SELECT scope FROM skill_revision_events
      WHERE revision_id = NEW.revision_id ORDER BY sequence DESC LIMIT 1
    ), (SELECT initial_scope FROM skill_revisions WHERE revision_id = NEW.revision_id)) = 'PROJECT'
    AND NEW.project_id IS NOT (
      SELECT project_id FROM skill_revisions WHERE revision_id = NEW.revision_id
    )
  )
BEGIN
  SELECT RAISE(ABORT, 'skill session pin is incoherent with revision, request and project');
END;

CREATE TRIGGER skill_session_pins_immutable_update
BEFORE UPDATE ON skill_session_pins
BEGIN
  SELECT RAISE(ABORT, 'skill_session_pins are immutable');
END;

CREATE TRIGGER skill_session_pins_immutable_delete
BEFORE DELETE ON skill_session_pins
BEGIN
  SELECT RAISE(ABORT, 'skill_session_pins are immutable');
END;

-- ---------------------------------------------------------------------------
-- 5. skill_gaps: natural dedupe key preserved as immutable rows.
-- ---------------------------------------------------------------------------
DROP TRIGGER IF EXISTS skill_gaps_append_only_update;
DROP TRIGGER IF EXISTS skill_gaps_append_only_delete;
CREATE TABLE skill_gaps_new (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  request_id TEXT REFERENCES intake_requests(id),
  work_unit_id TEXT,
  role TEXT NOT NULL,
  capability TEXT NOT NULL,
  library TEXT,
  reason TEXT NOT NULL CHECK (reason IN (
    'NO_ACTIVE_REVISION','STALE','LICENSE_NOT_REVIEWED','REVOKED','EXPIRED',
    'INCOMPATIBLE','SCOPE_MISMATCH','UNLICENSED'
  )),
  candidate_revision_ids_json TEXT NOT NULL,
  pinned_libraries_json TEXT NOT NULL DEFAULT '[]',
  dedupe_key TEXT NOT NULL UNIQUE CHECK (length(dedupe_key) > 0),
  created_at TEXT NOT NULL
);
INSERT OR IGNORE INTO skill_gaps_new
  (id,project_id,request_id,work_unit_id,role,capability,library,reason,
   candidate_revision_ids_json,pinned_libraries_json,dedupe_key,created_at)
SELECT
  id,project_id,request_id,work_unit_id,role,capability,library,reason,
  candidate_revision_ids_json,pinned_libraries_json,
  project_id || char(31) || COALESCE(request_id,'') || char(31) ||
  COALESCE(work_unit_id,'') || char(31) || role || char(31) || capability || char(31) ||
  COALESCE(library,'') || char(31) || reason || char(31) ||
  candidate_revision_ids_json || char(31) || pinned_libraries_json,
  created_at
FROM skill_gaps
ORDER BY rowid ASC;
DROP TABLE skill_gaps;
ALTER TABLE skill_gaps_new RENAME TO skill_gaps;
CREATE INDEX skill_gaps_project_idx ON skill_gaps(project_id, created_at DESC);
CREATE TRIGGER skill_gaps_append_only_update
BEFORE UPDATE ON skill_gaps
BEGIN
  SELECT RAISE(ABORT, 'skill_gaps are append-only');
END;
CREATE TRIGGER skill_gaps_append_only_delete
BEFORE DELETE ON skill_gaps
BEGIN
  SELECT RAISE(ABORT, 'skill_gaps are append-only');
END;

-- ---------------------------------------------------------------------------
-- 6. knowledge_gaps: natural dedupe key preserved as immutable rows.
-- ---------------------------------------------------------------------------
DROP TRIGGER IF EXISTS knowledge_gaps_append_only_update;
DROP TRIGGER IF EXISTS knowledge_gaps_append_only_delete;
CREATE TABLE knowledge_gaps_new (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id),
  request_id TEXT REFERENCES intake_requests(id),
  work_unit_id TEXT,
  role TEXT,
  library TEXT NOT NULL,
  query TEXT NOT NULL,
  reasons_json TEXT NOT NULL,
  manifest_version TEXT,
  evidence_refs_json TEXT NOT NULL,
  dedupe_key TEXT NOT NULL UNIQUE CHECK (length(dedupe_key) > 0),
  created_at TEXT NOT NULL
);
INSERT OR IGNORE INTO knowledge_gaps_new
  (id,project_id,request_id,work_unit_id,role,library,query,reasons_json,
   manifest_version,evidence_refs_json,dedupe_key,created_at)
SELECT
  id,project_id,request_id,work_unit_id,role,library,query,reasons_json,
  manifest_version,evidence_refs_json,
  project_id || char(31) || COALESCE(request_id,'') || char(31) ||
  COALESCE(work_unit_id,'') || char(31) || COALESCE(role,'') || char(31) ||
  library || char(31) || query || char(31) || reasons_json || char(31) ||
  COALESCE(manifest_version,'') || char(31) || evidence_refs_json,
  created_at
FROM knowledge_gaps
ORDER BY rowid ASC;
DROP TABLE knowledge_gaps;
ALTER TABLE knowledge_gaps_new RENAME TO knowledge_gaps;
CREATE INDEX knowledge_gaps_project_idx
  ON knowledge_gaps(project_id, created_at DESC);
CREATE TRIGGER knowledge_gaps_append_only_update
BEFORE UPDATE ON knowledge_gaps
BEGIN
  SELECT RAISE(ABORT, 'knowledge_gaps are append-only');
END;
CREATE TRIGGER knowledge_gaps_append_only_delete
BEFORE DELETE ON knowledge_gaps
BEGIN
  SELECT RAISE(ABORT, 'knowledge_gaps are append-only');
END;

-- ---------------------------------------------------------------------------
-- 7. skill_refresh_requests: real QUEUED -> CLAIMED -> DONE/FAILED lifecycle.
-- ---------------------------------------------------------------------------
DROP TRIGGER IF EXISTS skill_refresh_requests_append_only_update;
DROP TRIGGER IF EXISTS skill_refresh_requests_append_only_delete;
CREATE TABLE skill_refresh_requests_new (
  id TEXT PRIMARY KEY,
  target TEXT NOT NULL CHECK (length(trim(target)) > 0 AND length(target) <= 200),
  project_id TEXT REFERENCES projects(id),
  supersedes_revision_id TEXT REFERENCES skill_revisions(revision_id),
  reason TEXT NOT NULL CHECK (length(trim(reason)) > 0),
  status TEXT NOT NULL DEFAULT 'QUEUED'
    CHECK (status IN ('QUEUED','CLAIMED','DONE','FAILED')),
  claimed_at TEXT,
  completed_at TEXT,
  created_at TEXT NOT NULL,
  CHECK (
    (status = 'QUEUED' AND claimed_at IS NULL AND completed_at IS NULL)
    OR (status = 'CLAIMED' AND claimed_at IS NOT NULL AND completed_at IS NULL)
    OR (status IN ('DONE','FAILED') AND claimed_at IS NOT NULL AND completed_at IS NOT NULL)
  )
);
INSERT INTO skill_refresh_requests_new
  (id,target,project_id,supersedes_revision_id,reason,status,claimed_at,completed_at,created_at)
SELECT
  id,target,project_id,supersedes_revision_id,reason,'QUEUED',NULL,NULL,created_at
FROM skill_refresh_requests
ORDER BY rowid ASC;
DROP TABLE skill_refresh_requests;
ALTER TABLE skill_refresh_requests_new RENAME TO skill_refresh_requests;
CREATE INDEX skill_refresh_requests_target_idx
  ON skill_refresh_requests(target, created_at DESC);
CREATE INDEX skill_refresh_requests_status_idx
  ON skill_refresh_requests(status, created_at ASC, id ASC);

CREATE TRIGGER skill_refresh_requests_transition_guard
BEFORE UPDATE ON skill_refresh_requests
WHEN
  OLD.id IS NOT NEW.id
  OR OLD.target IS NOT NEW.target
  OR OLD.project_id IS NOT NEW.project_id
  OR OLD.supersedes_revision_id IS NOT NEW.supersedes_revision_id
  OR OLD.reason IS NOT NEW.reason
  OR OLD.created_at IS NOT NEW.created_at
  OR NOT (
    (
      OLD.status = 'QUEUED' AND NEW.status = 'CLAIMED'
      AND NEW.claimed_at IS NOT NULL AND NEW.completed_at IS NULL
    )
    OR (
      OLD.status = 'CLAIMED' AND NEW.status IN ('DONE','FAILED')
      AND NEW.claimed_at IS OLD.claimed_at AND NEW.completed_at IS NOT NULL
    )
    OR (
      OLD.status = 'FAILED' AND NEW.status = 'QUEUED'
      AND NEW.claimed_at IS NULL AND NEW.completed_at IS NULL
    )
  )
BEGIN
  SELECT RAISE(ABORT, 'invalid skill refresh request transition');
END;

CREATE TRIGGER skill_refresh_requests_delete_guard
BEFORE DELETE ON skill_refresh_requests
BEGIN
  SELECT RAISE(ABORT, 'skill_refresh_requests are retained as durable history');
END;
