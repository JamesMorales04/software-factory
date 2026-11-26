-- S2b Core wiring: frozen campaign route/policy revisions, the per-Campaign
-- frozen specification, durable runtime events and the scheduler/liveness
-- policy. Migrations 0100-0102 are reserved for the S3-S5 lanes; this slice
-- starts at 0103 and does not rewrite 0094-0099.

-- The existing facts table is immutable. New columns are added with explicit
-- defaults so historical rows (there are none in production) remain readable;
-- the topology freeze always writes every column explicitly.
ALTER TABLE agent_campaign_facts
  ADD COLUMN project_id TEXT NOT NULL DEFAULT '';
ALTER TABLE agent_campaign_facts
  ADD COLUMN operation_id TEXT NOT NULL DEFAULT '';
ALTER TABLE agent_campaign_facts
  ADD COLUMN route_revisions_json TEXT NOT NULL DEFAULT '{}';
ALTER TABLE agent_campaign_facts
  ADD COLUMN definition_revisions_json TEXT NOT NULL DEFAULT '{}';
ALTER TABLE agent_campaign_facts
  ADD COLUMN runtime_policy_revision INTEGER NOT NULL DEFAULT 0
    CHECK (runtime_policy_revision >= 0);
ALTER TABLE agent_campaign_facts
  ADD COLUMN supervisor_policy_revision INTEGER NOT NULL DEFAULT 0
    CHECK (supervisor_policy_revision >= 0);
ALTER TABLE agent_campaign_facts
  ADD COLUMN prepared_at TEXT;

-- The durable supervisor event identity now keeps the complete bounded event
-- (trigger metrics and evidence) so a restart cannot reconstruct a different
-- event from memory.
ALTER TABLE agent_supervision_events
  ADD COLUMN event_json TEXT NOT NULL DEFAULT '{}';

-- Project-configured protected paths are merged with a Core baseline when the
-- Campaign facts are frozen. Existing rows default to an empty list.
ALTER TABLE project_configs
  ADD COLUMN forbidden_paths_json TEXT NOT NULL DEFAULT '[]';

-- One exact frozen specification revision per Campaign. It is Core-owned and
-- immutable; the frozen WorkGraph remains in agent_frozen_work_graphs.
CREATE TABLE IF NOT EXISTS agent_campaign_specs (
  campaign_id TEXT NOT NULL REFERENCES campaigns(id) ON DELETE RESTRICT,
  revision INTEGER NOT NULL CHECK (revision > 0),
  graph_revision INTEGER NOT NULL CHECK (graph_revision > 0),
  spec_json TEXT NOT NULL,
  spec_sha256 TEXT NOT NULL
    CHECK (length(spec_sha256) = 64 AND spec_sha256 NOT GLOB '*[^0-9a-f]*'),
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  created_at TEXT NOT NULL,
  PRIMARY KEY (campaign_id, revision)
);

CREATE TRIGGER agent_campaign_specs_immutable_update
BEFORE UPDATE ON agent_campaign_specs
BEGIN SELECT RAISE(ABORT, 'frozen Campaign specifications are immutable'); END;
CREATE TRIGGER agent_campaign_specs_immutable_delete
BEFORE DELETE ON agent_campaign_specs
BEGIN SELECT RAISE(ABORT, 'frozen Campaign specifications are never deleted'); END;

