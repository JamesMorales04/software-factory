-- S2b operational repair: bind a supervisor assessment to its durable handoff
-- so a replayed prepare can return the prior finding/proposal/decision without
-- a second model call or a duplicate event insert. 0103 is not rewritten.

ALTER TABLE supervision_findings ADD COLUMN handoff_id TEXT;
ALTER TABLE intervention_proposals ADD COLUMN handoff_id TEXT;

CREATE INDEX IF NOT EXISTS supervision_findings_handoff_idx
  ON supervision_findings(handoff_id);
CREATE INDEX IF NOT EXISTS intervention_proposals_handoff_idx
  ON intervention_proposals(handoff_id);

CREATE TRIGGER supervision_findings_handoff_immutable
BEFORE UPDATE ON supervision_findings
WHEN OLD.handoff_id IS NOT NEW.handoff_id
BEGIN SELECT RAISE(ABORT, 'supervision finding handoff identity is immutable'); END;

CREATE TRIGGER intervention_proposals_handoff_immutable
BEFORE UPDATE ON intervention_proposals
WHEN OLD.handoff_id IS NOT NEW.handoff_id
BEGIN SELECT RAISE(ABORT, 'intervention proposal handoff identity is immutable'); END;
