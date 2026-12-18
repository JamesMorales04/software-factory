-- Capability-probe authorization guards and legacy verification cleanup.
--
-- 0090 introduced the probe authorization/lease/evidence model. A database
-- upgraded from an earlier candidate can still carry `verified_*` flags that
-- were not applied by a v2 probe. This migration clears every verification
-- without a matching `applied=1` probe, so legacy evidence is provenance only.

UPDATE agent_model_capabilities
SET verified_supports_structured_output = 0,
    verified_supports_tool_calls = 0,
    verified_at = '',
    verification_source = '',
    evidence_ref = '',
    verification_applied_at = ''
WHERE verification_applied_at = ''
   OR NOT EXISTS (
        SELECT 1
        FROM agent_capability_probes p
        WHERE p.provider = agent_model_capabilities.provider
          AND p.model = agent_model_capabilities.model
          AND p.applied = 1
          AND 'capability-probe:' || p.probe_id = agent_model_capabilities.evidence_ref
   );

CREATE INDEX IF NOT EXISTS agent_capability_probes_applied_idx
  ON agent_capability_probes(provider, model, applied, completed_at DESC);

CREATE TRIGGER IF NOT EXISTS agent_capability_probe_authorizations_immutable_delete
BEFORE DELETE ON agent_capability_probe_authorizations
BEGIN SELECT RAISE(ABORT, 'agent capability probe authorizations are append-only'); END;

-- State may only advance. A terminal authorization is never reopened.
CREATE TRIGGER IF NOT EXISTS agent_capability_probe_authorizations_state_guard
BEFORE UPDATE ON agent_capability_probe_authorizations
WHEN (OLD.state <> 'ISSUED' AND NEW.state = 'ISSUED')
  OR (OLD.state = 'CONSUMED' AND NEW.state <> 'CONSUMED')
  OR (OLD.state = 'EXPIRED' AND NEW.state <> 'EXPIRED')
  OR (OLD.state = 'REVOKED' AND NEW.state <> 'REVOKED')
BEGIN SELECT RAISE(ABORT, 'agent capability probe authorization state cannot regress'); END;

-- Once terminal, usage/evidence is immutable.
CREATE TRIGGER IF NOT EXISTS agent_capability_probe_authorizations_usage_guard
BEFORE UPDATE OF calls, input_tokens, output_tokens, cost_micros, usage_known,
  evidence_ref, consumed_at
ON agent_capability_probe_authorizations
WHEN OLD.state <> 'ISSUED'
  AND (
    NEW.calls <> OLD.calls
    OR NEW.input_tokens <> OLD.input_tokens
    OR NEW.output_tokens <> OLD.output_tokens
    OR NEW.cost_micros <> OLD.cost_micros
    OR NEW.usage_known <> OLD.usage_known
    OR NEW.evidence_ref <> OLD.evidence_ref
    OR NEW.consumed_at IS NOT OLD.consumed_at
  )
BEGIN SELECT RAISE(ABORT, 'agent capability probe authorization usage is immutable'); END;
