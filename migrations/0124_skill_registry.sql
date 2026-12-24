-- SA-4 canonical Skill Registry (migration 0124).
-- Immutable revisions, append-only lifecycle events/uses/pins, versioned
-- validation policy, separate KnowledgeGap/SkillGap and refresh queue.
-- Legacy rows from agentic_skills and skill_packs are migrated into the same
-- canonical revision model with provenance and exact stored content digests.
-- No dual-read table or legacy model remains after this migration.

CREATE TABLE skill_policy_revisions (
  revision INTEGER PRIMARY KEY CHECK (revision > 0),
  schema TEXT NOT NULL,
  content_json TEXT NOT NULL,
  content_sha256 TEXT NOT NULL CHECK (length(content_sha256) = 64),
  created_at TEXT NOT NULL,
  supersedes_revision INTEGER REFERENCES skill_policy_revisions(revision)
);

CREATE TRIGGER skill_policy_revisions_immutable_update
BEFORE UPDATE ON skill_policy_revisions
BEGIN
  SELECT RAISE(ABORT, 'skill_policy_revisions are immutable');
END;

CREATE TRIGGER skill_policy_revisions_immutable_delete
BEFORE DELETE ON skill_policy_revisions
BEGIN
  SELECT RAISE(ABORT, 'skill_policy_revisions are immutable');
END;

INSERT INTO skill_policy_revisions
  (revision, schema, content_json, content_sha256, created_at, supersedes_revision)
VALUES (
  1,
  'factory.skill_policy.v1',
  '{"schema":"factory.skill_policy.v1","revision":1,"bounds":{"maxPurposeChars":4000,"maxSectionEntries":32,"maxEntryChars":1000,"maxSourceRefs":16,"maxContentBytes":65536,"maxFreshnessDays":366},"allowedSections":["purpose","bestPractices","antiPatterns","securityNotes","deprecations","verification"],"allowedLicenses":[],"deniedLicenses":[],"allowedProvenance":["OFFICIAL_DOCUMENTATION","OFFICIAL_CHANGELOG","STANDARD","COMPATIBILITY_DATA","CONTEXT7_CATALOG"],"forbiddenContentMarkers":["<|im_start|>","<|im_end|>","<!-- factory-"],"detectSecrets":true,"createdAt":"2026-12-23T00:00:00Z","contentSha256":"702c5a78548d539f85e80f6439e89d8d3a5149e39dbcf806ac7df2c3ad288dee"}',
  '702c5a78548d539f85e80f6439e89d8d3a5149e39dbcf806ac7df2c3ad288dee',
  '2026-12-23T00:00:00Z',
  NULL
);

CREATE TABLE skill_revisions (
  revision_id TEXT PRIMARY KEY,
  skill_id TEXT NOT NULL,
  project_id TEXT REFERENCES projects(id),
  request_id TEXT REFERENCES intake_requests(id),
  name TEXT NOT NULL,
  description TEXT NOT NULL,
  capability TEXT NOT NULL,
  content TEXT NOT NULL,
  content_sha256 TEXT NOT NULL CHECK (length(content_sha256) = 64),
  sections_json TEXT NOT NULL,
  source_refs_json TEXT NOT NULL,
  provenance TEXT NOT NULL,
  license TEXT NOT NULL,
  compatibility_json TEXT NOT NULL,
  review_after TEXT NOT NULL,
  expires_at TEXT,
  created_at TEXT NOT NULL,
  supersedes_revision_id TEXT REFERENCES skill_revisions(revision_id),
  owner_approved_by TEXT,
  initial_status TEXT NOT NULL CHECK (initial_status IN ('CANDIDATE','ACTIVE','REVOKED','EXPIRED')),
  initial_scope TEXT NOT NULL CHECK (initial_scope IN ('RUN','PROJECT','GLOBAL')),
  source_kind TEXT NOT NULL CHECK (source_kind IN ('PROPOSAL','LEGACY_AGENTIC_SKILL','LEGACY_SKILL_PACK')),
  legacy_id TEXT
);

CREATE INDEX skill_revisions_skill_idx
  ON skill_revisions(skill_id, created_at DESC, revision_id);
CREATE INDEX skill_revisions_project_idx
  ON skill_revisions(project_id, skill_id);
CREATE INDEX skill_revisions_supersedes_idx
  ON skill_revisions(supersedes_revision_id);

