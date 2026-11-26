-- S2 review repairs: durable campaign facts, lease identity/reaper fields,
-- append-only role/supervision/usage ledgers, owner-derived supervisor state,
-- complete supervisor triggers and handoff identity immutability.
--
-- These tables were introduced by 0094 on this unreleased branch. The
-- supervision proposal/decision tables are therefore recreated to include the
-- `OWNER_REQUIRED` state; no released product data exists in them.

CREATE TABLE IF NOT EXISTS agent_campaign_facts (
  campaign_id TEXT PRIMARY KEY REFERENCES campaigns(id) ON DELETE RESTRICT,
  risk TEXT NOT NULL CHECK (risk IN ('R0', 'R1', 'R2', 'R3')),
  assurance TEXT NOT NULL
    CHECK (assurance IN ('NONE', 'STANDARD', 'ELEVATED', 'CRITICAL')),
  allowed_paths_json TEXT NOT NULL,
  forbidden_paths_json TEXT NOT NULL,
  tool_pack_revision TEXT NOT NULL CHECK (length(trim(tool_pack_revision)) > 0),
  max_output_bytes INTEGER NOT NULL CHECK (max_output_bytes > 0),
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  created_at TEXT NOT NULL
);

CREATE TRIGGER agent_campaign_facts_immutable_update
BEFORE UPDATE ON agent_campaign_facts
BEGIN SELECT RAISE(ABORT, 'agent campaign facts are immutable'); END;
CREATE TRIGGER agent_campaign_facts_immutable_delete
BEFORE DELETE ON agent_campaign_facts
BEGIN SELECT RAISE(ABORT, 'agent campaign facts are immutable'); END;

ALTER TABLE agent_leases ADD COLUMN released_by TEXT;
ALTER TABLE agent_leases ADD COLUMN released_at TEXT;
ALTER TABLE agent_leases ADD COLUMN renewed_at TEXT;

ALTER TABLE supervision_findings
  ADD COLUMN dedupe_key TEXT NOT NULL DEFAULT '';

ALTER TABLE agent_supervisor_policy_revisions
  ADD COLUMN trigger_risk_change INTEGER NOT NULL DEFAULT 1
    CHECK (trigger_risk_change IN (0, 1));
ALTER TABLE agent_supervisor_policy_revisions
  ADD COLUMN trigger_budget_warning_percent INTEGER NOT NULL DEFAULT 80
    CHECK (trigger_budget_warning_percent BETWEEN 0 AND 100);
ALTER TABLE agent_supervisor_policy_revisions
  ADD COLUMN trigger_spec_ambiguity INTEGER NOT NULL DEFAULT 1
    CHECK (trigger_spec_ambiguity IN (0, 1));
ALTER TABLE agent_supervisor_policy_revisions
  ADD COLUMN trigger_provider_failure_threshold INTEGER NOT NULL DEFAULT 3
    CHECK (trigger_provider_failure_threshold BETWEEN 0 AND 100);
ALTER TABLE agent_supervisor_policy_revisions
  ADD COLUMN trigger_owner_message INTEGER NOT NULL DEFAULT 1
    CHECK (trigger_owner_message IN (0, 1));
ALTER TABLE agent_supervisor_policy_revisions
  ADD COLUMN no_progress_diagnose_after_checkpoints INTEGER NOT NULL DEFAULT 2
    CHECK (no_progress_diagnose_after_checkpoints BETWEEN 1 AND 100);

-- role_usage was introduced in 0094. Rebuild it with real FKs and the
-- `usage_known` marker so an unknown provider usage is not recorded as zero.
DROP TABLE IF EXISTS role_usage;
CREATE TABLE role_usage (
  usage_id TEXT PRIMARY KEY,
  role TEXT NOT NULL REFERENCES agent_role_definitions(role),
  session_id TEXT REFERENCES agent_sessions(session_id) ON DELETE RESTRICT,
  handoff_id TEXT REFERENCES agent_handoffs(handoff_id) ON DELETE RESTRICT,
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
  usage_known INTEGER NOT NULL CHECK (usage_known IN (0, 1)),
  outcome TEXT NOT NULL CHECK (length(trim(outcome)) > 0),
  created_at TEXT NOT NULL
);

