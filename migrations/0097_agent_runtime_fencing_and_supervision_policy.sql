-- Second review repairs: exact lease fencing generation, handoff scope
-- immutability, and the supervisor policy revision that admitted a finding.

ALTER TABLE agent_handoffs
  ADD COLUMN lease_generation INTEGER CHECK (lease_generation IS NULL OR lease_generation > 0);

ALTER TABLE supervision_findings
  ADD COLUMN policy_revision INTEGER NOT NULL DEFAULT 1
    CHECK (policy_revision > 0);
ALTER TABLE intervention_proposals
  ADD COLUMN policy_revision INTEGER NOT NULL DEFAULT 1
    CHECK (policy_revision > 0);

DROP TRIGGER IF EXISTS intervention_proposals_immutable_identity;
CREATE TRIGGER intervention_proposals_immutable_identity
BEFORE UPDATE ON intervention_proposals
WHEN OLD.proposal_id <> NEW.proposal_id
  OR OLD.finding_id <> NEW.finding_id
  OR OLD.campaign_id <> NEW.campaign_id
  OR OLD.operation_id <> NEW.operation_id
  OR OLD.decision <> NEW.decision
  OR OLD.target_role <> NEW.target_role
  OR OLD.reason <> NEW.reason
  OR OLD.expected_effect <> NEW.expected_effect
  OR OLD.risk <> NEW.risk
  OR OLD.requires_owner <> NEW.requires_owner
  OR OLD.evidence_refs_json <> NEW.evidence_refs_json
  OR OLD.proposal_json <> NEW.proposal_json
  OR OLD.proposal_sha256 <> NEW.proposal_sha256
  OR OLD.policy_revision <> NEW.policy_revision
  OR OLD.idempotency_key <> NEW.idempotency_key
  OR OLD.expires_at <> NEW.expires_at
  OR OLD.created_at <> NEW.created_at
BEGIN SELECT RAISE(ABORT, 'intervention proposal identity is immutable'); END;

DROP TRIGGER IF EXISTS agent_handoffs_immutable_identity;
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
  OR OLD.risk <> NEW.risk
  OR OLD.assurance <> NEW.assurance
  OR OLD.lease_id IS NOT NEW.lease_id
  OR OLD.lease_generation IS NOT NEW.lease_generation
  OR OLD.envelope_json <> NEW.envelope_json
BEGIN SELECT RAISE(ABORT, 'handoff identity is immutable'); END;

-- OWNER_REQUIRED is a recoverable wait state: Core records it, the Owner may
-- make the final decision, and only one final (non-OWNER_REQUIRED) decision is
-- allowed per proposal.
DROP INDEX IF EXISTS supervision_decisions_one_per_proposal_idx;
CREATE UNIQUE INDEX supervision_decisions_one_final_per_proposal_idx
  ON supervision_decisions(proposal_id)
  WHERE disposition <> 'OWNER_REQUIRED';
