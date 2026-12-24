-- Refactor 2 / R2-1: remove the legacy semantic-review toggle, remap the
-- historical SEMANTIC_REVIEWER ledger roles to canonical roles without
-- dropping any evidence, and link the Quality Gate to canonical role-verdict
-- review receipts.
--
-- Mapping (lossless; row identity, request hashes, amounts and states are
-- preserved):
--   * model_call_reservations.role SEMANTIC_REVIEWER -> AGENT, the canonical
--     per-role agent runtime reservation role. The original role is retained
--     in `legacy_role` so historical attribution stays auditable and a legacy
--     row never masquerades as a LEAD/EVALUATION decision.
--   * inference_reservations.role SEMANTIC_REVIEWER -> AUXILIARY, matching the
--     shared inference ledger's canonical role for per-role agent model work.
--
-- SQLite cannot change a CHECK constraint in place, so both reservation tables
-- are rebuilt with their complete current columns, indexes and immutability
-- triggers. `defer_foreign_keys` keeps child ledgers valid because every id is
-- preserved across the rebuild.

PRAGMA defer_foreign_keys = ON;

-- ---------------------------------------------------------------------------
-- 1. Runtime settings: semantic review toggle is retired while the W6/W7
--    runtime/access configuration columns remain the durable config store.
-- ---------------------------------------------------------------------------
CREATE TABLE factory_settings_runtime_only (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  updated_at TEXT NOT NULL,
  runtime_config_json TEXT NOT NULL DEFAULT '{}',
  access_config_json TEXT NOT NULL DEFAULT '{}'
);
INSERT INTO factory_settings_runtime_only
  (id,updated_at,runtime_config_json,access_config_json)
SELECT id,updated_at,runtime_config_json,access_config_json FROM factory_settings;
DROP TABLE factory_settings;
ALTER TABLE factory_settings_runtime_only RENAME TO factory_settings;

-- ---------------------------------------------------------------------------
-- 2. Shared inference ledger reservations: remap legacy active role.
-- ---------------------------------------------------------------------------
-- Child reservation/event tables reference inference_reservations with
-- ON DELETE RESTRICT, so the table identity is preserved in place; the legacy
-- role value is mapped to the canonical AUXILIARY ledger role without losing
-- any row or amount. The identity trigger is restored byte-for-byte below.
DROP TRIGGER IF EXISTS inference_reservations_identity_immutable;

UPDATE inference_reservations
SET role = 'AUXILIARY'
WHERE role = 'SEMANTIC_REVIEWER';

-- Keep the parent table identity for RESTRICT children while still refusing
-- any new legacy semantic-reviewer reservation role.
CREATE TRIGGER inference_reservations_legacy_role_rejected
BEFORE INSERT ON inference_reservations
WHEN NEW.role = 'SEMANTIC_REVIEWER'
BEGIN
  SELECT RAISE(ABORT, 'legacy semantic reviewer role is retired');
END;

CREATE TRIGGER inference_reservations_identity_immutable
BEFORE UPDATE ON inference_reservations
WHEN OLD.id <> NEW.id
  OR OLD.envelope_id <> NEW.envelope_id
  OR OLD.operation_id <> NEW.operation_id
  OR OLD.idempotency_key <> NEW.idempotency_key
  OR OLD.request_sha256 <> NEW.request_sha256
  OR OLD.role <> NEW.role
  OR OLD.authorization_revision <> NEW.authorization_revision
  OR OLD.scope_sha256 <> NEW.scope_sha256
  OR OLD.principal_id <> NEW.principal_id
  OR OLD.parent_operation_id IS NOT NEW.parent_operation_id
  OR OLD.provider <> NEW.provider
  OR OLD.model <> NEW.model
  OR OLD.pricing_revision <> NEW.pricing_revision
  OR OLD.pricing_snapshot_json <> NEW.pricing_snapshot_json
  OR OLD.upper_bound_micros <> NEW.upper_bound_micros
  OR OLD.expires_at_ms <> NEW.expires_at_ms
  OR OLD.created_at_ms <> NEW.created_at_ms
BEGIN
  SELECT RAISE(ABORT, 'inference reservation identity and bound are immutable');
END;

-- ---------------------------------------------------------------------------
-- 3. Model-call reservations: map legacy semantic reviewer calls to AGENT.
-- ---------------------------------------------------------------------------
DROP INDEX IF EXISTS model_call_settled_identity_idx;
DROP INDEX IF EXISTS model_call_unresolved_identity_idx;
DROP INDEX IF EXISTS model_call_scope_idx;
DROP INDEX IF EXISTS model_call_objective_idx;
DROP INDEX IF EXISTS model_call_ledger_reservation_idx;

