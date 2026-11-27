-- S2d follow-up: a REPLAN_REQUIRED tool request must dispatch a Lead/Planner
-- replan handoff instead of waiting indefinitely. 0109 is additive and does
-- not rewrite 0108.
--
-- `replan_handoff_id` is a real handoff identity (FK). The dispatch token is a
-- short lease that fences concurrent resolutions: only the resolver that wins
-- the CAS may create the handoff. It is cleared on attach, escalation or a
-- failed dispatch.

ALTER TABLE agent_tool_requests
  ADD COLUMN replan_handoff_id TEXT REFERENCES agent_handoffs(handoff_id);
ALTER TABLE agent_tool_requests ADD COLUMN replan_dispatch_token TEXT;

CREATE INDEX agent_tool_requests_replan_idx
  ON agent_tool_requests(campaign_id, state, replan_handoff_id);
CREATE UNIQUE INDEX agent_tool_requests_replan_dispatch_token_idx
  ON agent_tool_requests(replan_dispatch_token)
  WHERE replan_dispatch_token IS NOT NULL;
