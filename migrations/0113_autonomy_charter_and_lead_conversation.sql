-- Versioned autonomy charters, plan summaries and Lead conversation questions.
--
-- Charter rows are append-only: content is immutable and rows are never
-- deleted. Only the `active` flag may change when a newer revision is
-- activated. Plan summaries are keyed by request and revision; questions
-- carry the structured prompt and answer with explicit asked/answered status.

CREATE TABLE IF NOT EXISTS autonomy_charters (
  charter_id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE RESTRICT,
  revision INTEGER NOT NULL CHECK (revision > 0),
  content_hash TEXT NOT NULL
    CHECK (length(content_hash) = 64 AND content_hash NOT GLOB '*[^0-9a-f]*'),
  content_json TEXT NOT NULL,
  active INTEGER NOT NULL CHECK (active IN (0, 1)),
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  created_at TEXT NOT NULL,
  UNIQUE (project_id, revision)
);

CREATE INDEX IF NOT EXISTS autonomy_charters_project_active_idx
  ON autonomy_charters(project_id, active, revision DESC);

CREATE TRIGGER IF NOT EXISTS autonomy_charters_immutable_update
BEFORE UPDATE ON autonomy_charters
WHEN OLD.charter_id <> NEW.charter_id
  OR OLD.project_id <> NEW.project_id
  OR OLD.revision <> NEW.revision
  OR OLD.content_hash <> NEW.content_hash
  OR OLD.content_json <> NEW.content_json
  OR OLD.created_by <> NEW.created_by
  OR OLD.created_at <> NEW.created_at
BEGIN SELECT RAISE(ABORT, 'autonomy charter content is immutable'); END;

CREATE TRIGGER IF NOT EXISTS autonomy_charters_immutable_delete
BEFORE DELETE ON autonomy_charters
BEGIN SELECT RAISE(ABORT, 'autonomy charters are never deleted'); END;

CREATE TABLE IF NOT EXISTS lead_plan_summaries (
  request_id TEXT NOT NULL REFERENCES lead_requests(id) ON DELETE RESTRICT,
  revision INTEGER NOT NULL CHECK (revision > 0),
  digest TEXT NOT NULL
    CHECK (length(digest) = 64 AND digest NOT GLOB '*[^0-9a-f]*'),
  summary_json TEXT NOT NULL,
  status TEXT NOT NULL CHECK (length(trim(status)) > 0),
  created_at TEXT NOT NULL,
  UNIQUE (request_id, revision)
);

CREATE INDEX IF NOT EXISTS lead_plan_summaries_request_idx
  ON lead_plan_summaries(request_id, revision DESC);

CREATE TABLE IF NOT EXISTS lead_questions (
  question_id TEXT PRIMARY KEY,
  request_id TEXT NOT NULL REFERENCES lead_requests(id) ON DELETE RESTRICT,
  question_json TEXT NOT NULL,
  status TEXT NOT NULL CHECK (length(trim(status)) > 0),
  answer_json TEXT,
  asked_at TEXT NOT NULL,
  answered_at TEXT
);

CREATE INDEX IF NOT EXISTS lead_questions_request_idx
  ON lead_questions(request_id, asked_at, question_id);
CREATE INDEX IF NOT EXISTS lead_questions_status_idx
  ON lead_questions(request_id, status);