CREATE TRIGGER skill_revisions_immutable_update
BEFORE UPDATE ON skill_revisions
BEGIN
  SELECT RAISE(ABORT, 'skill_revisions are immutable');
END;

CREATE TRIGGER skill_revisions_immutable_delete
BEFORE DELETE ON skill_revisions
BEGIN
  SELECT RAISE(ABORT, 'skill_revisions are immutable');
END;

CREATE TABLE skill_revision_events (
  id TEXT PRIMARY KEY,
  revision_id TEXT NOT NULL REFERENCES skill_revisions(revision_id),
  sequence INTEGER NOT NULL CHECK (sequence > 0),
  event_type TEXT NOT NULL CHECK (event_type IN (
    'CREATED','LICENSE_REVIEWED','ACTIVATED','PROMOTED','REVIEWED','REVOKED','EXPIRED'
  )),
  status TEXT NOT NULL CHECK (status IN ('CANDIDATE','ACTIVE','REVOKED','EXPIRED')),
  scope TEXT NOT NULL CHECK (scope IN ('RUN','PROJECT','GLOBAL')),
  actor TEXT NOT NULL,
  reason TEXT NOT NULL DEFAULT '',
  review_after TEXT,
  last_reviewed_at TEXT,
  license_reviewed_at TEXT,
  license_reviewed_by TEXT,
  reviewed_license TEXT,
  owner_approved_by TEXT,
  created_at TEXT NOT NULL,
  UNIQUE (revision_id, sequence)
);

CREATE INDEX skill_revision_events_revision_idx
  ON skill_revision_events(revision_id, sequence);

CREATE TRIGGER skill_revision_events_append_only_update
BEFORE UPDATE ON skill_revision_events
BEGIN
  SELECT RAISE(ABORT, 'skill_revision_events are append-only');
END;

CREATE TRIGGER skill_revision_events_append_only_delete
BEFORE DELETE ON skill_revision_events
BEGIN
  SELECT RAISE(ABORT, 'skill_revision_events are append-only');
END;