-- Durable runtime events: facts freeze, dispatch, failure, cancellation,
-- reconciliation and supervision triggers. Telemetry only; never authority.
CREATE TABLE IF NOT EXISTS agent_runtime_events (
  event_id TEXT PRIMARY KEY,
  campaign_id TEXT NOT NULL REFERENCES campaigns(id) ON DELETE RESTRICT,
  operation_id TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (length(trim(kind)) > 0),
  detail_json TEXT NOT NULL,
  actor TEXT NOT NULL CHECK (length(trim(actor)) > 0),
  created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS agent_runtime_events_campaign_idx
  ON agent_runtime_events(campaign_id, created_at DESC);

CREATE TRIGGER agent_runtime_events_immutable_update
BEFORE UPDATE ON agent_runtime_events
BEGIN SELECT RAISE(ABORT, 'agent runtime events are append-only'); END;
CREATE TRIGGER agent_runtime_events_immutable_delete
BEFORE DELETE ON agent_runtime_events
BEGIN SELECT RAISE(ABORT, 'agent runtime events are append-only'); END;

-- Current Campaign preparation stage. This is a projection of durable facts,
-- handoffs and frozen artifacts; it is not an authority source.
CREATE TABLE IF NOT EXISTS agent_campaign_runtime_state (
  campaign_id TEXT PRIMARY KEY REFERENCES campaigns(id) ON DELETE RESTRICT,
  project_id TEXT NOT NULL,
  operation_id TEXT NOT NULL,
  stage TEXT NOT NULL
    CHECK (stage IN (
      'INTAKE', 'TRIAGE', 'PLANNING', 'SPECIFICATION', 'IMPLEMENTATION',
      'REVIEW', 'SUPERVISION', 'DELIVERY', 'TERMINAL'
    )),
  paused INTEGER NOT NULL DEFAULT 0 CHECK (paused IN (0, 1)),
  pause_reason TEXT NOT NULL DEFAULT '',
  hard_stop INTEGER NOT NULL DEFAULT 0 CHECK (hard_stop IN (0, 1)),
  updated_at TEXT NOT NULL
);

-- Scheduler/liveness policy consumed by the S2b dispatcher. Every value is
-- persisted with its source; there is no silent code default. This is a
-- resource/technical policy, not a productivity cap.
CREATE TABLE IF NOT EXISTS agent_scheduler_policy_revisions (
  revision INTEGER PRIMARY KEY CHECK (revision > 0),
  source TEXT NOT NULL CHECK (source IN ('SEEDED_DEFAULT', 'DEFAULT', 'EXPLICIT')),
  schema_version INTEGER NOT NULL CHECK (schema_version = 1),
  max_open_handoffs INTEGER NOT NULL CHECK (max_open_handoffs > 0),
  max_handoff_depth INTEGER NOT NULL CHECK (max_handoff_depth > 0),
  max_handoff_bytes INTEGER NOT NULL CHECK (max_handoff_bytes > 0),
  handoff_ttl_seconds INTEGER NOT NULL CHECK (handoff_ttl_seconds > 0),
  lease_ttl_seconds INTEGER NOT NULL CHECK (lease_ttl_seconds > 0),
  lease_renewal_grace_seconds INTEGER NOT NULL CHECK (lease_renewal_grace_seconds >= 0),
  session_idle_timeout_seconds INTEGER NOT NULL CHECK (session_idle_timeout_seconds > 0),
  streaming_model_guard_seconds INTEGER NOT NULL CHECK (streaming_model_guard_seconds > 0),
  non_streaming_model_guard TEXT NOT NULL
    CHECK (non_streaming_model_guard IN ('TRANSPORT_ALIVE', 'EXPLICIT_CANCEL')),
  cancel_grace_seconds INTEGER NOT NULL CHECK (cancel_grace_seconds >= 0),
  source_manifest_json TEXT NOT NULL,
  actor TEXT NOT NULL CHECK (length(trim(actor)) > 0),
  reason TEXT NOT NULL CHECK (length(trim(reason)) > 0),
  created_at TEXT NOT NULL
);

INSERT INTO agent_scheduler_policy_revisions
  (revision,source,schema_version,max_open_handoffs,max_handoff_depth,
   max_handoff_bytes,handoff_ttl_seconds,lease_ttl_seconds,lease_renewal_grace_seconds,
   session_idle_timeout_seconds,streaming_model_guard_seconds,
   non_streaming_model_guard,cancel_grace_seconds,source_manifest_json,
   actor,reason,created_at)
VALUES
  (1,'SEEDED_DEFAULT',1,32,8,262144,900,900,60,300,300,'TRANSPORT_ALIVE',10,
   json('{
     "maxOpenHandoffs":"SEEDED_DEFAULT",
     "maxHandoffDepth":"SEEDED_DEFAULT",
     "maxHandoffBytes":"SEEDED_DEFAULT",
     "handoffTtlSeconds":"SEEDED_DEFAULT",
     "leaseTtlSeconds":"SEEDED_DEFAULT",
     "leaseRenewalGraceSeconds":"SEEDED_DEFAULT",
     "sessionIdleTimeoutSeconds":"SEEDED_DEFAULT",
     "streamingModelGuardSeconds":"SEEDED_DEFAULT",
     "nonStreamingModelGuard":"SEEDED_DEFAULT",
     "cancelGraceSeconds":"SEEDED_DEFAULT"
   }'),
   'core-migration','ADR-0049 initial technical scheduler bounds',
   strftime('%Y-%m-%dT%H:%M:%fZ','now'));

CREATE INDEX IF NOT EXISTS agent_campaign_specs_graph_idx
  ON agent_campaign_specs(campaign_id, graph_revision);

-- Policy revisions and supervisor events are immutable durable records.
CREATE TRIGGER IF NOT EXISTS agent_scheduler_policy_revisions_immutable_update
BEFORE UPDATE ON agent_scheduler_policy_revisions
BEGIN SELECT RAISE(ABORT, 'agent scheduler policy revisions are immutable'); END;
CREATE TRIGGER IF NOT EXISTS agent_scheduler_policy_revisions_immutable_delete
BEFORE DELETE ON agent_scheduler_policy_revisions
BEGIN SELECT RAISE(ABORT, 'agent scheduler policy revisions are never deleted'); END;

CREATE TRIGGER IF NOT EXISTS agent_supervision_events_immutable_update
BEFORE UPDATE ON agent_supervision_events
BEGIN SELECT RAISE(ABORT, 'agent supervision events are append-only'); END;
CREATE TRIGGER IF NOT EXISTS agent_supervision_events_immutable_delete
BEFORE DELETE ON agent_supervision_events
BEGIN SELECT RAISE(ABORT, 'agent supervision events are append-only'); END;
