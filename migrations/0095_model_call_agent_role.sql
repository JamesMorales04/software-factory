-- Allow the per-role agent runtime to reserve through the existing model-call
-- ledger. SQLite cannot widen a CHECK in place, so the reservation table is
-- rebuilt with the same columns, constraints and indexes plus the `AGENT` role.
--
-- This is additive: every existing row keeps its identity, hold, dispatch and
-- settlement state. No financial or authorization value is changed.

ALTER TABLE model_call_reservations RENAME TO model_call_reservations_s2_legacy;

-- The legacy indexes keep their names while the table is renamed. Drop them
-- explicitly so the new table's indexes are actually created and the DROP
-- TABLE cannot take the new definitions with it.
DROP INDEX IF EXISTS model_call_settled_identity_idx;
DROP INDEX IF EXISTS model_call_unresolved_identity_idx;
DROP INDEX IF EXISTS model_call_scope_idx;
DROP INDEX IF EXISTS model_call_objective_idx;
DROP INDEX IF EXISTS model_call_ledger_reservation_idx;

CREATE TABLE model_call_reservations (
  reservation_id TEXT PRIMARY KEY,
  role TEXT NOT NULL CHECK (role IN ('LEAD','SEMANTIC_REVIEWER','EVALUATION','AGENT')),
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

INSERT INTO model_call_reservations
  (reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,model,
   purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
   max_cost_micros,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
   response_text,state,error,expires_at_ms,created_at,updated_at,
   ledger_reservation_id,dispatched_at_ms,provider_request_id)
SELECT
   reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,model,
   purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
   max_cost_micros,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
   response_text,state,error,expires_at_ms,created_at,updated_at,
   ledger_reservation_id,dispatched_at_ms,provider_request_id
FROM model_call_reservations_s2_legacy;

DROP TABLE model_call_reservations_s2_legacy;

CREATE UNIQUE INDEX IF NOT EXISTS model_call_settled_identity_idx
  ON model_call_reservations(role, objective_id, request_sha256)
  WHERE state='SETTLED';
CREATE UNIQUE INDEX IF NOT EXISTS model_call_unresolved_identity_idx
  ON model_call_reservations(role, objective_id, request_sha256)
  WHERE state IN ('RESERVED','AMBIGUOUS','UNKNOWN');
CREATE INDEX IF NOT EXISTS model_call_scope_idx
  ON model_call_reservations(scope_id, state);
CREATE INDEX IF NOT EXISTS model_call_objective_idx
  ON model_call_reservations(objective_id, created_at);
CREATE UNIQUE INDEX IF NOT EXISTS model_call_ledger_reservation_idx
  ON model_call_reservations(ledger_reservation_id)
  WHERE ledger_reservation_id IS NOT NULL;
