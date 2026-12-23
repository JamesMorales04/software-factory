-- ADR-0051 W5: mutable environment head + immutable revisions + install_tool.
--
-- EnvironmentSpec rows stay immutable. The active environment for an
-- Action/Campaign is an `environment_heads` pointer to one append-only
-- `environment_revisions` row. Installing a tool creates a new revision and
-- atomically advances the head with CAS; failures leave the previous revision
-- and all receipts untouched.

ALTER TABLE project_configs
  ADD COLUMN environment_dynamic_tools_json TEXT NOT NULL
  DEFAULT '{"enabled":true,"autoInstall":true,"licensePolicy":"project","maxToolInstalls":null}';

-- W5 tool catalog kind: INSTALL_TOOL. SQLite cannot alter a CHECK constraint,
-- so rebuild the trusted catalog (and the grant table that references it)
-- without changing eligible rows.
DROP TRIGGER IF EXISTS agent_tool_catalog_entries_immutable_update;
DROP TRIGGER IF EXISTS agent_tool_catalog_entries_no_delete;
DROP TRIGGER IF EXISTS agent_tool_grants_identity_immutable;
DROP TRIGGER IF EXISTS agent_tool_grants_state_transition;
DROP TRIGGER IF EXISTS agent_tool_grants_transition_fields;

CREATE TABLE agent_tool_catalog_entries_w5 (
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
  registered_at TEXT NOT NULL,
  tool_kind TEXT NOT NULL DEFAULT 'READ_FILE'
    CHECK (tool_kind IN (
      'READ_FILE','LIST_DIR','GREP','WRITE_FILE','PATCH_FILE','DELETE_FILE',
      'RENAME_FILE','RUN_COMMAND','INSTALL_TOOL','GATEWAY_CALL','MCP_TOOL'
    )),
  scope_requirement TEXT NOT NULL DEFAULT 'PATH'
    CHECK (scope_requirement IN ('PATH','RENAME_PATHS','ARGV','NONE'))
);

INSERT INTO agent_tool_catalog_entries_w5
  (tool_id,source_id,capability_class,read_only,side_effects,schema_json,
   schema_sha256,default_scope_json,roles_json,enabled,registered_by,registered_at,
   tool_kind,scope_requirement)
SELECT tool_id,source_id,capability_class,read_only,side_effects,schema_json,
       schema_sha256,default_scope_json,roles_json,enabled,registered_by,registered_at,
       tool_kind,scope_requirement
FROM agent_tool_catalog_entries;

INSERT INTO agent_tool_catalog_entries_w5
  (tool_id,source_id,capability_class,read_only,side_effects,schema_json,
   schema_sha256,default_scope_json,roles_json,enabled,registered_by,registered_at,
   tool_kind,scope_requirement)
VALUES
  ('install_tool','workspace','EXECUTE_FROZEN',0,1,
   '{"additionalProperties":false,"properties":{"attr":{"maxLength":128,"minLength":1,"type":"string"},"package":{"maxLength":128,"minLength":1,"type":"string"},"reason":{"maxLength":500,"minLength":1,"type":"string"},"version":{"maxLength":64,"minLength":1,"type":"string"}},"required":["package"],"type":"object"}',
   '57e59cda03fdb9aee29e57d5845e1a3e5e79cbff6ecb4b928dd6541e8e3baf62',
   '{"paths":[],"argv":[],"urls":[],"leaseId":null,"network":false}',
   '["implementer","repairer"]',
   1,'core-migration',strftime('%Y-%m-%dT%H:%M:%fZ','now'),
   'INSTALL_TOOL','NONE');

