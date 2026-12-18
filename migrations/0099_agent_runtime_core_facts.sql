-- Core-owned routing facts and supervisor event identity used by verdict
-- validation. They are never read from the handoff envelope.

CREATE TABLE IF NOT EXISTS agent_routing_facts (
  campaign_id TEXT PRIMARY KEY REFERENCES campaigns(id) ON DELETE RESTRICT,
  triage_signals_json TEXT NOT NULL,
  routing_snapshot_json TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_supervision_events (
  handoff_id TEXT PRIMARY KEY REFERENCES agent_handoffs(handoff_id) ON DELETE RESTRICT,
  campaign_id TEXT NOT NULL,
  operation_id TEXT NOT NULL,
  supervisor_session_id TEXT NOT NULL,
  trigger TEXT NOT NULL CHECK (length(trim(trigger)) > 0),
  created_at TEXT NOT NULL
);
