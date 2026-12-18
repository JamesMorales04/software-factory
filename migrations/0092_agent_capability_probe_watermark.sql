-- Preserve the applied-probe watermark when clearing legacy verification.
--
-- 0091 cleared `verification_applied_at` for every capability without a
-- successful applied probe. A FAILED applied probe has `applied=1` and an
-- empty capability `evidence_ref`, so clearing its watermark let an older
-- probe appear "newer" and reactivate stale flags. This migration restores the
-- watermark to the maximum completed_at among all applied probes, including
-- FAILED, and clears any remaining unsubstantiated flags.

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
   );
