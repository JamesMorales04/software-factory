-- S2 per-role runtime foundation: durable handoff ledger, role identity and
-- sessions, write leases, typed verdicts, supervisor findings/proposals and
-- per-role usage.
--
-- This migration is internal-only. It changes no Office surface and does not
-- retire the current three-role execution path. S1 wrote no handoff row: the
-- previous `agent_handoffs` table was a prepared, unused contract (only a test
-- inserted into it). It is recreated here with the complete lifecycle state set
-- and the five-field replay key. No product data is discarded.

DROP TABLE IF EXISTS agent_handoffs;

CREATE TABLE agent_handoffs (
  handoff_id TEXT PRIMARY KEY,
  schema TEXT NOT NULL CHECK (schema = 'factory.handoff.v1'),
  campaign_id TEXT NOT NULL CHECK (length(trim(campaign_id)) BETWEEN 1 AND 256),
  operation_id TEXT NOT NULL CHECK (length(trim(operation_id)) BETWEEN 1 AND 256),
  parent_handoff_id TEXT REFERENCES agent_handoffs(handoff_id) ON DELETE RESTRICT,
  correlation_id TEXT NOT NULL CHECK (length(trim(correlation_id)) BETWEEN 1 AND 256),
  idempotency_key TEXT NOT NULL CHECK (length(trim(idempotency_key)) BETWEEN 1 AND 256),
  request_digest TEXT NOT NULL
    CHECK (length(request_digest) = 64 AND request_digest NOT GLOB '*[^0-9a-f]*'),
  from_role TEXT NOT NULL REFERENCES agent_role_definitions(role),
  from_session_id TEXT NOT NULL CHECK (length(trim(from_session_id)) > 0),
  from_principal_id TEXT NOT NULL CHECK (length(trim(from_principal_id)) > 0),
  to_role TEXT NOT NULL REFERENCES agent_role_definitions(role),
  to_session_id TEXT,
  task TEXT NOT NULL
    CHECK (task IN (
      'route', 'triage', 'plan', 'specify', 'explore', 'research',
      'implement', 'repair', 'review', 'supervise'
    )),
  expected_schema TEXT NOT NULL CHECK (length(trim(expected_schema)) > 0),
  risk TEXT NOT NULL CHECK (risk IN ('R0', 'R1', 'R2', 'R3')),
  assurance TEXT NOT NULL
    CHECK (assurance IN ('NONE', 'STANDARD', 'ELEVATED', 'CRITICAL')),
  lease_id TEXT,
  state TEXT NOT NULL
    CHECK (state IN (
      'CREATED', 'VALIDATED', 'DISPATCHED', 'ACCEPTED', 'RUNNING',
      'COMPLETED', 'FAILED', 'REJECTED', 'CANCELLED', 'EXPIRED'
    )),
  envelope_json TEXT NOT NULL,
  revision INTEGER NOT NULL CHECK (revision > 0),
  expires_at TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE (campaign_id, from_role, to_role, task, idempotency_key)
);

CREATE INDEX agent_handoffs_campaign_state_idx
  ON agent_handoffs(campaign_id, state, created_at DESC);
CREATE INDEX agent_handoffs_parent_idx
  ON agent_handoffs(parent_handoff_id);
CREATE INDEX agent_handoffs_expiry_idx
  ON agent_handoffs(state, expires_at);

CREATE TABLE handoff_receipts (
  receipt_id TEXT PRIMARY KEY,
  handoff_id TEXT NOT NULL REFERENCES agent_handoffs(handoff_id) ON DELETE RESTRICT,
  sequence INTEGER NOT NULL CHECK (sequence > 0),
  state TEXT NOT NULL
    CHECK (state IN (
      'CREATED', 'VALIDATED', 'DISPATCHED', 'ACCEPTED', 'RUNNING',
      'COMPLETED', 'FAILED', 'REJECTED', 'CANCELLED', 'EXPIRED'
    )),
  replayed INTEGER NOT NULL DEFAULT 0 CHECK (replayed IN (0, 1)),
  core_actor TEXT NOT NULL CHECK (length(trim(core_actor)) > 0),
  detail TEXT NOT NULL CHECK (length(detail) <= 1024),
  created_at TEXT NOT NULL,
  UNIQUE (handoff_id, sequence)
);

CREATE INDEX handoff_receipts_handoff_idx
  ON handoff_receipts(handoff_id, sequence);

CREATE TRIGGER handoff_receipts_immutable_update
BEFORE UPDATE ON handoff_receipts
BEGIN SELECT RAISE(ABORT, 'handoff receipts are append-only'); END;
CREATE TRIGGER handoff_receipts_immutable_delete
BEFORE DELETE ON handoff_receipts
BEGIN SELECT RAISE(ABORT, 'handoff receipts are append-only'); END;

