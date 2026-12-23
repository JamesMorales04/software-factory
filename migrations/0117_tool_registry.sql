-- ADR-0051 W3: data-driven tool registry/catalog and ordinary workspace tools.
--
-- The catalog entries remain the persisted trusted tool registry. Every entry
-- now declares its bounded handler kind and scope requirement; custom ids are
-- accepted only with a supported kind and canonical validation contract. The
-- canonical schemas below are the code-owned W3 contracts.

ALTER TABLE agent_tool_catalog_entries
  ADD COLUMN tool_kind TEXT NOT NULL DEFAULT 'READ_FILE'
  CHECK (tool_kind IN (
    'READ_FILE','LIST_DIR','GREP','WRITE_FILE','PATCH_FILE','DELETE_FILE',
    'RENAME_FILE','RUN_COMMAND','GATEWAY_CALL','MCP_TOOL'
  ));

ALTER TABLE agent_tool_catalog_entries
  ADD COLUMN scope_requirement TEXT NOT NULL DEFAULT 'PATH'
  CHECK (scope_requirement IN ('PATH','RENAME_PATHS','ARGV','NONE'));

DROP TRIGGER agent_tool_catalog_entries_immutable_update;

UPDATE agent_tool_catalog_entries
SET tool_kind='READ_FILE', scope_requirement='PATH',
    schema_json='{"additionalProperties":false,"properties":{"path":{"maxLength":1000,"minLength":1,"type":"string"}},"required":["path"],"type":"object"}',
    schema_sha256='d555ea129e3f6928edc30b6cbc5646a0848a29d2b4285cd2281d8cb45cf6f4f3'
WHERE tool_id='read_file';

UPDATE agent_tool_catalog_entries
SET tool_kind='WRITE_FILE', scope_requirement='PATH',
    schema_json='{"additionalProperties":false,"properties":{"content":{"type":"string"},"path":{"maxLength":1000,"minLength":1,"type":"string"}},"required":["path","content"],"type":"object"}',
    schema_sha256='267156af12aa4c61eee9550ef713ba212bf9988edeef2b88fd88269868363e06'
WHERE tool_id='write_file';

UPDATE agent_tool_catalog_entries
SET tool_kind='RUN_COMMAND', scope_requirement='ARGV',
    schema_json='{"additionalProperties":false,"properties":{"argv":{"items":{"type":"string"},"minItems":1,"type":"array"},"timeout_secs":{"maximum":300,"minimum":1,"type":"integer"}},"required":["argv"],"type":"object"}',
    schema_sha256='b0b967b6e139a68afb588052b93332474dc1c22a88e76de20d26579398c45a27'
WHERE tool_id IN ('run_command','exec');

UPDATE agent_tool_catalog_entries
SET tool_kind='MCP_TOOL', scope_requirement='NONE'
WHERE source_id IN ('context7','playwright','github-read');

INSERT INTO agent_tool_catalog_entries
  (tool_id,source_id,capability_class,read_only,side_effects,tool_kind,
   scope_requirement,schema_json,schema_sha256,default_scope_json,roles_json,
   enabled,registered_by,registered_at)
VALUES
  ('list_dir','workspace','READ_REPOSITORY',1,0,'LIST_DIR','PATH',
   '{"additionalProperties":false,"properties":{"path":{"maxLength":1000,"minLength":1,"type":"string"}},"required":["path"],"type":"object"}',
   'd555ea129e3f6928edc30b6cbc5646a0848a29d2b4285cd2281d8cb45cf6f4f3',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["lead","planner","explorer","implementer","repairer","reviewer_functional","reviewer_architecture","reviewer_code_quality","reviewer_security","reviewer_testing","reviewer_operability"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('grep','workspace','READ_REPOSITORY',1,0,'GREP','PATH',
   '{"additionalProperties":false,"properties":{"path":{"maxLength":1000,"minLength":1,"type":"string"},"query":{"maxLength":200,"minLength":1,"type":"string"}},"required":["path","query"],"type":"object"}',
   'b15f08f3cb02e6039d96b2504b354bf3363cd1c503c2db980636927823860d25',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["lead","planner","explorer","implementer","repairer","reviewer_functional","reviewer_architecture","reviewer_code_quality","reviewer_security","reviewer_testing","reviewer_operability"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('patch_file','workspace','WRITE_SCOPED',0,1,'PATCH_FILE','PATH',
   '{"additionalProperties":false,"properties":{"edits":{"items":{"additionalProperties":false,"properties":{"new_text":{"type":"string"},"old_text":{"minLength":1,"type":"string"}},"required":["old_text","new_text"],"type":"object"},"maxItems":64,"minItems":1,"type":"array"},"path":{"maxLength":1000,"minLength":1,"type":"string"}},"required":["path","edits"],"type":"object"}',
   '3088f6e8361daa94057e3a738361852902f7a6a1f4a9deb6e7503b84958c79b0',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('delete_file','workspace','WRITE_SCOPED',0,1,'DELETE_FILE','PATH',
   '{"additionalProperties":false,"properties":{"path":{"maxLength":1000,"minLength":1,"type":"string"}},"required":["path"],"type":"object"}',
   'd555ea129e3f6928edc30b6cbc5646a0848a29d2b4285cd2281d8cb45cf6f4f3',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('rename_file','workspace','WRITE_SCOPED',0,1,'RENAME_FILE','RENAME_PATHS',
   '{"additionalProperties":false,"properties":{"from":{"maxLength":1000,"minLength":1,"type":"string"},"to":{"maxLength":1000,"minLength":1,"type":"string"}},"required":["from","to"],"type":"object"}',
   'd970e71e647945f0a85e3b0b308b3ffb8e57a0ff8bd89a84f8170508da12c4ab',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now'));

CREATE TRIGGER agent_tool_catalog_entries_immutable_update
BEFORE UPDATE ON agent_tool_catalog_entries
BEGIN SELECT RAISE(ABORT, 'agent tool catalog entries are immutable'); END;

-- Ordinary workspace tools (read/list/grep/write/patch/delete/rename plus
-- frozen commands) exceed the original eight-grant deployment default on one
-- attempt. Raise the technical safety ceiling to the new built-in default 32
-- as an audited immutable revision; no Owner productivity cap is introduced.
INSERT INTO agent_tool_grant_policy_revisions
  (scope_kind,scope_id,revision,enabled,trusted_sources_json,
   auto_grant_classes_json,owner_grant_classes_json,max_grants_per_attempt,
   grant_ttl_secs,max_ttl_secs,max_replans_before_escalation,on_missing_tool,
   source_manifest_json,created_by,reason,created_at)
SELECT scope_kind,scope_id,2,enabled,trusted_sources_json,
       auto_grant_classes_json,owner_grant_classes_json,32,
       grant_ttl_secs,max_ttl_secs,max_replans_before_escalation,on_missing_tool,
       source_manifest_json,created_by,
       'W3 ordinary workspace tool pack raises the technical grant ceiling',
       created_at
FROM agent_tool_grant_policy_revisions
WHERE scope_kind='DEPLOYMENT' AND scope_id='' AND revision=1;

UPDATE agent_tool_grant_policy_heads
SET current_revision=2,default_revision=2,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
WHERE scope_kind='DEPLOYMENT' AND scope_id='';