CREATE TABLE skill_uses (
  id TEXT PRIMARY KEY,
  revision_id TEXT NOT NULL REFERENCES skill_revisions(revision_id),
  content_sha256 TEXT NOT NULL CHECK (length(content_sha256) = 64),
  project_id TEXT NOT NULL REFERENCES projects(id),
  request_id TEXT NOT NULL REFERENCES intake_requests(id),
  session_id TEXT,
  role TEXT NOT NULL,
  outcome TEXT NOT NULL CHECK (outcome IN ('SUCCESS','FAILURE')),
  verified INTEGER NOT NULL CHECK (verified IN (0,1)),
  evidence TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE INDEX skill_uses_revision_idx
  ON skill_uses(revision_id, created_at DESC);
CREATE INDEX skill_uses_request_idx
  ON skill_uses(request_id, created_at DESC);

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

CREATE TABLE skill_session_pins (
  session_id TEXT NOT NULL,
  revision_id TEXT NOT NULL REFERENCES skill_revisions(revision_id),
  content_sha256 TEXT NOT NULL CHECK (length(content_sha256) = 64),
  skill_id TEXT NOT NULL,
  project_id TEXT NOT NULL REFERENCES projects(id),
  request_id TEXT REFERENCES intake_requests(id),
  role TEXT NOT NULL,
  pinned_at TEXT NOT NULL,
  PRIMARY KEY (session_id, revision_id)
);

CREATE INDEX skill_session_pins_request_idx
  ON skill_session_pins(request_id, role);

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

CREATE TABLE skill_gaps (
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
  created_at TEXT NOT NULL
);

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

CREATE TABLE knowledge_gaps (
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
  created_at TEXT NOT NULL
);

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

CREATE TABLE skill_refresh_requests (
  id TEXT PRIMARY KEY,
  target TEXT NOT NULL,
  project_id TEXT REFERENCES projects(id),
  supersedes_revision_id TEXT REFERENCES skill_revisions(revision_id),
  reason TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'QUEUED' CHECK (status = 'QUEUED'),
  created_at TEXT NOT NULL
);

CREATE INDEX skill_refresh_requests_target_idx
  ON skill_refresh_requests(target, created_at DESC);

CREATE TRIGGER skill_refresh_requests_append_only_update
BEFORE UPDATE ON skill_refresh_requests
BEGIN
  SELECT RAISE(ABORT, 'skill_refresh_requests are append-only');
END;

CREATE TRIGGER skill_refresh_requests_append_only_delete
BEFORE DELETE ON skill_refresh_requests
BEGIN
  SELECT RAISE(ABORT, 'skill_refresh_requests are append-only');
END;

-- Migrate legacy temporary/promoted skills as initial immutable revisions.
INSERT INTO skill_revisions (
  revision_id, skill_id, project_id, request_id, name, description, capability,
  content, content_sha256, sections_json, source_refs_json, provenance, license,
  compatibility_json, review_after, expires_at, created_at,
  supersedes_revision_id, owner_approved_by, initial_status, initial_scope,
  source_kind, legacy_id
)
SELECT
  'agentic-skill:' || id,
  name,
  project_id,
  request_id,
  COALESCE(json_extract(manifest_json, '$.name'), name),
  'Migrated legacy agentic_skills record ' || id || ' with preserved provenance and digest.',
  name,
  manifest_json,
  manifest_sha256,
  json_object(
    'purpose', COALESCE(json_extract(manifest_json, '$.instructions'), ''),
    'bestPractices', json('[]'),
    'antiPatterns', json('[]'),
    'securityNotes', json('[]'),
    'deprecations', json('[]'),
    'verification', json('[]')
  ),
  CASE
    WHEN json_valid(manifest_json)
      AND json_extract(manifest_json, '$.sourceUrl') IS NOT NULL
      AND json_extract(manifest_json, '$.packSha256') IS NOT NULL
    THEN json_array(json_object(
      'sourceRef', json_extract(manifest_json, '$.sourceUrl'),
      'sha256', json_extract(manifest_json, '$.packSha256')
    ))
    ELSE json('[]')
  END,
  provenance,
  license,
  json_object(
    'languages', CASE
      WHEN json_valid(compatibility_json) AND json_type(compatibility_json) = 'array'
      THEN json(compatibility_json)
      ELSE json('[]')
    END,
    'frameworks', json('[]'),
    'versions', json('[]')
  ),
  COALESCE(NULLIF(next_review_at, ''), NULLIF(expires_at, ''), created_at),
  expires_at,
  created_at,
  NULL,
  owner_approved_by,
  CASE status
    WHEN 'REVOKED' THEN 'REVOKED'
    WHEN 'EXPIRED' THEN 'EXPIRED'
    WHEN 'CANDIDATE' THEN 'CANDIDATE'
    ELSE 'ACTIVE'
  END,
  scope,
  'LEGACY_AGENTIC_SKILL',
  id
FROM agentic_skills;

INSERT INTO skill_revision_events (
  id, revision_id, sequence, event_type, status, scope, actor, reason,
  review_after, last_reviewed_at, license_reviewed_at, license_reviewed_by,
  reviewed_license, owner_approved_by, created_at
)
SELECT
  'migration-0124:agentic-skill:' || id,
  'agentic-skill:' || id,
  1,
  'CREATED',
  CASE status
    WHEN 'REVOKED' THEN 'REVOKED'
    WHEN 'EXPIRED' THEN 'EXPIRED'
    WHEN 'CANDIDATE' THEN 'CANDIDATE'
    ELSE 'ACTIVE'
  END,
  scope,
  'migration:0124',
  'migrated from agentic_skills:' || id,
  COALESCE(NULLIF(next_review_at, ''), NULLIF(expires_at, ''), created_at),
  last_reviewed_at,
  license_reviewed_at,
  CASE WHEN license_reviewed_at IS NOT NULL THEN 'migration:0124' ELSE NULL END,
  CASE WHEN license_reviewed_at IS NOT NULL THEN license ELSE NULL END,
  owner_approved_by,
  created_at
FROM agentic_skills;

INSERT INTO skill_uses (
  id, revision_id, content_sha256, project_id, request_id, session_id, role,
  outcome, verified, evidence, created_at
)
SELECT
  'agentic-use:' || u.id,
  'agentic-skill:' || u.skill_id,
  r.content_sha256,
  s.project_id,
  u.request_id,
  NULL,
  COALESCE((
    SELECT MIN(a.role) FROM agentic_skill_adoptions a
    WHERE a.request_id = u.request_id AND a.skill_id = u.skill_id
  ), 'legacy'),
  u.outcome,
  0,
  u.evidence,
  u.created_at
FROM agentic_skill_uses u
JOIN agentic_skills s ON s.id = u.skill_id
JOIN skill_revisions r ON r.revision_id = 'agentic-skill:' || s.id;

INSERT INTO skill_session_pins (
  session_id, revision_id, content_sha256, skill_id, project_id, request_id,
  role, pinned_at
)
SELECT
  'legacy-adoption:' || a.request_id || ':' || a.role || ':' || a.skill_id,
  'agentic-skill:' || a.skill_id,
  r.content_sha256,
  r.skill_id,
  s.project_id,
  a.request_id,
  a.role,
  a.adopted_at
FROM agentic_skill_adoptions a
JOIN agentic_skills s ON s.id = a.skill_id
JOIN skill_revisions r ON r.revision_id = 'agentic-skill:' || s.id;

-- Migrate planning skill_packs into the same canonical revision model.
-- Curated packs carry no Owner GLOBAL approval, so they enter as RUN-scope
-- revisions (least authority); source-only or unreviewed rows remain
-- CANDIDATE/blocked until an explicit review.
INSERT INTO skill_revisions (
  revision_id, skill_id, project_id, request_id, name, description, capability,
  content, content_sha256, sections_json, source_refs_json, provenance, license,
  compatibility_json, review_after, expires_at, created_at,
  supersedes_revision_id, owner_approved_by, initial_status, initial_scope,
  source_kind, legacy_id
)
SELECT
  'skill-pack:' || p.id,
  p.technology,
  NULL,
  NULL,
  CASE WHEN p.version <> '' THEN p.technology || ' ' || p.version ELSE p.technology END,
  'Migrated legacy skill_packs record ' || p.id || ' with preserved provenance and digest.',
  p.technology,
  p.content_json,
  p.content_sha256,
  json_object(
    'purpose', 'Migrated curated technology skill pack for ' || p.technology || ' ' || p.version,
    'bestPractices', json(COALESCE(json_extract(p.content_json, '$.bestPractices'), '[]')),
    'antiPatterns', json(COALESCE(json_extract(p.content_json, '$.antiPatterns'), '[]')),
    'securityNotes', json(COALESCE(json_extract(p.content_json, '$.securityNotes'), '[]')),
    'deprecations', json(COALESCE(json_extract(p.content_json, '$.deprecations'), '[]')),
    'verification', json(COALESCE(json_extract(p.content_json, '$.commands'), '[]'))
  ),
  CASE
    WHEN json_valid(p.source_urls_json) AND json_array_length(p.source_urls_json) > 0
    THEN (
      SELECT json_group_array(json_object(
        'sourceRef', value,
        'sha256', p.content_sha256
      ))
      FROM json_each(p.source_urls_json)
    )
    ELSE json('[]')
  END,
  p.provenance,
  p.license,
  json_object(
    'languages', json_array(lower(p.technology)),
    'frameworks', json('[]'),
    'versions', CASE WHEN p.version <> '' THEN json_array(p.version) ELSE json('[]') END
  ),
  CASE
    WHEN p.content_reviewed_at <> '' AND p.review_after <> '' THEN p.review_after
    ELSE p.source_checked_at
  END,
  NULL,
  p.created_at,
  NULL,
  NULL,
  CASE WHEN p.content_reviewed_at <> '' THEN 'ACTIVE' ELSE 'CANDIDATE' END,
  'RUN',
  'LEGACY_SKILL_PACK',
  p.id
FROM skill_packs p;

INSERT INTO skill_revision_events (
  id, revision_id, sequence, event_type, status, scope, actor, reason,
  review_after, last_reviewed_at, license_reviewed_at, license_reviewed_by,
  reviewed_license, owner_approved_by, created_at
)
SELECT
  'migration-0124:skill-pack:' || p.id,
  'skill-pack:' || p.id,
  1,
  'CREATED',
  CASE WHEN p.content_reviewed_at <> '' THEN 'ACTIVE' ELSE 'CANDIDATE' END,
  'RUN',
  'migration:0124',
  'migrated from skill_packs:' || p.id,
  CASE
    WHEN p.content_reviewed_at <> '' AND p.review_after <> '' THEN p.review_after
    ELSE p.source_checked_at
  END,
  NULL,
  NULL,
  NULL,
  NULL,
  NULL,
  p.created_at
FROM skill_packs p;

DROP TABLE agentic_skill_adoptions;
DROP TABLE agentic_skill_uses;
DROP TABLE agentic_skills;
DROP TABLE skill_packs;