CREATE TABLE agent_principals (
  identity_id TEXT NOT NULL CHECK (length(trim(identity_id)) > 0),
  role TEXT NOT NULL REFERENCES agent_role_definitions(role),
  principal_id TEXT NOT NULL UNIQUE CHECK (length(trim(principal_id)) > 0),
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  created_at TEXT NOT NULL,
  PRIMARY KEY (role, identity_id)
);

CREATE TABLE agent_sessions (
  session_id TEXT PRIMARY KEY,
  campaign_id TEXT NOT NULL CHECK (length(trim(campaign_id)) > 0),
  operation_id TEXT NOT NULL CHECK (length(trim(operation_id)) > 0),
  role TEXT NOT NULL REFERENCES agent_role_definitions(role),
  identity_id TEXT NOT NULL,
  principal_id TEXT NOT NULL,
  role_definition_revision INTEGER NOT NULL CHECK (role_definition_revision > 0),
  route_revision INTEGER NOT NULL CHECK (route_revision > 0),
  tool_pack TEXT NOT NULL,
  state TEXT NOT NULL
    CHECK (state IN ('PENDING', 'STARTING', 'ACTIVE', 'IDLE', 'COMPLETED', 'FAILED', 'CANCELLED', 'EXPIRED')),
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  FOREIGN KEY (role, identity_id) REFERENCES agent_principals(role, identity_id)
);

CREATE INDEX agent_sessions_campaign_role_idx
  ON agent_sessions(campaign_id, role, state);
CREATE INDEX agent_sessions_principal_idx
  ON agent_sessions(principal_id, state);

