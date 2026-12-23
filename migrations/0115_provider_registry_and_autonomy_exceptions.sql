-- Dynamic provider connections (adapter ids instead of closed provider kinds),
-- provider-agnostic quality receipt invariants and durable minimal autonomy
-- exceptions. No legacy compatibility conversion is required.

CREATE TABLE provider_settings_new (
  provider TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  model TEXT NOT NULL,
  base_url TEXT NOT NULL,
  auth_mode TEXT NOT NULL,
  credential_ciphertext TEXT NOT NULL,
  credential_nonce TEXT NOT NULL,
  credential_fingerprint TEXT NOT NULL,
  enabled INTEGER NOT NULL CHECK (enabled IN (0,1)),
  is_default INTEGER NOT NULL CHECK (is_default IN (0,1)),
  max_turns INTEGER NOT NULL CHECK (max_turns > 0),
  max_input_tokens INTEGER NOT NULL CHECK (max_input_tokens > 0),
  max_output_tokens INTEGER NOT NULL CHECK (max_output_tokens > 0),
  max_cost_micros INTEGER NOT NULL CHECK (max_cost_micros > 0),
  input_micros_per_million INTEGER NOT NULL CHECK (input_micros_per_million >= 0),
  output_micros_per_million INTEGER NOT NULL CHECK (output_micros_per_million >= 0),
  revision INTEGER NOT NULL CHECK (revision > 0),
  updated_at TEXT NOT NULL
);
INSERT INTO provider_settings_new
  SELECT provider,
         CASE kind
           WHEN 'opencode' THEN 'openai-chat-completions'
           WHEN 'codex' THEN 'codex-app-server'
           ELSE kind
         END,
         model,base_url,auth_mode,credential_ciphertext,credential_nonce,
         credential_fingerprint,enabled,is_default,max_turns,max_input_tokens,
         max_output_tokens,max_cost_micros,input_micros_per_million,
         output_micros_per_million,revision,updated_at
  FROM provider_settings;
DROP TABLE provider_settings;
ALTER TABLE provider_settings_new RENAME TO provider_settings;
CREATE UNIQUE INDEX provider_settings_default_idx
  ON provider_settings(is_default) WHERE is_default=1;

-- Provider-agnostic native review receipt shape: no literal provider/model
-- allowlist in schema. Immutable receipt evidence and indexes are preserved.
CREATE TABLE quality_receipts_provider_agnostic (
  receipt_id TEXT PRIMARY KEY,
  candidate_id TEXT NOT NULL REFERENCES candidates(id),
  role TEXT NOT NULL CHECK (role IN ('verifier', 'reviewer')),
  principal_id TEXT NOT NULL,
  action_spec_sha256 TEXT NOT NULL,
  commit_sha TEXT NOT NULL,
  tree_sha TEXT NOT NULL,
  result TEXT NOT NULL CHECK (result IN ('PASS', 'FAIL', 'CHANGES_REQUESTED', 'NOT_TESTED')),
  evidence TEXT NOT NULL CHECK (evidence IN ('EXECUTED', 'MOCKED', 'UNKNOWN')),
  received_at TEXT NOT NULL,
  findings_json TEXT NOT NULL DEFAULT '[]',
  mechanism TEXT NOT NULL DEFAULT 'DETERMINISTIC'
    CHECK (mechanism IN ('DETERMINISTIC','MODEL','CODEX_APP_SERVER')),
  model_provider TEXT NOT NULL DEFAULT '',
  model_name TEXT NOT NULL DEFAULT '',
  model_reservation_id TEXT NOT NULL DEFAULT '',
  input_tokens INTEGER NOT NULL DEFAULT 0 CHECK (input_tokens >= 0),
  output_tokens INTEGER NOT NULL DEFAULT 0 CHECK (output_tokens >= 0),
  total_tokens INTEGER NOT NULL DEFAULT 0 CHECK (total_tokens >= 0),
  cost_micros INTEGER NOT NULL DEFAULT 0 CHECK (cost_micros >= 0),
  usage_known INTEGER NOT NULL DEFAULT 0 CHECK (usage_known IN (0,1)),
  model_request_sha256 TEXT NOT NULL DEFAULT '',
  reviewer_role TEXT NOT NULL DEFAULT '',
  oracle_digest TEXT NOT NULL DEFAULT '',
  CHECK (
    mechanism <> 'CODEX_APP_SERVER'
    OR (
      role = 'reviewer'
      AND length(trim(model_provider)) > 0
      AND length(trim(model_name)) > 0
      AND model_reservation_id = ''
      AND length(model_request_sha256) = 64
      AND (result <> 'PASS' OR usage_known = 1)
    )
  )
);
INSERT INTO quality_receipts_provider_agnostic
  (receipt_id,candidate_id,role,principal_id,action_spec_sha256,commit_sha,tree_sha,
   result,evidence,received_at,findings_json,mechanism,model_provider,model_name,
   model_reservation_id,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
   model_request_sha256,reviewer_role,oracle_digest)
SELECT receipt_id,candidate_id,role,principal_id,action_spec_sha256,commit_sha,tree_sha,
       result,evidence,received_at,findings_json,mechanism,model_provider,model_name,
       model_reservation_id,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
       model_request_sha256,reviewer_role,oracle_digest
FROM quality_receipts;
DROP TABLE quality_receipts;
ALTER TABLE quality_receipts_provider_agnostic RENAME TO quality_receipts;
CREATE INDEX quality_receipt_candidate_role_idx
  ON quality_receipts(candidate_id, role);
CREATE INDEX quality_receipt_candidate_reviewer_role_idx
  ON quality_receipts(candidate_id, reviewer_role);
CREATE UNIQUE INDEX quality_receipt_model_reservation_idx
  ON quality_receipts(model_reservation_id)
  WHERE model_reservation_id <> '';
