-- S2d follow-up: a REPLAN_REQUIRED tool request must dispatch a Lead/Planner
-- replan handoff instead of waiting indefinitely. 0109 is additive and does
-- not rewrite 0108.

ALTER TABLE agent_tool_requests ADD COLUMN replan_handoff_id TEXT;

CREATE INDEX agent_tool_requests_replan_idx
  ON agent_tool_requests(campaign_id, state, replan_handoff_id);