CREATE INDEX role_usage_session_idx ON role_usage(session_id, created_at DESC);
CREATE INDEX role_usage_campaign_role_idx
  ON role_usage(campaign_id, role, created_at DESC);

CREATE TRIGGER role_usage_immutable_update
BEFORE UPDATE ON role_usage
BEGIN SELECT RAISE(ABORT, 'role usage is append-only'); END;
CREATE TRIGGER role_usage_immutable_delete
BEFORE DELETE ON role_usage
BEGIN SELECT RAISE(ABORT, 'role usage is append-only'); END;

CREATE TRIGGER role_verdicts_immutable_update
BEFORE UPDATE ON role_verdicts
BEGIN SELECT RAISE(ABORT, 'role verdicts are append-only'); END;
CREATE TRIGGER role_verdicts_immutable_delete
BEFORE DELETE ON role_verdicts
BEGIN SELECT RAISE(ABORT, 'role verdicts are append-only'); END;

CREATE TRIGGER supervision_findings_immutable_update
BEFORE UPDATE ON supervision_findings
BEGIN SELECT RAISE(ABORT, 'supervision findings are append-only'); END;
CREATE TRIGGER supervision_findings_immutable_delete
BEFORE DELETE ON supervision_findings
BEGIN SELECT RAISE(ABORT, 'supervision findings are append-only'); END;

-- Supervision proposals/decisions were introduced in 0094 and hold no
-- released product data. Recreate them with the complete disposition set.
DROP TABLE IF EXISTS supervision_decisions;
DROP TABLE IF EXISTS intervention_proposals;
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
  state TEXT NOT NULL
    CHECK (state IN ('PENDING', 'APPLIED', 'REJECTED', 'DEFERRED', 'OWNER_REQUIRED', 'EXPIRED')),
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

CREATE TRIGGER intervention_proposals_immutable_identity
BEFORE UPDATE ON intervention_proposals
WHEN OLD.proposal_id <> NEW.proposal_id
  OR OLD.finding_id <> NEW.finding_id
  OR OLD.campaign_id <> NEW.campaign_id
  OR OLD.operation_id <> NEW.operation_id
  OR OLD.decision <> NEW.decision
  OR OLD.target_role <> NEW.target_role
  OR OLD.requires_owner <> NEW.requires_owner
  OR OLD.proposal_json <> NEW.proposal_json
  OR OLD.expires_at <> NEW.expires_at
  OR OLD.created_at <> NEW.created_at
BEGIN SELECT RAISE(ABORT, 'intervention proposal identity is immutable'); END;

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
CREATE UNIQUE INDEX supervision_decisions_one_per_proposal_idx
  ON supervision_decisions(proposal_id);

CREATE TRIGGER supervision_decisions_immutable_update
BEFORE UPDATE ON supervision_decisions
BEGIN SELECT RAISE(ABORT, 'supervision decisions are append-only'); END;
CREATE TRIGGER supervision_decisions_immutable_delete
BEFORE DELETE ON supervision_decisions
BEGIN SELECT RAISE(ABORT, 'supervision decisions are append-only'); END;

-- A handoff envelope, its digest and its role edge never change after creation.
-- Core transitions mutate only `state`/`updated_at`.
CREATE TRIGGER agent_handoffs_immutable_identity
BEFORE UPDATE ON agent_handoffs
WHEN OLD.handoff_id <> NEW.handoff_id
  OR OLD.schema <> NEW.schema
  OR OLD.campaign_id <> NEW.campaign_id
  OR OLD.operation_id <> NEW.operation_id
  OR OLD.parent_handoff_id IS NOT NEW.parent_handoff_id
  OR OLD.correlation_id <> NEW.correlation_id
  OR OLD.idempotency_key <> NEW.idempotency_key
  OR OLD.request_digest <> NEW.request_digest
  OR OLD.from_role <> NEW.from_role
  OR OLD.from_session_id <> NEW.from_session_id
  OR OLD.from_principal_id <> NEW.from_principal_id
  OR OLD.to_role <> NEW.to_role
  OR OLD.to_session_id IS NOT NEW.to_session_id
  OR OLD.task <> NEW.task
  OR OLD.expected_schema <> NEW.expected_schema
  OR OLD.envelope_json <> NEW.envelope_json
BEGIN SELECT RAISE(ABORT, 'handoff identity is immutable'); END;
