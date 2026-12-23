-- ADR-0051 W6: flexible planning/docs/workflow limits, optional budgets,
-- evidence-delta progress, storage retention/pagination/payload bounds and
-- target Nix platform configuration.
--
-- Clean breaking migration: legacy compatibility is not required.

-- Runtime configuration persisted in factory_settings. Env overrides take
-- precedence over this stored JSON; absent/default retention is unlimited.
ALTER TABLE factory_settings
  ADD COLUMN runtime_config_json TEXT NOT NULL DEFAULT '{}';

-- Project documentation baseline, target platforms and optional planning
-- workflow policy. Defaults are documentationBaseline "none", empty platforms
-- (inherit runtime builder defaults) and default planning policy.
ALTER TABLE project_configs
  ADD COLUMN documentation_baseline_json TEXT NOT NULL DEFAULT '"none"';
ALTER TABLE project_configs
  ADD COLUMN platforms_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE project_configs
  ADD COLUMN planning_policy_json TEXT NOT NULL DEFAULT '{}';

-- Tool grant per-attempt and replan budgets become optional/nullable (null =
-- unlimited); grant TTL remains a required technical bound. Rebuild the
-- immutable policy revision table with nullable columns and make existing
-- seeded rows express the new unlimited defaults. The heads table holds the
-- only FK to revisions; archive and rebuild it around the revision swap so
-- integrity stays enforced with foreign_keys ON.
CREATE TABLE agent_tool_grant_policy_heads_w6 AS
  SELECT scope_kind,scope_id,current_revision,default_revision,updated_at
  FROM agent_tool_grant_policy_heads;
DROP TABLE agent_tool_grant_policy_heads;

CREATE TABLE agent_tool_grant_policy_revisions_w6 (
  scope_kind TEXT NOT NULL CHECK (scope_kind IN ('DEPLOYMENT','CAMPAIGN')),
  scope_id TEXT NOT NULL DEFAULT '',
  revision INTEGER NOT NULL CHECK (revision > 0),
  enabled INTEGER NOT NULL CHECK (enabled IN (0,1)),
  trusted_sources_json TEXT NOT NULL CHECK (json_valid(trusted_sources_json)),
  auto_grant_classes_json TEXT NOT NULL CHECK (json_valid(auto_grant_classes_json)),
  owner_grant_classes_json TEXT NOT NULL CHECK (json_valid(owner_grant_classes_json)),
  max_grants_per_attempt INTEGER
    CHECK (max_grants_per_attempt IS NULL OR max_grants_per_attempt BETWEEN 1 AND 65535),
  grant_ttl_secs INTEGER NOT NULL CHECK (grant_ttl_secs > 0),
  max_ttl_secs INTEGER NOT NULL
    CHECK (max_ttl_secs >= grant_ttl_secs AND max_ttl_secs <= 86400),
  max_replans_before_escalation INTEGER
    CHECK (max_replans_before_escalation IS NULL
      OR max_replans_before_escalation BETWEEN 0 AND 1000000),
  on_missing_tool TEXT NOT NULL
    CHECK (on_missing_tool IN ('AUTO_GRANT_THEN_REPLAN','REPLAN_THEN_ESCALATE','BLOCK')),
  source_manifest_json TEXT NOT NULL CHECK (json_valid(source_manifest_json)),
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  reason TEXT NOT NULL CHECK (length(trim(reason)) > 0),
  created_at TEXT NOT NULL,
  PRIMARY KEY (scope_kind, scope_id, revision),
  CHECK ((scope_kind = 'DEPLOYMENT' AND scope_id = '')
      OR (scope_kind = 'CAMPAIGN' AND length(trim(scope_id)) > 0))
);

INSERT INTO agent_tool_grant_policy_revisions_w6
  (scope_kind,scope_id,revision,enabled,trusted_sources_json,
   auto_grant_classes_json,owner_grant_classes_json,max_grants_per_attempt,
   grant_ttl_secs,max_ttl_secs,max_replans_before_escalation,on_missing_tool,
   source_manifest_json,created_by,reason,created_at)
SELECT scope_kind,scope_id,revision,enabled,trusted_sources_json,
       auto_grant_classes_json,owner_grant_classes_json,NULL,
       grant_ttl_secs,max_ttl_secs,NULL,on_missing_tool,
       json_set(
         source_manifest_json,
         '$.maxGrantsPerAttempt','SEEDED_DEFAULT',
         '$.maxReplansBeforeEscalation','SEEDED_DEFAULT'
       ),
       created_by,reason,created_at
FROM agent_tool_grant_policy_revisions;

DROP TABLE agent_tool_grant_policy_revisions;
ALTER TABLE agent_tool_grant_policy_revisions_w6 RENAME TO agent_tool_grant_policy_revisions;

CREATE TABLE agent_tool_grant_policy_heads (
  scope_kind TEXT NOT NULL CHECK (scope_kind IN ('DEPLOYMENT','CAMPAIGN')),
  scope_id TEXT NOT NULL DEFAULT '',
  current_revision INTEGER NOT NULL CHECK (current_revision > 0),
  default_revision INTEGER NOT NULL CHECK (default_revision > 0),
  updated_at TEXT NOT NULL,
  PRIMARY KEY (scope_kind, scope_id),
  FOREIGN KEY (scope_kind, scope_id, current_revision)
    REFERENCES agent_tool_grant_policy_revisions(scope_kind, scope_id, revision),
  FOREIGN KEY (scope_kind, scope_id, default_revision)
    REFERENCES agent_tool_grant_policy_revisions(scope_kind, scope_id, revision),
  CHECK ((scope_kind = 'DEPLOYMENT' AND scope_id = '')
      OR (scope_kind = 'CAMPAIGN' AND length(trim(scope_id)) > 0))
);
INSERT INTO agent_tool_grant_policy_heads
  (scope_kind,scope_id,current_revision,default_revision,updated_at)
SELECT scope_kind,scope_id,current_revision,default_revision,updated_at
FROM agent_tool_grant_policy_heads_w6;
DROP TABLE agent_tool_grant_policy_heads_w6;

CREATE TRIGGER agent_tool_grant_policy_revisions_immutable_update
BEFORE UPDATE ON agent_tool_grant_policy_revisions
BEGIN SELECT RAISE(ABORT, 'agent tool acquisition policy revisions are immutable'); END;
CREATE TRIGGER agent_tool_grant_policy_revisions_immutable_delete
BEFORE DELETE ON agent_tool_grant_policy_revisions
BEGIN SELECT RAISE(ABORT, 'agent tool acquisition policy revisions are never deleted'); END;