CREATE TABLE model_call_reservations_new (
  reservation_id TEXT PRIMARY KEY,
  role TEXT NOT NULL CHECK (role IN ('LEAD','EVALUATION','AGENT')),
  legacy_role TEXT NOT NULL DEFAULT '' CHECK (legacy_role IN ('', 'SEMANTIC_REVIEWER')),
  principal_id TEXT NOT NULL,
  project_id TEXT NOT NULL,
  objective_id TEXT NOT NULL,
  scope_id TEXT NOT NULL,
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  purpose TEXT NOT NULL,
  request_sha256 TEXT NOT NULL,
  max_input_tokens INTEGER NOT NULL CHECK (max_input_tokens > 0),
  max_output_tokens INTEGER NOT NULL CHECK (max_output_tokens > 0),
  max_total_tokens INTEGER NOT NULL CHECK (max_total_tokens > 0),
  max_cost_micros INTEGER NOT NULL CHECK (max_cost_micros > 0),
  input_tokens INTEGER NOT NULL DEFAULT 0 CHECK (input_tokens >= 0),
  output_tokens INTEGER NOT NULL DEFAULT 0 CHECK (output_tokens >= 0),
  total_tokens INTEGER NOT NULL DEFAULT 0 CHECK (total_tokens >= 0),
  cost_micros INTEGER NOT NULL DEFAULT 0 CHECK (cost_micros >= 0),
  usage_known INTEGER NOT NULL DEFAULT 0 CHECK (usage_known IN (0,1)),
  response_text TEXT,
  state TEXT NOT NULL CHECK
    (state IN ('RESERVED','SETTLED','RELEASED','AMBIGUOUS','UNKNOWN')),
  error TEXT,
  expires_at_ms INTEGER NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  ledger_reservation_id TEXT
    REFERENCES inference_reservations(id) ON DELETE RESTRICT,
  dispatched_at_ms INTEGER CHECK (dispatched_at_ms IS NULL OR dispatched_at_ms > 0),
  provider_request_id TEXT
);

INSERT INTO model_call_reservations_new
  (reservation_id,role,legacy_role,principal_id,project_id,objective_id,scope_id,provider,model,
   purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
   max_cost_micros,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
   response_text,state,error,expires_at_ms,created_at,updated_at,
   ledger_reservation_id,dispatched_at_ms,provider_request_id)
SELECT
   reservation_id,
   CASE WHEN role = 'SEMANTIC_REVIEWER' THEN 'AGENT' ELSE role END,
   CASE WHEN role = 'SEMANTIC_REVIEWER' THEN 'SEMANTIC_REVIEWER' ELSE '' END,
   principal_id,project_id,objective_id,scope_id,provider,model,
   purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
   max_cost_micros,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
   response_text,state,error,expires_at_ms,created_at,updated_at,
   ledger_reservation_id,dispatched_at_ms,provider_request_id
FROM model_call_reservations m;

DROP TABLE model_call_reservations;
ALTER TABLE model_call_reservations_new RENAME TO model_call_reservations;

CREATE UNIQUE INDEX IF NOT EXISTS model_call_settled_identity_idx
  ON model_call_reservations(role, legacy_role, objective_id, request_sha256)
  WHERE state='SETTLED';
CREATE UNIQUE INDEX IF NOT EXISTS model_call_unresolved_identity_idx
  ON model_call_reservations(role, legacy_role, objective_id, request_sha256)
  WHERE state IN ('RESERVED','AMBIGUOUS','UNKNOWN');
CREATE INDEX IF NOT EXISTS model_call_scope_idx
  ON model_call_reservations(scope_id, state);
CREATE INDEX IF NOT EXISTS model_call_objective_idx
  ON model_call_reservations(objective_id, created_at);
CREATE UNIQUE INDEX IF NOT EXISTS model_call_ledger_reservation_idx
  ON model_call_reservations(ledger_reservation_id)
  WHERE ledger_reservation_id IS NOT NULL;

-- Carries legacy attribution across migration 0128's idempotent rebuild so a
-- database that already applied this migration keeps the exact audit trail.
CREATE TABLE IF NOT EXISTS model_call_legacy_roles_cutover (
  reservation_id TEXT PRIMARY KEY,
  legacy_role TEXT NOT NULL CHECK (legacy_role IN ('SEMANTIC_REVIEWER'))
);
INSERT OR REPLACE INTO model_call_legacy_roles_cutover (reservation_id, legacy_role)
SELECT reservation_id, legacy_role FROM model_call_reservations
WHERE legacy_role <> '';

-- ---------------------------------------------------------------------------
-- 4. Gate evidence links canonical role verdicts without faking quality rows.
-- ---------------------------------------------------------------------------
CREATE TABLE gate_decision_role_verdicts (
  candidate_id TEXT NOT NULL REFERENCES gate_decisions(candidate_id),
  verdict_id TEXT NOT NULL REFERENCES role_verdicts(verdict_id) ON DELETE RESTRICT,
  PRIMARY KEY (candidate_id, verdict_id)
);

CREATE INDEX gate_decision_role_verdicts_verdict_idx
  ON gate_decision_role_verdicts(verdict_id);

CREATE TRIGGER gate_decision_role_verdicts_reviewer_only_insert
BEFORE INSERT ON gate_decision_role_verdicts
WHEN NOT EXISTS (
  SELECT 1 FROM role_verdicts v
  WHERE v.verdict_id = NEW.verdict_id AND v.role = 'reviewer'
)
BEGIN
  SELECT RAISE(ABORT, 'gate decision role verdict must be a reviewer verdict');
END;

CREATE TRIGGER gate_decision_role_verdicts_reviewer_only_update
BEFORE UPDATE ON gate_decision_role_verdicts
WHEN NOT EXISTS (
  SELECT 1 FROM role_verdicts v
  WHERE v.verdict_id = NEW.verdict_id AND v.role = 'reviewer'
)
BEGIN
  SELECT RAISE(ABORT, 'gate decision role verdict must be a reviewer verdict');
END;