CREATE TABLE agent_leases (
  lease_id TEXT PRIMARY KEY,
  campaign_id TEXT NOT NULL,
  operation_id TEXT NOT NULL,
  work_unit_id TEXT NOT NULL,
  role TEXT NOT NULL REFERENCES agent_role_definitions(role),
  session_id TEXT NOT NULL REFERENCES agent_sessions(session_id),
  principal_id TEXT NOT NULL,
  paths_json TEXT NOT NULL,
  generation INTEGER NOT NULL CHECK (generation > 0),
  state TEXT NOT NULL CHECK (state IN ('ACTIVE', 'RELEASED', 'EXPIRED', 'FENCED')),
  expires_at TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE UNIQUE INDEX agent_leases_one_active_writer_idx
  ON agent_leases(campaign_id, work_unit_id)
  WHERE state = 'ACTIVE';
CREATE INDEX agent_leases_expiry_idx ON agent_leases(state, expires_at);

CREATE TABLE role_verdicts (
  verdict_id TEXT PRIMARY KEY,
  handoff_id TEXT NOT NULL UNIQUE REFERENCES agent_handoffs(handoff_id) ON DELETE RESTRICT,
  role TEXT NOT NULL REFERENCES agent_role_definitions(role),
  session_id TEXT NOT NULL REFERENCES agent_sessions(session_id),
  schema TEXT NOT NULL CHECK (length(trim(schema)) > 0),
  output_json TEXT NOT NULL,
  output_sha256 TEXT NOT NULL
    CHECK (length(output_sha256) = 64 AND output_sha256 NOT GLOB '*[^0-9a-f]*'),
  validation TEXT NOT NULL CHECK (validation IN ('VALID', 'REJECTED')),
  detail TEXT NOT NULL CHECK (length(detail) <= 1024),
  created_at TEXT NOT NULL
);

CREATE INDEX role_verdicts_role_idx ON role_verdicts(role, created_at DESC);

CREATE TABLE supervision_findings (
  finding_id TEXT PRIMARY KEY,
  campaign_id TEXT NOT NULL,
  operation_id TEXT NOT NULL,
  supervisor_session_id TEXT NOT NULL REFERENCES agent_sessions(session_id),
  trigger TEXT NOT NULL CHECK (length(trim(trigger)) > 0),
  category TEXT NOT NULL CHECK (length(trim(category)) > 0),
  severity TEXT NOT NULL CHECK (severity IN ('INFO', 'WARNING', 'BLOCKING', 'CRITICAL')),
  summary TEXT NOT NULL CHECK (length(summary) BETWEEN 1 AND 4096),
  evidence_refs_json TEXT NOT NULL,
  observed_metrics_json TEXT NOT NULL,
  hypothesis TEXT NOT NULL CHECK (length(hypothesis) <= 4096),
  confidence INTEGER NOT NULL CHECK (confidence BETWEEN 0 AND 100),
  proposed_intervention_id TEXT,
  finding_json TEXT NOT NULL,
  finding_sha256 TEXT NOT NULL
    CHECK (length(finding_sha256) = 64 AND finding_sha256 NOT GLOB '*[^0-9a-f]*'),
  created_at TEXT NOT NULL
);

CREATE INDEX supervision_findings_campaign_idx
  ON supervision_findings(campaign_id, created_at DESC);

CREATE TABLE intervention_proposals (
  proposal_id TEXT PRIMARY KEY,
  finding_id TEXT NOT NULL REFERENCES supervision_findings(finding_id) ON DELETE RESTRICT,
  campaign_id TEXT NOT NULL,
  operation_id TEXT NOT NULL,
  decision TEXT NOT NULL
    CHECK (decision IN ('CONTINUE', 'RETRY', 'REPLAN', 'ESCALATE', 'PAUSE', 'ABORT')),
  target_role TEXT NOT NULL CHECK (length(trim(target_role)) > 0),
  reason TEXT NOT NULL CHECK (length(reason) BETWEEN 1 AND 4096),
  expected_effect TEXT NOT NULL CHECK (length(expected_effect) <= 4096),
  risk TEXT NOT NULL CHECK (risk IN ('R0', 'R1', 'R2', 'R3')),
  requires_owner INTEGER NOT NULL CHECK (requires_owner IN (0, 1)),
  evidence_refs_json TEXT NOT NULL,
  proposal_json TEXT NOT NULL,
  proposal_sha256 TEXT NOT NULL
    CHECK (length(proposal_sha256) = 64 AND proposal_sha256 NOT GLOB '*[^0-9a-f]*'),
  state TEXT NOT NULL CHECK (state IN ('PENDING', 'APPLIED', 'REJECTED', 'DEFERRED', 'EXPIRED')),
  idempotency_key TEXT NOT NULL,
  expires_at TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE (campaign_id, idempotency_key)
);

CREATE INDEX intervention_proposals_finding_idx
  ON intervention_proposals(finding_id, state);
CREATE INDEX intervention_proposals_campaign_idx
  ON intervention_proposals(campaign_id, created_at DESC);

CREATE TABLE supervision_decisions (
  decision_id TEXT PRIMARY KEY,
  proposal_id TEXT NOT NULL REFERENCES intervention_proposals(proposal_id) ON DELETE RESTRICT,
  disposition TEXT NOT NULL
    CHECK (disposition IN ('APPLIED', 'REJECTED', 'DEFERRED', 'OWNER_REQUIRED', 'EXPIRED')),
  applied_transition TEXT NOT NULL,
  actor TEXT NOT NULL CHECK (length(trim(actor)) > 0),
  reason TEXT NOT NULL CHECK (length(reason) <= 4096),
  policy_revision INTEGER NOT NULL CHECK (policy_revision > 0),
  decision_json TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE INDEX supervision_decisions_proposal_idx
  ON supervision_decisions(proposal_id, created_at);

CREATE TRIGGER supervision_decisions_immutable_update
BEFORE UPDATE ON supervision_decisions
BEGIN SELECT RAISE(ABORT, 'supervision decisions are append-only'); END;
CREATE TRIGGER supervision_decisions_immutable_delete
BEFORE DELETE ON supervision_decisions
BEGIN SELECT RAISE(ABORT, 'supervision decisions are append-only'); END;

CREATE TABLE role_usage (
  usage_id TEXT PRIMARY KEY,
  role TEXT NOT NULL REFERENCES agent_role_definitions(role),
  session_id TEXT,
  handoff_id TEXT,
  campaign_id TEXT NOT NULL,
  operation_id TEXT NOT NULL,
  route_revision INTEGER NOT NULL CHECK (route_revision > 0),
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  purpose TEXT NOT NULL CHECK (length(purpose) BETWEEN 1 AND 128),
  input_tokens INTEGER NOT NULL CHECK (input_tokens >= 0),
  output_tokens INTEGER NOT NULL CHECK (output_tokens >= 0),
  cost_micros INTEGER NOT NULL CHECK (cost_micros >= 0),
  latency_ms INTEGER NOT NULL CHECK (latency_ms >= 0),
  outcome TEXT NOT NULL CHECK (length(trim(outcome)) > 0),
  created_at TEXT NOT NULL
);

CREATE INDEX role_usage_session_idx ON role_usage(session_id, created_at DESC);
CREATE INDEX role_usage_campaign_role_idx
  ON role_usage(campaign_id, role, created_at DESC);