CREATE TABLE agent_tool_grants_w5 (
  grant_id TEXT PRIMARY KEY,
  campaign_id TEXT NOT NULL REFERENCES campaigns(id) ON DELETE RESTRICT,
  operation_id TEXT NOT NULL DEFAULT '',
  role TEXT NOT NULL CHECK (length(trim(role)) > 0),
  session_id TEXT NOT NULL DEFAULT '',
  attempt_id TEXT NOT NULL DEFAULT '',
  work_unit_id TEXT,
  tool_id TEXT NOT NULL REFERENCES agent_tool_catalog_entries_w5(tool_id)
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

INSERT INTO agent_tool_grants_w5
  (grant_id,campaign_id,operation_id,role,session_id,attempt_id,work_unit_id,
   tool_id,source_id,capability_class,scope_json,policy_revision,issued_by,issued_at,
   expires_at,expires_at_ms,state,request_id,owner_request_id,consumed_at,revoked_at,
   revoke_reason,grant_sha256)
SELECT grant_id,campaign_id,operation_id,role,session_id,attempt_id,work_unit_id,
       tool_id,source_id,capability_class,scope_json,policy_revision,issued_by,issued_at,
       expires_at,expires_at_ms,state,request_id,owner_request_id,consumed_at,revoked_at,
       revoke_reason,grant_sha256
FROM agent_tool_grants;

DROP TABLE agent_tool_grants;
DROP TABLE agent_tool_catalog_entries;
ALTER TABLE agent_tool_catalog_entries_w5 RENAME TO agent_tool_catalog_entries;
ALTER TABLE agent_tool_grants_w5 RENAME TO agent_tool_grants;

CREATE UNIQUE INDEX agent_tool_grants_one_active_per_attempt_tool_idx
  ON agent_tool_grants(attempt_id, tool_id)
  WHERE state = 'ACTIVE' AND attempt_id <> '';
CREATE INDEX agent_tool_grants_attempt_idx
  ON agent_tool_grants(attempt_id, state, expires_at_ms);
CREATE INDEX agent_tool_grants_campaign_idx
  ON agent_tool_grants(campaign_id, state);

CREATE TRIGGER agent_tool_catalog_entries_immutable_update
BEFORE UPDATE ON agent_tool_catalog_entries
BEGIN SELECT RAISE(ABORT, 'agent tool catalog entries are immutable'); END;
CREATE TRIGGER agent_tool_catalog_entries_no_delete
BEFORE DELETE ON agent_tool_catalog_entries
BEGIN SELECT RAISE(ABORT, 'agent tool catalog entries are never deleted'); END;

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

CREATE TABLE environment_heads (
  scope_kind TEXT NOT NULL CHECK (scope_kind IN ('ACTION','CAMPAIGN')),
  scope_id TEXT NOT NULL CHECK (length(trim(scope_id)) > 0),
  project_id TEXT NOT NULL REFERENCES projects(id),
  action_id TEXT NOT NULL REFERENCES actions(id),
  campaign_id TEXT REFERENCES campaigns(id),
  current_sequence INTEGER NOT NULL CHECK (current_sequence >= 0),
  current_revision_sha256 TEXT NOT NULL
    CHECK (length(current_revision_sha256) = 64
           AND current_revision_sha256 NOT GLOB '*[^0-9a-f]*'),
  updated_at TEXT NOT NULL,
  PRIMARY KEY (scope_kind, scope_id)
);
CREATE INDEX environment_heads_campaign_idx
  ON environment_heads(campaign_id);
CREATE TRIGGER environment_heads_identity_immutable
BEFORE UPDATE ON environment_heads
WHEN OLD.scope_kind <> NEW.scope_kind
  OR OLD.scope_id <> NEW.scope_id
  OR OLD.project_id <> NEW.project_id
  OR OLD.action_id <> NEW.action_id
  OR OLD.campaign_id IS NOT NEW.campaign_id
BEGIN SELECT RAISE(ABORT, 'environment head scope identity is immutable'); END;
CREATE TRIGGER environment_heads_no_delete
BEFORE DELETE ON environment_heads
BEGIN SELECT RAISE(ABORT, 'environment heads are never deleted'); END;

CREATE TABLE environment_revisions (
  id TEXT PRIMARY KEY,
  revision_id TEXT NOT NULL,
  revision_sha256 TEXT NOT NULL UNIQUE
    CHECK (length(revision_sha256) = 64
           AND revision_sha256 NOT GLOB '*[^0-9a-f]*'),
  scope_kind TEXT NOT NULL CHECK (scope_kind IN ('ACTION','CAMPAIGN')),
  scope_id TEXT NOT NULL CHECK (length(trim(scope_id)) > 0),
  project_id TEXT NOT NULL REFERENCES projects(id),
  request_id TEXT REFERENCES intake_requests(id),
  action_id TEXT NOT NULL REFERENCES actions(id),
  campaign_id TEXT REFERENCES campaigns(id),
  seq INTEGER NOT NULL CHECK (seq >= 0),
  parent_revision_sha256 TEXT NOT NULL DEFAULT ''
    CHECK (parent_revision_sha256 = ''
           OR (length(parent_revision_sha256) = 64
               AND parent_revision_sha256 NOT GLOB '*[^0-9a-f]*')),
  base_plan_sha256 TEXT NOT NULL CHECK (length(base_plan_sha256) = 64),
  base_spec_sha256 TEXT NOT NULL CHECK (length(base_spec_sha256) = 64),
  license_policy_json TEXT NOT NULL CHECK (json_valid(license_policy_json)),
  license_policy_sha256 TEXT NOT NULL CHECK (length(license_policy_sha256) = 64),
  license_catalog_sha256 TEXT NOT NULL CHECK (length(license_catalog_sha256) = 64),
  installed_tools_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(installed_tools_json)),
  nix_version TEXT NOT NULL,
  devenv_version TEXT NOT NULL,
  builder_image TEXT NOT NULL,
  builder_image_digest TEXT NOT NULL,
  builder_policy_revision TEXT NOT NULL,
  platform TEXT NOT NULL,
  attestation_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(attestation_json)),
  content_json TEXT NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE (scope_kind, scope_id, seq),
  CHECK ((seq = 0 AND parent_revision_sha256 = '')
         OR (seq > 0 AND length(parent_revision_sha256) = 64))
);
CREATE INDEX environment_revisions_scope_idx
  ON environment_revisions(scope_kind, scope_id, seq DESC);
CREATE INDEX environment_revisions_campaign_idx
  ON environment_revisions(campaign_id, seq DESC);
