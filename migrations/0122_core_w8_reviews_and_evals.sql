-- ADR-0051 W8: Planner plan-consistency review records and deterministic
-- multi-stack fixture evaluation run reports.
--
-- Both records are append-only, digest-bound Core artifacts. A model proposal
-- never grants authority; consistency reviews are advisory findings and
-- evaluation reports measure fixture data only.

CREATE TABLE IF NOT EXISTS plan_consistency_reviews (
  id TEXT PRIMARY KEY,
  request_id TEXT NOT NULL REFERENCES intake_requests(id) ON DELETE RESTRICT,
  plan_revision INTEGER NOT NULL CHECK (plan_revision > 0),
  plan_sha256 TEXT NOT NULL
    CHECK (length(plan_sha256)=64 AND plan_sha256 NOT GLOB '*[^0-9a-f]*'),
  objective_sha256 TEXT NOT NULL
    CHECK (length(objective_sha256)=64 AND objective_sha256 NOT GLOB '*[^0-9a-f]*'),
  summary_digest TEXT
    CHECK (summary_digest IS NULL OR (
      length(summary_digest)=64 AND summary_digest NOT GLOB '*[^0-9a-f]*')),
  status TEXT NOT NULL CHECK (status IN (
    'COMPLETED','MODEL_FAILED','OUTPUT_INVALID','NOT_TESTED')),
  verdict TEXT CHECK (verdict IS NULL OR verdict IN (
    'CONSISTENT','CHANGES_REQUIRED','REJECTED')),
  findings_json TEXT NOT NULL CHECK (json_valid(findings_json)),
  blocking_count INTEGER NOT NULL CHECK (blocking_count >= 0),
  summary TEXT NOT NULL,
  role TEXT NOT NULL CHECK (role = 'planner'),
  route_revision INTEGER NOT NULL CHECK (route_revision > 0),
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  model_request_sha256 TEXT NOT NULL DEFAULT '',
  model_call_id TEXT NOT NULL DEFAULT '',
  input_digest TEXT NOT NULL
    CHECK (length(input_digest)=64 AND input_digest NOT GLOB '*[^0-9a-f]*'),
  content_digest TEXT NOT NULL
    CHECK (length(content_digest)=64 AND content_digest NOT GLOB '*[^0-9a-f]*'),
  created_at TEXT NOT NULL,
  CHECK (
    (status = 'COMPLETED' AND verdict IS NOT NULL)
    OR (status <> 'COMPLETED' AND verdict IS NULL)
  )
);

CREATE INDEX IF NOT EXISTS plan_consistency_reviews_request_idx
  ON plan_consistency_reviews(request_id, created_at DESC, id);

CREATE TRIGGER IF NOT EXISTS plan_consistency_reviews_immutable_update
BEFORE UPDATE ON plan_consistency_reviews
BEGIN SELECT RAISE(ABORT, 'plan consistency review is immutable'); END;

CREATE TRIGGER IF NOT EXISTS plan_consistency_reviews_immutable_delete
BEFORE DELETE ON plan_consistency_reviews
BEGIN SELECT RAISE(ABORT, 'plan consistency reviews are never deleted'); END;

CREATE TABLE IF NOT EXISTS evaluation_fixture_runs (
  id TEXT PRIMARY KEY,
  corpus_sha256 TEXT NOT NULL
    CHECK (length(corpus_sha256)=64 AND corpus_sha256 NOT GLOB '*[^0-9a-f]*'),
  report_json TEXT NOT NULL CHECK (json_valid(report_json)),
  report_sha256 TEXT NOT NULL
    CHECK (length(report_sha256)=64 AND report_sha256 NOT GLOB '*[^0-9a-f]*'),
  fixture_count INTEGER NOT NULL CHECK (fixture_count > 0),
  actor TEXT NOT NULL CHECK (length(trim(actor)) > 0),
  created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS evaluation_fixture_runs_created_idx
  ON evaluation_fixture_runs(created_at DESC, id);

CREATE TRIGGER IF NOT EXISTS evaluation_fixture_runs_immutable_update
BEFORE UPDATE ON evaluation_fixture_runs
BEGIN SELECT RAISE(ABORT, 'evaluation fixture run is immutable'); END;

CREATE TRIGGER IF NOT EXISTS evaluation_fixture_runs_immutable_delete
BEFORE DELETE ON evaluation_fixture_runs
BEGIN SELECT RAISE(ABORT, 'evaluation fixture runs are never deleted'); END;
