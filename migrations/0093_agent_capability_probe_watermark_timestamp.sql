-- Require the applied probe's completed_at to match the capability watermark.
--
-- 0092 matched a successful probe by evidence_ref only. A capability whose
-- evidence_ref points at an applied probe but whose verification_applied_at is
-- a different timestamp must not be treated as substantiated. This migration
-- applies the same timestamp equality used by the read path and preserves the
-- maximum applied (including FAILED) watermark.

UPDATE agent_model_capabilities
SET verified_supports_structured_output = 0,
    verified_supports_tool_calls = 0,
    verified_at = '',
    verification_source = '',
    evidence_ref = '',
    verification_applied_at = COALESCE((
        SELECT MAX(p.completed_at)
        FROM agent_capability_probes p
        WHERE p.provider = agent_model_capabilities.provider
          AND p.model = agent_model_capabilities.model
          AND p.applied = 1
    ), '')
WHERE verification_applied_at = ''
   OR NOT EXISTS (
        SELECT 1
        FROM agent_capability_probes p
        WHERE p.provider = agent_model_capabilities.provider
          AND p.model = agent_model_capabilities.model
          AND p.applied = 1
          AND 'capability-probe:' || p.probe_id = agent_model_capabilities.evidence_ref
          AND p.completed_at = agent_model_capabilities.verification_applied_at
   );
