-- Per-role tool-pack revisions frozen for one Campaign. The single
-- `tool_pack_revision` column remains for historical rows but new admissions
-- require the role's exact entry in this map.

ALTER TABLE agent_campaign_facts
  ADD COLUMN tool_pack_revisions_json TEXT NOT NULL DEFAULT '{}';

CREATE TABLE IF NOT EXISTS agent_frozen_work_graphs (
  campaign_id TEXT NOT NULL REFERENCES campaigns(id) ON DELETE RESTRICT,
  revision INTEGER NOT NULL CHECK (revision > 0),
  graph_json TEXT NOT NULL,
  graph_sha256 TEXT NOT NULL
    CHECK (length(graph_sha256) = 64 AND graph_sha256 NOT GLOB '*[^0-9a-f]*'),
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  created_at TEXT NOT NULL,
  PRIMARY KEY (campaign_id, revision)
);

CREATE TRIGGER agent_frozen_work_graphs_immutable_update
BEFORE UPDATE ON agent_frozen_work_graphs
BEGIN SELECT RAISE(ABORT, 'frozen WorkGraph revisions are immutable'); END;
CREATE TRIGGER agent_frozen_work_graphs_immutable_delete
BEFORE DELETE ON agent_frozen_work_graphs
BEGIN SELECT RAISE(ABORT, 'frozen WorkGraph revisions are never deleted'); END;
