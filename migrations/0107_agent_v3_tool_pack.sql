-- S2c-2 V3 tool pack. Subscription Campaigns have no V2
-- campaign_authorizations.allowed_tools_json, so the Worker tool grant is
-- persisted separately. It is derived deterministically from the frozen
-- ActionSpec at materialization, or explicitly configured by the Owner before
-- materialization. A missing pack fails closed rather than silently emptying
-- the Worker grant.

CREATE TABLE agent_v3_tool_packs (
  campaign_id TEXT NOT NULL REFERENCES campaigns(id) ON DELETE RESTRICT,
  role TEXT NOT NULL CHECK (role IN ('implementer','repairer')),
  allowed_tools_json TEXT NOT NULL,
  gateway_tools_json TEXT NOT NULL,
  skills_json TEXT NOT NULL,
  source TEXT NOT NULL CHECK (source IN ('FROZEN_ACTION_SPEC','OWNER_CONFIGURED')),
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  created_at TEXT NOT NULL,
  PRIMARY KEY (campaign_id, role)
);

CREATE TRIGGER agent_v3_tool_packs_immutable_update
BEFORE UPDATE ON agent_v3_tool_packs
BEGIN SELECT RAISE(ABORT, 'agent V3 tool packs are immutable'); END;
CREATE TRIGGER agent_v3_tool_packs_immutable_delete
BEFORE DELETE ON agent_v3_tool_packs
BEGIN SELECT RAISE(ABORT, 'agent V3 tool packs are never deleted'); END;