CREATE TRIGGER environment_revisions_immutable_update
BEFORE UPDATE ON environment_revisions
BEGIN SELECT RAISE(ABORT, 'environment revision is immutable'); END;
CREATE TRIGGER environment_revisions_immutable_delete
BEFORE DELETE ON environment_revisions
BEGIN SELECT RAISE(ABORT, 'environment revision is immutable'); END;

CREATE TABLE environment_tool_installs (
  id TEXT PRIMARY KEY,
  attempt_id TEXT NOT NULL REFERENCES attempts(id),
  call_id TEXT NOT NULL CHECK (length(trim(call_id)) > 0),
  session_record_id TEXT NOT NULL,
  worker_id TEXT NOT NULL,
  generation INTEGER NOT NULL CHECK (generation > 0),
  scope_kind TEXT NOT NULL CHECK (scope_kind IN ('ACTION','CAMPAIGN')),
  scope_id TEXT NOT NULL,
  project_id TEXT NOT NULL REFERENCES projects(id),
  action_id TEXT NOT NULL REFERENCES actions(id),
  campaign_id TEXT REFERENCES campaigns(id),
  base_revision_sha256 TEXT NOT NULL CHECK (length(base_revision_sha256) = 64),
  request_sha256 TEXT NOT NULL CHECK (length(request_sha256) = 64),
  request_json TEXT NOT NULL CHECK (json_valid(request_json)),
  status TEXT NOT NULL CHECK (status IN ('REQUESTED','SUCCEEDED','FAILED')),
  result_revision_sha256 TEXT NOT NULL DEFAULT '',
  result_sequence INTEGER,
  installed_tool_json TEXT NOT NULL DEFAULT '{}',
  error_code TEXT NOT NULL DEFAULT '',
  error_message TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE (attempt_id, call_id)
);
CREATE INDEX environment_tool_installs_scope_idx
  ON environment_tool_installs(scope_kind, scope_id, created_at);
CREATE TRIGGER environment_tool_installs_identity_immutable
BEFORE UPDATE ON environment_tool_installs
WHEN OLD.id <> NEW.id
  OR OLD.attempt_id <> NEW.attempt_id
  OR OLD.call_id <> NEW.call_id
  OR OLD.session_record_id <> NEW.session_record_id
  OR OLD.worker_id <> NEW.worker_id
  OR OLD.generation <> NEW.generation
  OR OLD.scope_kind <> NEW.scope_kind
  OR OLD.scope_id <> NEW.scope_id
  OR OLD.project_id <> NEW.project_id
  OR OLD.action_id <> NEW.action_id
  OR OLD.campaign_id IS NOT NEW.campaign_id
  OR OLD.base_revision_sha256 <> NEW.base_revision_sha256
  OR OLD.request_sha256 <> NEW.request_sha256
  OR OLD.request_json <> NEW.request_json
  OR OLD.created_at <> NEW.created_at
BEGIN SELECT RAISE(ABORT, 'environment tool install request identity is immutable'); END;
CREATE TRIGGER environment_tool_installs_no_delete
BEFORE DELETE ON environment_tool_installs
BEGIN SELECT RAISE(ABORT, 'environment tool install audit is never deleted'); END;

-- Bind execution receipts, candidates and quality receipts to the exact
-- environment revision they were produced against. Empty means a legacy
-- non-environment check/candidate/receipt.
ALTER TABLE execution_check_receipts
  ADD COLUMN environment_revision_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE execution_check_receipts
  ADD COLUMN environment_revision_seq INTEGER NOT NULL DEFAULT 0;

ALTER TABLE candidates
  ADD COLUMN environment_revision_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE candidates
  ADD COLUMN environment_revision_seq INTEGER NOT NULL DEFAULT 0;

ALTER TABLE quality_receipts
  ADD COLUMN environment_revision_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE quality_receipts
  ADD COLUMN environment_revision_seq INTEGER NOT NULL DEFAULT 0;

-- A candidate can be revalidated against a newer immutable revision. The
-- original candidate snapshot stays intact; the latest effective revision is
-- the latest binding row for that candidate.
CREATE TABLE candidate_environment_revisions (
  candidate_id TEXT NOT NULL REFERENCES candidates(id),
  revision_sha256 TEXT NOT NULL CHECK (length(revision_sha256) = 64),
  revision_seq INTEGER NOT NULL CHECK (revision_seq >= 0),
  source TEXT NOT NULL CHECK (source IN ('CANDIDATE','VERIFIER')),
  created_at TEXT NOT NULL,
  PRIMARY KEY (candidate_id, revision_sha256)
);
CREATE INDEX candidate_environment_revisions_candidate_idx
  ON candidate_environment_revisions(candidate_id, revision_seq DESC, created_at DESC);
CREATE TRIGGER candidate_environment_revisions_immutable_update
BEFORE UPDATE ON candidate_environment_revisions
BEGIN SELECT RAISE(ABORT, 'candidate environment revision binding is immutable'); END;
CREATE TRIGGER candidate_environment_revisions_immutable_delete
BEFORE DELETE ON candidate_environment_revisions
BEGIN SELECT RAISE(ABORT, 'candidate environment revision binding is immutable'); END;
