-- S2d: tool acquisition policy, trusted catalog and temporary grants.
--
-- Core is the only issuer. A model may propose a need but never writes a
-- policy, trusts a source, mints a grant or widens a grant scope. 0108 is new;
-- 0094-0107 are not rewritten.

CREATE TABLE agent_tool_grant_policy_revisions (
  scope_kind TEXT NOT NULL CHECK (scope_kind IN ('DEPLOYMENT','CAMPAIGN')),
  scope_id TEXT NOT NULL DEFAULT '',
  revision INTEGER NOT NULL CHECK (revision > 0),
  enabled INTEGER NOT NULL CHECK (enabled IN (0,1)),
  trusted_sources_json TEXT NOT NULL CHECK (json_valid(trusted_sources_json)),
  auto_grant_classes_json TEXT NOT NULL CHECK (json_valid(auto_grant_classes_json)),
  owner_grant_classes_json TEXT NOT NULL CHECK (json_valid(owner_grant_classes_json)),
  max_grants_per_attempt INTEGER NOT NULL
    CHECK (max_grants_per_attempt BETWEEN 1 AND 64),
  grant_ttl_secs INTEGER NOT NULL CHECK (grant_ttl_secs > 0),
  max_ttl_secs INTEGER NOT NULL
    CHECK (max_ttl_secs >= grant_ttl_secs AND max_ttl_secs <= 86400),
  max_replans_before_escalation INTEGER NOT NULL
    CHECK (max_replans_before_escalation BETWEEN 0 AND 10),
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

CREATE TRIGGER agent_tool_grant_policy_revisions_immutable_update
BEFORE UPDATE ON agent_tool_grant_policy_revisions
BEGIN SELECT RAISE(ABORT, 'agent tool acquisition policy revisions are immutable'); END;
CREATE TRIGGER agent_tool_grant_policy_revisions_immutable_delete
BEFORE DELETE ON agent_tool_grant_policy_revisions
BEGIN SELECT RAISE(ABORT, 'agent tool acquisition policy revisions are never deleted'); END;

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

CREATE TABLE agent_tool_grant_policy_audit (
  audit_id TEXT PRIMARY KEY,
  scope_kind TEXT NOT NULL CHECK (scope_kind IN ('DEPLOYMENT','CAMPAIGN')),
  scope_id TEXT NOT NULL DEFAULT '',
  revision INTEGER NOT NULL CHECK (revision > 0),
  action TEXT NOT NULL CHECK (action IN ('PUT','RESET')),
  actor TEXT NOT NULL CHECK (length(trim(actor)) > 0),
  reason TEXT NOT NULL CHECK (length(trim(reason)) > 0),
  created_at TEXT NOT NULL
);
CREATE TRIGGER agent_tool_grant_policy_audit_immutable
BEFORE UPDATE ON agent_tool_grant_policy_audit
BEGIN SELECT RAISE(ABORT, 'agent tool policy audit is append-only'); END;
CREATE TRIGGER agent_tool_grant_policy_audit_no_delete
BEFORE DELETE ON agent_tool_grant_policy_audit
BEGIN SELECT RAISE(ABORT, 'agent tool policy audit is append-only'); END;

CREATE TABLE agent_tool_catalog_sources (
  source_id TEXT PRIMARY KEY CHECK (length(trim(source_id)) BETWEEN 1 AND 64),
  source_kind TEXT NOT NULL CHECK (source_kind IN ('CORE','ADAPTER','MCP_SERVER')),
  display_name TEXT NOT NULL CHECK (length(trim(display_name)) BETWEEN 1 AND 128),
  source_uri TEXT NOT NULL DEFAULT '',
  trusted INTEGER NOT NULL CHECK (trusted IN (0,1)),
  revision INTEGER NOT NULL CHECK (revision > 0),
  registered_by TEXT NOT NULL CHECK (length(trim(registered_by)) > 0),
  registered_at TEXT NOT NULL,
  reason TEXT NOT NULL CHECK (length(trim(reason)) > 0)
);

CREATE TRIGGER agent_tool_catalog_sources_identity_immutable
BEFORE UPDATE ON agent_tool_catalog_sources
WHEN OLD.source_id <> NEW.source_id
  OR OLD.source_kind <> NEW.source_kind
  OR OLD.display_name <> NEW.display_name
  OR OLD.source_uri <> NEW.source_uri
  OR OLD.registered_by <> NEW.registered_by
  OR OLD.registered_at <> NEW.registered_at
  OR OLD.reason <> NEW.reason
BEGIN SELECT RAISE(ABORT, 'agent tool catalog source identity is immutable'); END;
CREATE TRIGGER agent_tool_catalog_sources_trust_forward_only
BEFORE UPDATE ON agent_tool_catalog_sources
WHEN OLD.trusted = 1 AND NEW.trusted = 0
BEGIN SELECT RAISE(ABORT, 'agent tool catalog trust cannot be withdrawn'); END;
CREATE TRIGGER agent_tool_catalog_sources_no_delete
BEFORE DELETE ON agent_tool_catalog_sources
BEGIN SELECT RAISE(ABORT, 'agent tool catalog sources are never deleted'); END;

CREATE TABLE agent_tool_catalog_entries (
  tool_id TEXT PRIMARY KEY CHECK (length(trim(tool_id)) BETWEEN 1 AND 128),
  source_id TEXT NOT NULL REFERENCES agent_tool_catalog_sources(source_id)
    ON DELETE RESTRICT,
  capability_class TEXT NOT NULL CHECK (capability_class IN (
    'READ_REPOSITORY','WRITE_SCOPED','EXECUTE_FROZEN','EXECUTE_ARBITRARY',
    'MCP_READONLY','NETWORK','SECRETS','NEW_MCP_SERVER','EXTERNAL_SIDE_EFFECT')),
  read_only INTEGER NOT NULL CHECK (read_only IN (0,1)),
  side_effects INTEGER NOT NULL CHECK (side_effects IN (0,1)),
  schema_json TEXT NOT NULL CHECK (json_valid(schema_json)),
  schema_sha256 TEXT NOT NULL
    CHECK (length(schema_sha256) = 64 AND schema_sha256 NOT GLOB '*[^0-9a-f]*'),
  default_scope_json TEXT NOT NULL CHECK (json_valid(default_scope_json)),
  roles_json TEXT NOT NULL CHECK (json_valid(roles_json)),
  enabled INTEGER NOT NULL CHECK (enabled IN (0,1)),
  registered_by TEXT NOT NULL CHECK (length(trim(registered_by)) > 0),
  registered_at TEXT NOT NULL
);

CREATE TRIGGER agent_tool_catalog_entries_immutable_update
BEFORE UPDATE ON agent_tool_catalog_entries
BEGIN SELECT RAISE(ABORT, 'agent tool catalog entries are immutable'); END;
CREATE TRIGGER agent_tool_catalog_entries_no_delete
BEFORE DELETE ON agent_tool_catalog_entries
BEGIN SELECT RAISE(ABORT, 'agent tool catalog entries are never deleted'); END;

CREATE TABLE agent_tool_catalog_audit (
  audit_id TEXT PRIMARY KEY,
  source_id TEXT NOT NULL,
  tool_id TEXT,
  action TEXT NOT NULL CHECK (action IN ('REGISTER_SOURCE','TRUST_SOURCE','REGISTER_TOOL')),
  actor TEXT NOT NULL CHECK (length(trim(actor)) > 0),
  reason TEXT NOT NULL CHECK (length(trim(reason)) > 0),
  created_at TEXT NOT NULL
);
CREATE TRIGGER agent_tool_catalog_audit_immutable
BEFORE UPDATE ON agent_tool_catalog_audit
BEGIN SELECT RAISE(ABORT, 'agent tool catalog audit is append-only'); END;
CREATE TRIGGER agent_tool_catalog_audit_no_delete
BEFORE DELETE ON agent_tool_catalog_audit
BEGIN SELECT RAISE(ABORT, 'agent tool catalog audit is append-only'); END;

CREATE TABLE agent_tool_grants (
  grant_id TEXT PRIMARY KEY,
  campaign_id TEXT NOT NULL REFERENCES campaigns(id) ON DELETE RESTRICT,
  operation_id TEXT NOT NULL DEFAULT '',
  role TEXT NOT NULL CHECK (length(trim(role)) > 0),
  session_id TEXT NOT NULL DEFAULT '',
  attempt_id TEXT NOT NULL DEFAULT '',
  work_unit_id TEXT,
  tool_id TEXT NOT NULL REFERENCES agent_tool_catalog_entries(tool_id)
    ON DELETE RESTRICT,
  source_id TEXT NOT NULL REFERENCES agent_tool_catalog_sources(source_id)
    ON DELETE RESTRICT,
  capability_class TEXT NOT NULL CHECK (capability_class IN (
    'READ_REPOSITORY','WRITE_SCOPED','EXECUTE_FROZEN','EXECUTE_ARBITRARY',
    'MCP_READONLY','NETWORK','SECRETS','NEW_MCP_SERVER','EXTERNAL_SIDE_EFFECT')),
  scope_json TEXT NOT NULL CHECK (json_valid(scope_json)),
  policy_revision INTEGER NOT NULL CHECK (policy_revision > 0),
  issued_by TEXT NOT NULL CHECK (issued_by = 'CORE'),
  issued_at TEXT NOT NULL,
  expires_at TEXT NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  state TEXT NOT NULL
    CHECK (state IN ('ACTIVE','CONSUMED','EXPIRED','REVOKED')),
  request_id TEXT,
  owner_request_id TEXT,
  consumed_at TEXT,
  revoked_at TEXT,
  revoke_reason TEXT,
  grant_sha256 TEXT NOT NULL
    CHECK (length(grant_sha256) = 64 AND grant_sha256 NOT GLOB '*[^0-9a-f]*')
);

CREATE UNIQUE INDEX agent_tool_grants_one_active_per_attempt_tool_idx
  ON agent_tool_grants(attempt_id, tool_id)
  WHERE state = 'ACTIVE' AND attempt_id <> '';
CREATE INDEX agent_tool_grants_attempt_idx
  ON agent_tool_grants(attempt_id, state, expires_at_ms);
CREATE INDEX agent_tool_grants_campaign_idx
  ON agent_tool_grants(campaign_id, state);

CREATE TRIGGER agent_tool_grants_identity_immutable
BEFORE UPDATE ON agent_tool_grants
WHEN OLD.grant_id <> NEW.grant_id
  OR OLD.campaign_id <> NEW.campaign_id
  OR OLD.operation_id <> NEW.operation_id
  OR OLD.role <> NEW.role
  OR OLD.session_id <> NEW.session_id
  OR OLD.attempt_id <> NEW.attempt_id
  OR OLD.work_unit_id IS NOT NEW.work_unit_id
  OR OLD.tool_id <> NEW.tool_id
  OR OLD.source_id <> NEW.source_id
  OR OLD.capability_class <> NEW.capability_class
  OR OLD.scope_json <> NEW.scope_json
  OR OLD.policy_revision <> NEW.policy_revision
  OR OLD.issued_by <> NEW.issued_by
  OR OLD.issued_at <> NEW.issued_at
  OR OLD.expires_at <> NEW.expires_at
  OR OLD.expires_at_ms <> NEW.expires_at_ms
  OR OLD.request_id IS NOT NEW.request_id
  OR OLD.owner_request_id IS NOT NEW.owner_request_id
  OR OLD.grant_sha256 <> NEW.grant_sha256
BEGIN SELECT RAISE(ABORT, 'agent tool grant identity is immutable'); END;

CREATE TRIGGER agent_tool_grants_state_transition
BEFORE UPDATE ON agent_tool_grants
WHEN OLD.state <> NEW.state
  AND NOT (OLD.state = 'ACTIVE'
           AND NEW.state IN ('CONSUMED','EXPIRED','REVOKED'))
BEGIN SELECT RAISE(ABORT, 'agent tool grant state transition is invalid'); END;

CREATE TRIGGER agent_tool_grants_transition_fields
BEFORE UPDATE ON agent_tool_grants
WHEN (NEW.state = 'CONSUMED' AND NEW.consumed_at IS NULL)
  OR (NEW.state = 'REVOKED' AND (NEW.revoked_at IS NULL OR NEW.revoke_reason IS NULL))
  OR (NEW.state IN ('ACTIVE','EXPIRED')
      AND (NEW.consumed_at IS NOT NULL OR NEW.revoked_at IS NOT NULL
           OR NEW.revoke_reason IS NOT NULL))
  OR (OLD.state <> 'ACTIVE'
      AND (NEW.consumed_at IS NOT OLD.consumed_at
           OR NEW.revoked_at IS NOT OLD.revoked_at
           OR NEW.revoke_reason IS NOT OLD.revoke_reason))
BEGIN SELECT RAISE(ABORT, 'agent tool grant transition fields are invalid'); END;

CREATE TABLE agent_tool_grant_audit (
  audit_id TEXT PRIMARY KEY,
  grant_id TEXT NOT NULL,
  action TEXT NOT NULL
    CHECK (action IN ('ISSUE','CONSUME','REVOKE','EXPIRE','DENY','GATEWAY_CALL')),
  actor TEXT NOT NULL CHECK (length(trim(actor)) > 0),
  reason TEXT NOT NULL CHECK (length(trim(reason)) > 0),
  created_at TEXT NOT NULL
);
CREATE INDEX agent_tool_grant_audit_grant_idx
  ON agent_tool_grant_audit(grant_id, created_at);
CREATE TRIGGER agent_tool_grant_audit_immutable
BEFORE UPDATE ON agent_tool_grant_audit
BEGIN SELECT RAISE(ABORT, 'agent tool grant audit is append-only'); END;
CREATE TRIGGER agent_tool_grant_audit_no_delete
BEFORE DELETE ON agent_tool_grant_audit
BEGIN SELECT RAISE(ABORT, 'agent tool grant audit is append-only'); END;

CREATE TABLE agent_tool_requests (
  request_id TEXT PRIMARY KEY,
  campaign_id TEXT NOT NULL REFERENCES campaigns(id) ON DELETE RESTRICT,
  operation_id TEXT NOT NULL DEFAULT '',
  role TEXT NOT NULL CHECK (length(trim(role)) > 0),
  session_id TEXT NOT NULL DEFAULT '',
  attempt_id TEXT NOT NULL DEFAULT '',
  work_unit_id TEXT,
  tool_id TEXT,
  capability_class TEXT CHECK (capability_class IS NULL OR capability_class IN (
    'READ_REPOSITORY','WRITE_SCOPED','EXECUTE_FROZEN','EXECUTE_ARBITRARY',
    'MCP_READONLY','NETWORK','SECRETS','NEW_MCP_SERVER','EXTERNAL_SIDE_EFFECT')),
  requested_scope_json TEXT NOT NULL CHECK (json_valid(requested_scope_json)),
  request_key TEXT NOT NULL CHECK (length(trim(request_key)) > 0),
  reason TEXT NOT NULL CHECK (length(trim(reason)) > 0),
  reason_code TEXT NOT NULL CHECK (length(trim(reason_code)) > 0),
  state TEXT NOT NULL CHECK (state IN (
    'REPLAN_REQUIRED','AUTO_GRANTED','OWNER_PENDING','ESCALATED',
    'BLOCKED','RESOLVED','DENIED')),
  replan_count INTEGER NOT NULL CHECK (replan_count >= 0),
  policy_revision INTEGER NOT NULL CHECK (policy_revision > 0),
  grant_id TEXT,
  owner_request_id TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  CHECK (tool_id IS NOT NULL OR capability_class IS NOT NULL)
);
CREATE UNIQUE INDEX agent_tool_requests_scope_key_idx
  ON agent_tool_requests(campaign_id, attempt_id, session_id, request_key);

CREATE TRIGGER agent_tool_requests_identity_immutable
BEFORE UPDATE ON agent_tool_requests
WHEN OLD.request_id <> NEW.request_id
  OR OLD.campaign_id <> NEW.campaign_id
  OR OLD.operation_id <> NEW.operation_id
  OR OLD.role <> NEW.role
  OR OLD.session_id <> NEW.session_id
  OR OLD.attempt_id <> NEW.attempt_id
  OR OLD.work_unit_id IS NOT NEW.work_unit_id
  OR OLD.tool_id IS NOT NEW.tool_id
  OR OLD.capability_class IS NOT NEW.capability_class
  OR OLD.requested_scope_json <> NEW.requested_scope_json
  OR OLD.request_key <> NEW.request_key
  OR OLD.reason <> NEW.reason
  OR OLD.policy_revision <> NEW.policy_revision
  OR OLD.created_at <> NEW.created_at
BEGIN SELECT RAISE(ABORT, 'agent tool request identity is immutable'); END;
CREATE TRIGGER agent_tool_requests_replan_monotonic
BEFORE UPDATE ON agent_tool_requests
WHEN NEW.replan_count < OLD.replan_count
BEGIN SELECT RAISE(ABORT, 'agent tool request replan count is monotonic'); END;

CREATE TABLE agent_tool_owner_requests (
  owner_request_id TEXT PRIMARY KEY,
  request_id TEXT NOT NULL UNIQUE REFERENCES agent_tool_requests(request_id)
    ON DELETE RESTRICT,
  campaign_id TEXT NOT NULL REFERENCES campaigns(id) ON DELETE RESTRICT,
  tool_id TEXT,
  capability_class TEXT CHECK (capability_class IS NULL OR capability_class IN (
    'READ_REPOSITORY','WRITE_SCOPED','EXECUTE_FROZEN','EXECUTE_ARBITRARY',
    'MCP_READONLY','NETWORK','SECRETS','NEW_MCP_SERVER','EXTERNAL_SIDE_EFFECT')),
  requested_scope_json TEXT NOT NULL CHECK (json_valid(requested_scope_json)),
  policy_revision INTEGER NOT NULL CHECK (policy_revision > 0),
  state TEXT NOT NULL CHECK (state IN ('PENDING','APPROVED','DENIED','EXPIRED')),
  decided_by TEXT,
  decided_at TEXT,
  decision_reason TEXT,
  created_at TEXT NOT NULL,
  expires_at TEXT NOT NULL,
  CHECK (tool_id IS NOT NULL OR capability_class IS NOT NULL)
);

CREATE TRIGGER agent_tool_owner_requests_identity_immutable
BEFORE UPDATE ON agent_tool_owner_requests
WHEN OLD.owner_request_id <> NEW.owner_request_id
  OR OLD.request_id <> NEW.request_id
  OR OLD.campaign_id <> NEW.campaign_id
  OR OLD.tool_id IS NOT NEW.tool_id
  OR OLD.capability_class IS NOT NEW.capability_class
  OR OLD.requested_scope_json <> NEW.requested_scope_json
  OR OLD.policy_revision <> NEW.policy_revision
  OR OLD.created_at <> NEW.created_at
  OR OLD.expires_at <> NEW.expires_at
BEGIN SELECT RAISE(ABORT, 'agent tool Owner request identity is immutable'); END;
CREATE TRIGGER agent_tool_owner_requests_decide_once
BEFORE UPDATE ON agent_tool_owner_requests
WHEN OLD.state <> 'PENDING'
BEGIN SELECT RAISE(ABORT, 'agent tool Owner request is already decided'); END;
CREATE TRIGGER agent_tool_owner_requests_decision_fields
BEFORE UPDATE ON agent_tool_owner_requests
WHEN NEW.state IN ('APPROVED','DENIED')
  AND (NEW.decided_by IS NULL OR NEW.decided_at IS NULL OR NEW.decision_reason IS NULL)
BEGIN SELECT RAISE(ABORT, 'agent tool Owner decision fields are required'); END;

INSERT INTO agent_tool_grant_policy_revisions
  (scope_kind,scope_id,revision,enabled,trusted_sources_json,
   auto_grant_classes_json,owner_grant_classes_json,max_grants_per_attempt,
   grant_ttl_secs,max_ttl_secs,max_replans_before_escalation,on_missing_tool,
   source_manifest_json,created_by,reason,created_at)
VALUES
  ('DEPLOYMENT','',1,1,
   '["core","context7","github-read","playwright","workspace"]',
   '["READ_REPOSITORY","WRITE_SCOPED","EXECUTE_FROZEN","MCP_READONLY","NEW_MCP_SERVER","EXTERNAL_SIDE_EFFECT"]',
   '["NETWORK","SECRETS","EXECUTE_ARBITRARY"]',
   8,900,3600,2,'AUTO_GRANT_THEN_REPLAN',
   json('{
     "enabled":"SEEDED_DEFAULT",
     "trustedSources":"SEEDED_DEFAULT",
     "autoGrantClasses":"SEEDED_DEFAULT",
     "ownerGrantClasses":"SEEDED_DEFAULT",
     "maxGrantsPerAttempt":"SEEDED_DEFAULT",
     "grantTtlSecs":"SEEDED_DEFAULT",
     "maxTtlSecs":"SEEDED_DEFAULT",
     "maxReplansBeforeEscalation":"SEEDED_DEFAULT",
     "onMissingTool":"SEEDED_DEFAULT"
   }'),
   'core-migration','ADR-0050 explicit acquisition policy; only NETWORK and SECRETS stay Owner-granted',
   strftime('%Y-%m-%dT%H:%M:%fZ','now'));

INSERT INTO agent_tool_grant_policy_heads
  (scope_kind,scope_id,current_revision,default_revision,updated_at)
VALUES ('DEPLOYMENT','',1,1,strftime('%Y-%m-%dT%H:%M:%fZ','now'));

INSERT INTO agent_tool_catalog_sources
  (source_id,source_kind,display_name,source_uri,trusted,revision,
   registered_by,registered_at,reason)
VALUES
  ('core','CORE','Core tool gateway','',1,1,'core-migration',
   strftime('%Y-%m-%dT%H:%M:%fZ','now'),'Core-mediated execution boundary'),
  ('workspace','ADAPTER','Worker workspace tools','',1,1,'core-migration',
   strftime('%Y-%m-%dT%H:%M:%fZ','now'),'Bounded lease-scoped workspace tools'),
  ('context7','MCP_SERVER','Context7 documentation MCP','https://mcp.context7.com/mcp',
   1,1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now'),
   'ADR-0044 trusted read-only MCP identity'),
  ('github-read','MCP_SERVER','GitHub read-only MCP',
   'https://api.githubcopilot.com/mcp/readonly',1,1,'core-migration',
   strftime('%Y-%m-%dT%H:%M:%fZ','now'),'ADR-0044 trusted read-only MCP identity'),
  ('playwright','MCP_SERVER','Playwright MCP','',1,1,'core-migration',
   strftime('%Y-%m-%dT%H:%M:%fZ','now'),'ADR-0044 trusted session-local browser MCP');

INSERT INTO agent_tool_catalog_entries
  (tool_id,source_id,capability_class,read_only,side_effects,schema_json,
   schema_sha256,default_scope_json,roles_json,enabled,registered_by,registered_at)
VALUES
  ('read_file','workspace','READ_REPOSITORY',1,0,
   json('{"type":"object","additionalProperties":false,"properties":{"path":{"type":"string"}},"required":["path"]}'),
   '39b714704935190561ed407980480b9a4a0b346b97346e0bff71fb9ace820194',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["lead","planner","explorer","implementer","repairer","reviewer_functional","reviewer_architecture","reviewer_code_quality","reviewer_security","reviewer_testing","reviewer_operability"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('write_file','workspace','WRITE_SCOPED',0,1,
   json('{"type":"object","additionalProperties":false,"properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"]}'),
   '0863ca49d0670920e458e08df8a8547017f99b2f09b02375d0bdf10f53e24a7b',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('run_command','workspace','EXECUTE_FROZEN',0,1,
   json('{"type":"object","additionalProperties":false,"properties":{"argv":{"type":"array","items":{"type":"string"}},"timeoutSecs":{"type":"integer"}},"required":["argv"]}'),
   '7d0bf2026679d3bc7bfac2d9d6f68ec671435b3f362b648b0eababaa21b2580a',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('exec','workspace','EXECUTE_ARBITRARY',0,1,
   json('{"type":"object","additionalProperties":false,"properties":{"argv":{"type":"array","items":{"type":"string"}},"timeoutSecs":{"type":"integer"}},"required":["argv"]}'),
   '7d0bf2026679d3bc7bfac2d9d6f68ec671435b3f362b648b0eababaa21b2580a',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('context7.resolve-library-id','context7','MCP_READONLY',1,0,
   json('{"type":"object","additionalProperties":true}'),
   '82ef96cebaf5fbe16269fd18b0240d78f5b9b90a4155a17eb797115b09148ecf',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer","planner","reviewer_functional","reviewer_architecture","reviewer_code_quality","reviewer_security","reviewer_testing","reviewer_operability"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('context7.query-docs','context7','MCP_READONLY',1,0,
   json('{"type":"object","additionalProperties":true}'),
   '82ef96cebaf5fbe16269fd18b0240d78f5b9b90a4155a17eb797115b09148ecf',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer","planner","reviewer_functional","reviewer_architecture","reviewer_code_quality","reviewer_security","reviewer_testing","reviewer_operability"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('playwright.browser_snapshot','playwright','MCP_READONLY',1,0,
   json('{"type":"object","additionalProperties":true}'),
   '82ef96cebaf5fbe16269fd18b0240d78f5b9b90a4155a17eb797115b09148ecf',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer","reviewer_functional","reviewer_architecture","reviewer_code_quality","reviewer_security","reviewer_testing","reviewer_operability"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('playwright.browser_take_screenshot','playwright','MCP_READONLY',1,0,
   json('{"type":"object","additionalProperties":true}'),
   '82ef96cebaf5fbe16269fd18b0240d78f5b9b90a4155a17eb797115b09148ecf',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer","reviewer_functional","reviewer_architecture","reviewer_code_quality","reviewer_security","reviewer_testing","reviewer_operability"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('playwright.browser_close','playwright','MCP_READONLY',0,0,
   json('{"type":"object","additionalProperties":true}'),
   '82ef96cebaf5fbe16269fd18b0240d78f5b9b90a4155a17eb797115b09148ecf',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('github.issue_read','github-read','MCP_READONLY',1,0,
   json('{"type":"object","additionalProperties":true}'),
   '82ef96cebaf5fbe16269fd18b0240d78f5b9b90a4155a17eb797115b09148ecf',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer","reviewer_functional","reviewer_architecture","reviewer_code_quality","reviewer_security","reviewer_testing","reviewer_operability"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('github.pull_request_read','github-read','MCP_READONLY',1,0,
   json('{"type":"object","additionalProperties":true}'),
   '82ef96cebaf5fbe16269fd18b0240d78f5b9b90a4155a17eb797115b09148ecf',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer","reviewer_functional","reviewer_architecture","reviewer_code_quality","reviewer_security","reviewer_testing","reviewer_operability"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  ('github.get_file_contents','github-read','MCP_READONLY',1,0,
   json('{"type":"object","additionalProperties":true}'),
   '82ef96cebaf5fbe16269fd18b0240d78f5b9b90a4155a17eb797115b09148ecf',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer","reviewer_functional","reviewer_architecture","reviewer_code_quality","reviewer_security","reviewer_testing","reviewer_operability"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now'));
