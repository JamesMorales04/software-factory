-- Agent capability-probe integrity, single-flight, ordering and diagnostic
-- accounting. This delta is separate from 0089 because 0089 is frozen from the
-- 288d0128 candidate; a durable environment that applied it must apply this
-- migration instead of a rewritten 0089.
--
-- Probe evidence is append-only. Each probe is issued a bounded diagnostic
-- authorization (two calls, token/cost ceilings, expiry, actor) and holds a
-- per-(provider, model) lease. Usage is recorded as evidence; this is not a
-- Campaign inference grant and never confers model capability authority.

ALTER TABLE agent_model_capabilities
  ADD COLUMN verification_applied_at TEXT NOT NULL DEFAULT '';

CREATE TABLE IF NOT EXISTS agent_capability_probe_authorizations (
  authorization_id TEXT PRIMARY KEY,
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  actor TEXT NOT NULL,
  max_calls INTEGER NOT NULL CHECK (max_calls > 0),
  max_input_tokens INTEGER NOT NULL CHECK (max_input_tokens > 0),
  max_output_tokens INTEGER NOT NULL CHECK (max_output_tokens > 0),
  max_cost_micros INTEGER NOT NULL CHECK (max_cost_micros >= 0),
  issued_at TEXT NOT NULL,
  expires_at TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('ISSUED', 'CONSUMED', 'EXPIRED', 'REVOKED')),
  consumed_at TEXT,
  calls INTEGER NOT NULL DEFAULT 0 CHECK (calls >= 0),
  input_tokens INTEGER NOT NULL DEFAULT 0 CHECK (input_tokens >= 0),
  output_tokens INTEGER NOT NULL DEFAULT 0 CHECK (output_tokens >= 0),
  cost_micros INTEGER NOT NULL DEFAULT 0 CHECK (cost_micros >= 0),
  usage_known INTEGER NOT NULL DEFAULT 0 CHECK (usage_known IN (0, 1)),
  evidence_ref TEXT NOT NULL DEFAULT ''
);

CREATE TRIGGER IF NOT EXISTS agent_capability_probe_authorizations_identity_immutable
BEFORE UPDATE OF authorization_id, provider, model, actor, max_calls,
  max_input_tokens, max_output_tokens, max_cost_micros, issued_at, expires_at
ON agent_capability_probe_authorizations
BEGIN SELECT RAISE(ABORT, 'agent capability probe authorization identity is immutable'); END;

CREATE TABLE IF NOT EXISTS agent_capability_probe_leases (
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  lease_id TEXT NOT NULL,
  actor TEXT NOT NULL,
  started_at TEXT NOT NULL,
  expires_at TEXT NOT NULL,
  PRIMARY KEY (provider, model)
);

CREATE INDEX IF NOT EXISTS agent_capability_probe_leases_expiry_idx
  ON agent_capability_probe_leases(expires_at);

CREATE TABLE IF NOT EXISTS agent_capability_probes_v2 (
  probe_id TEXT PRIMARY KEY,
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  authorization_id TEXT NOT NULL CHECK (length(trim(authorization_id)) > 0),
  request_digest TEXT NOT NULL
    CHECK (length(request_digest) = 64 AND request_digest NOT GLOB '*[^0-9a-f]*'),
  status TEXT NOT NULL CHECK (status IN ('PASSED', 'PARTIAL', 'FAILED')),
  structured_output_passed INTEGER NOT NULL CHECK (structured_output_passed IN (0, 1)),
  tool_calls_passed INTEGER NOT NULL CHECK (tool_calls_passed IN (0, 1)),
  calls INTEGER NOT NULL CHECK (calls > 0),
  input_tokens INTEGER NOT NULL CHECK (input_tokens >= 0),
  output_tokens INTEGER NOT NULL CHECK (output_tokens >= 0),
  cost_micros INTEGER NOT NULL CHECK (cost_micros >= 0),
  usage_known INTEGER NOT NULL CHECK (usage_known IN (0, 1)),
  response_digest TEXT NOT NULL
    CHECK (length(response_digest) = 64 AND response_digest NOT GLOB '*[^0-9a-f]*'),
  detail TEXT NOT NULL CHECK (length(detail) <= 1024),
  actor TEXT NOT NULL,
  applied INTEGER NOT NULL CHECK (applied IN (0, 1)),
  started_at TEXT NOT NULL,
  completed_at TEXT NOT NULL,
  CHECK (
    (status = 'PASSED' AND structured_output_passed = 1 AND tool_calls_passed = 1)
    OR
    (status = 'PARTIAL'
      AND ((structured_output_passed = 1 AND tool_calls_passed = 0)
        OR (structured_output_passed = 0 AND tool_calls_passed = 1)))
    OR
    (status = 'FAILED' AND structured_output_passed = 0 AND tool_calls_passed = 0)
  )
);

INSERT INTO agent_capability_probes_v2
  (probe_id,provider,model,authorization_id,request_digest,status,
   structured_output_passed,tool_calls_passed,calls,input_tokens,output_tokens,
   cost_micros,usage_known,response_digest,detail,actor,applied,started_at,completed_at)
SELECT probe_id,provider,model,'legacy:' || probe_id,request_digest,status,
       structured_output_passed,tool_calls_passed,2,0,0,0,0,response_digest,
       detail,actor,0,started_at,completed_at
FROM agent_capability_probes;

DROP TABLE agent_capability_probes;
ALTER TABLE agent_capability_probes_v2 RENAME TO agent_capability_probes;

CREATE INDEX IF NOT EXISTS agent_capability_probes_model_completed_idx
  ON agent_capability_probes(provider, model, completed_at DESC, probe_id DESC);

CREATE TRIGGER IF NOT EXISTS agent_capability_probes_immutable_update
BEFORE UPDATE ON agent_capability_probes
BEGIN SELECT RAISE(ABORT, 'agent capability probe evidence is immutable'); END;
CREATE TRIGGER IF NOT EXISTS agent_capability_probes_immutable_delete
BEFORE DELETE ON agent_capability_probes
BEGIN SELECT RAISE(ABORT, 'agent capability probe evidence is immutable'); END;