CREATE UNIQUE INDEX quality_receipt_model_request_idx
  ON quality_receipts(model_request_sha256)
  WHERE model_request_sha256 <> '';
CREATE TRIGGER quality_receipts_immutable_update
BEFORE UPDATE ON quality_receipts BEGIN SELECT RAISE(ABORT, 'quality receipt is immutable'); END;
CREATE TRIGGER quality_receipts_immutable_delete
BEFORE DELETE ON quality_receipts BEGIN SELECT RAISE(ABORT, 'quality receipt is immutable'); END;

CREATE TABLE IF NOT EXISTS autonomy_exceptions (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE RESTRICT,
  request_id TEXT REFERENCES lead_requests(id) ON DELETE RESTRICT,
  kind TEXT NOT NULL CHECK (kind IN (
    'RESERVED_ACTION','EXTERNAL_EFFECT','OVER_BUDGET',
    'AMBIGUITY','POLICY_OUTSIDE_ENVELOPE')),
  status TEXT NOT NULL CHECK (status IN (
    'PENDING','APPROVED','DENIED','EXPIRED','CANCELLED')),
  draft_json TEXT NOT NULL,
  draft_digest TEXT NOT NULL
    CHECK (length(draft_digest)=64 AND draft_digest NOT GLOB '*[^0-9a-f]*'),
  rationale TEXT NOT NULL CHECK (length(trim(rationale)) > 0),
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  idempotency_key TEXT NOT NULL UNIQUE CHECK (length(trim(idempotency_key)) > 0),
  created_at TEXT NOT NULL,
  decided_by TEXT,
  decided_at TEXT,
  decision_reason TEXT,
  expires_at TEXT,
  CHECK (
    (status='PENDING' AND decided_by IS NULL AND decided_at IS NULL
      AND decision_reason IS NULL)
    OR (status IN ('APPROVED','DENIED') AND decided_by IS NOT NULL
      AND decided_at IS NOT NULL AND decision_reason IS NOT NULL)
    OR (status IN ('EXPIRED','CANCELLED') AND decided_by IS NULL
      AND decided_at IS NULL AND decision_reason IS NULL)
  )
);
CREATE INDEX IF NOT EXISTS autonomy_exceptions_project_idx
  ON autonomy_exceptions(project_id, created_at DESC, id);
CREATE INDEX IF NOT EXISTS autonomy_exceptions_status_idx
  ON autonomy_exceptions(project_id, status, created_at DESC);
CREATE INDEX IF NOT EXISTS autonomy_exceptions_request_idx
  ON autonomy_exceptions(request_id) WHERE request_id IS NOT NULL;
CREATE TRIGGER IF NOT EXISTS autonomy_exceptions_immutable_identity
BEFORE UPDATE ON autonomy_exceptions
WHEN OLD.id<>NEW.id OR OLD.project_id<>NEW.project_id
  OR OLD.request_id IS NOT NEW.request_id OR OLD.kind<>NEW.kind
  OR OLD.draft_json<>NEW.draft_json OR OLD.draft_digest<>NEW.draft_digest
  OR OLD.rationale<>NEW.rationale OR OLD.created_by<>NEW.created_by
  OR OLD.idempotency_key<>NEW.idempotency_key
  OR OLD.created_at<>NEW.created_at OR OLD.expires_at IS NOT NEW.expires_at
BEGIN SELECT RAISE(ABORT, 'autonomy exception content is immutable'); END;
CREATE TRIGGER IF NOT EXISTS autonomy_exceptions_immutable_delete
BEFORE DELETE ON autonomy_exceptions
BEGIN SELECT RAISE(ABORT, 'autonomy exceptions are never deleted'); END;

-- Single-user local access no longer uses device sessions, pairing, bootstrap
-- claims or revocation epochs. Remove retired security-layer tables.
DROP TABLE IF EXISTS device_session_audit;
DROP TABLE IF EXISTS owner_bootstrap_claim;
DROP TABLE IF EXISTS device_pairing_audit;
DROP TABLE IF EXISTS device_pairing_challenges;
DROP TABLE IF EXISTS device_sessions;
DROP TABLE IF EXISTS access_security_epoch;

-- Billable API-key providers without a subscription admission or explicit
-- monetary envelope are metered against technical safety ceilings only. Add
-- the explicit METERED campaign billing mode without legacy dual-read.
CREATE TABLE inference_campaign_modes_metered (
  campaign_id TEXT PRIMARY KEY REFERENCES campaigns(id) ON DELETE RESTRICT,
  mode TEXT NOT NULL CHECK (mode IN ('V1', 'V2', 'SUBSCRIPTION', 'METERED')),
  classified_at_ms INTEGER NOT NULL CHECK (classified_at_ms > 0),
  evidence_sha256 TEXT NOT NULL CHECK (length(evidence_sha256) = 64)
);
INSERT INTO inference_campaign_modes_metered
  (campaign_id, mode, classified_at_ms, evidence_sha256)
SELECT campaign_id, mode, classified_at_ms, evidence_sha256
FROM inference_campaign_modes;
DROP TABLE inference_campaign_modes;
ALTER TABLE inference_campaign_modes_metered RENAME TO inference_campaign_modes;
CREATE TRIGGER inference_campaign_modes_one_way
BEFORE UPDATE ON inference_campaign_modes
WHEN OLD.mode = 'V2' AND NEW.mode <> 'V2'
BEGIN
  SELECT RAISE(ABORT, 'campaign inference mode cannot return to V1');
END;
CREATE TRIGGER inference_campaign_modes_immutable_delete
BEFORE DELETE ON inference_campaign_modes
BEGIN
  SELECT RAISE(ABORT, 'campaign inference mode is never deleted');
END;
