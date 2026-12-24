-- Agent execution cutover: canonical ten-role topology, always-active
-- supervision, policy-only execution profiles metadata and reviewer overrides.
--
-- This migration is idempotent in shape for a fresh database and upgrades the
-- pre-cutover 0114 schema. Legacy profile content (V1/V2 with `roles`) is
-- converted by the Core preflight before this migration runs because SQLite
-- has no SHA-256 function; the assertion below fails closed if an
-- unconverted revision remains.
--
-- Existing rows are preserved explicitly:
--   * `supervisor` role, principals, sessions, leases, verdicts, usage and
--     routes become `operation_manager`;
--   * `semantic_reviewer` becomes the single `reviewer` base route;
--   * each legacy `reviewer_*` current route becomes a reviewer
--     specialization override and its runtime rows become `reviewer` with the
--     specialization recorded;
--   * legacy role definitions/routes are removed, never aliased;
--   * `agent_supervisor_policy_revisions.enabled` is dropped and every policy
--     revision is normalized to a valid always-active policy;
--   * static capability seed rows are removed unless configured or backed by
--     a real applied probe; configured provider models become declarations.

PRAGMA defer_foreign_keys = ON;

-- ---------------------------------------------------------------------------
-- 0. Drop triggers that would block the controlled data migration.
-- ---------------------------------------------------------------------------
DROP TRIGGER IF EXISTS agent_role_definitions_immutable_update;
DROP TRIGGER IF EXISTS agent_role_definitions_immutable_delete;
DROP TRIGGER IF EXISTS agent_role_route_revisions_immutable_update;
DROP TRIGGER IF EXISTS agent_role_route_revisions_immutable_delete;
DROP TRIGGER IF EXISTS agent_supervisor_policy_revisions_immutable_update;
DROP TRIGGER IF EXISTS agent_supervisor_policy_revisions_immutable_delete;
DROP TRIGGER IF EXISTS agent_handoffs_immutable_identity;
DROP TRIGGER IF EXISTS role_verdicts_immutable_update;
DROP TRIGGER IF EXISTS role_verdicts_immutable_delete;
DROP TRIGGER IF EXISTS role_usage_immutable_update;
DROP TRIGGER IF EXISTS role_usage_immutable_delete;
DROP TRIGGER IF EXISTS agent_config_audit_immutable_update;
DROP TRIGGER IF EXISTS agent_config_audit_immutable_delete;
DROP TRIGGER IF EXISTS agent_tool_grants_identity_immutable;
DROP TRIGGER IF EXISTS agent_tool_requests_identity_immutable;
DROP TRIGGER IF EXISTS execution_profile_revisions_versioned_content;
DROP TRIGGER IF EXISTS intervention_proposals_immutable_identity;
DROP TRIGGER IF EXISTS quality_receipts_immutable_update;
DROP TRIGGER IF EXISTS quality_receipts_immutable_delete;
DROP TRIGGER IF EXISTS tool_gateway_calls_no_update;
DROP TRIGGER IF EXISTS tool_gateway_calls_no_delete;
DROP TRIGGER IF EXISTS agent_tool_catalog_entries_immutable_update;
DROP TRIGGER IF EXISTS agent_tool_catalog_entries_no_delete;

-- ---------------------------------------------------------------------------
-- 1. Reviewer specialization override storage.
-- ---------------------------------------------------------------------------
CREATE TABLE agent_reviewer_route_override_revisions (
  specialization TEXT NOT NULL CHECK (specialization IN (
    'functional', 'architecture', 'code_quality', 'security', 'testing', 'operability'
  )),
  revision INTEGER NOT NULL CHECK (revision > 0),
  source TEXT NOT NULL CHECK (source IN ('SEEDED_DEFAULT', 'DEFAULT', 'EXPLICIT')),
  provider TEXT NOT NULL CHECK (length(trim(provider)) > 0),
  model TEXT NOT NULL CHECK (length(trim(model)) > 0),
  actor TEXT NOT NULL CHECK (length(trim(actor)) > 0),
  created_at TEXT NOT NULL,
  PRIMARY KEY (specialization, revision)
);

CREATE TRIGGER agent_reviewer_route_override_revisions_immutable_update
BEFORE UPDATE ON agent_reviewer_route_override_revisions
BEGIN SELECT RAISE(ABORT, 'reviewer route override revisions are immutable'); END;
CREATE TRIGGER agent_reviewer_route_override_revisions_immutable_delete
BEFORE DELETE ON agent_reviewer_route_override_revisions
BEGIN SELECT RAISE(ABORT, 'reviewer route override revisions are immutable'); END;

CREATE TABLE agent_reviewer_route_override_heads (
  specialization TEXT PRIMARY KEY CHECK (specialization IN (
    'functional', 'architecture', 'code_quality', 'security', 'testing', 'operability'
  )),
  current_revision INTEGER NOT NULL CHECK (current_revision > 0),
  source TEXT NOT NULL CHECK (source IN ('SEEDED_DEFAULT', 'DEFAULT', 'EXPLICIT')),
  updated_at TEXT NOT NULL,
  FOREIGN KEY (specialization, current_revision)
    REFERENCES agent_reviewer_route_override_revisions(specialization, revision)
);

-- ---------------------------------------------------------------------------
-- 2. Session, verdict, role-usage and inference-ledger metadata columns.
-- ---------------------------------------------------------------------------
ALTER TABLE agent_sessions
  ADD COLUMN prompt_bundle_revision TEXT NOT NULL DEFAULT '';
ALTER TABLE agent_sessions
  ADD COLUMN prompt_bundle_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE agent_sessions
  ADD COLUMN skill_revisions_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE agent_sessions
  ADD COLUMN skill_hashes_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE agent_sessions
  ADD COLUMN schema_id TEXT NOT NULL DEFAULT '';
ALTER TABLE agent_sessions
  ADD COLUMN schema_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE agent_sessions
  ADD COLUMN reviewer_mode TEXT NOT NULL DEFAULT ''
    CHECK (reviewer_mode IN ('', 'COMBINED', 'INDEPENDENT'));
ALTER TABLE agent_sessions
  ADD COLUMN reviewer_specialization TEXT NOT NULL DEFAULT ''
    CHECK (reviewer_specialization IN (
      '', 'functional', 'architecture', 'code_quality',
      'security', 'testing', 'operability'
    ));

ALTER TABLE role_verdicts
  ADD COLUMN role_definition_revision INTEGER NOT NULL DEFAULT 1
    CHECK (role_definition_revision > 0);
ALTER TABLE role_verdicts
  ADD COLUMN route_revision INTEGER NOT NULL DEFAULT 1 CHECK (route_revision > 0);
ALTER TABLE role_verdicts
  ADD COLUMN prompt_bundle_revision TEXT NOT NULL DEFAULT '';
ALTER TABLE role_verdicts
  ADD COLUMN prompt_bundle_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE role_verdicts
  ADD COLUMN skill_revisions_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE role_verdicts
  ADD COLUMN skill_hashes_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE role_verdicts
  ADD COLUMN schema_id TEXT NOT NULL DEFAULT '';
ALTER TABLE role_verdicts
  ADD COLUMN schema_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE role_verdicts
  ADD COLUMN reviewer_mode TEXT NOT NULL DEFAULT ''
    CHECK (reviewer_mode IN ('', 'COMBINED', 'INDEPENDENT'));
ALTER TABLE role_verdicts
  ADD COLUMN reviewer_specialization TEXT NOT NULL DEFAULT ''
    CHECK (reviewer_specialization IN (
      '', 'functional', 'architecture', 'code_quality',
      'security', 'testing', 'operability'
    ));

ALTER TABLE role_usage
  ADD COLUMN role_definition_revision INTEGER NOT NULL DEFAULT 1
    CHECK (role_definition_revision > 0);
ALTER TABLE role_usage
  ADD COLUMN prompt_bundle_revision TEXT NOT NULL DEFAULT '';
ALTER TABLE role_usage
  ADD COLUMN prompt_bundle_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE role_usage
  ADD COLUMN skill_revisions_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE role_usage
  ADD COLUMN skill_hashes_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE role_usage
  ADD COLUMN schema_id TEXT NOT NULL DEFAULT '';
ALTER TABLE role_usage
  ADD COLUMN schema_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE role_usage
  ADD COLUMN reviewer_mode TEXT NOT NULL DEFAULT ''
    CHECK (reviewer_mode IN ('', 'COMBINED', 'INDEPENDENT'));
ALTER TABLE role_usage
  ADD COLUMN reviewer_specialization TEXT NOT NULL DEFAULT ''
    CHECK (reviewer_specialization IN (
      '', 'functional', 'architecture', 'code_quality',
      'security', 'testing', 'operability'
    ));

ALTER TABLE inference_reservations
  ADD COLUMN role_definition_revision INTEGER NOT NULL DEFAULT 1
    CHECK (role_definition_revision > 0);
ALTER TABLE inference_reservations
  ADD COLUMN route_revision INTEGER NOT NULL DEFAULT 1 CHECK (route_revision > 0);
ALTER TABLE inference_reservations
  ADD COLUMN prompt_bundle_revision TEXT NOT NULL DEFAULT '';
ALTER TABLE inference_reservations
  ADD COLUMN prompt_bundle_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE inference_reservations
  ADD COLUMN skill_revisions_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE inference_reservations
  ADD COLUMN skill_hashes_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE inference_reservations
  ADD COLUMN schema_id TEXT NOT NULL DEFAULT '';
ALTER TABLE inference_reservations
  ADD COLUMN schema_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE inference_reservations
  ADD COLUMN reviewer_mode TEXT NOT NULL DEFAULT ''
    CHECK (reviewer_mode IN ('', 'COMBINED', 'INDEPENDENT'));
ALTER TABLE inference_reservations
  ADD COLUMN reviewer_specialization TEXT NOT NULL DEFAULT ''
    CHECK (reviewer_specialization IN (
      '', 'functional', 'architecture', 'code_quality',
      'security', 'testing', 'operability'
    ));

ALTER TABLE inference_ledger_events
  ADD COLUMN role_definition_revision INTEGER NOT NULL DEFAULT 1
    CHECK (role_definition_revision > 0);
ALTER TABLE inference_ledger_events
  ADD COLUMN route_revision INTEGER NOT NULL DEFAULT 1 CHECK (route_revision > 0);
ALTER TABLE inference_ledger_events
  ADD COLUMN prompt_bundle_revision TEXT NOT NULL DEFAULT '';
ALTER TABLE inference_ledger_events
  ADD COLUMN prompt_bundle_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE inference_ledger_events
  ADD COLUMN skill_revisions_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE inference_ledger_events
  ADD COLUMN skill_hashes_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE inference_ledger_events
  ADD COLUMN schema_id TEXT NOT NULL DEFAULT '';
ALTER TABLE inference_ledger_events
  ADD COLUMN schema_sha256 TEXT NOT NULL DEFAULT '';
ALTER TABLE inference_ledger_events
  ADD COLUMN reviewer_mode TEXT NOT NULL DEFAULT ''
    CHECK (reviewer_mode IN ('', 'COMBINED', 'INDEPENDENT'));
ALTER TABLE inference_ledger_events
  ADD COLUMN reviewer_specialization TEXT NOT NULL DEFAULT ''
    CHECK (reviewer_specialization IN (
      '', 'functional', 'architecture', 'code_quality',
      'security', 'testing', 'operability'
    ));

-- ---------------------------------------------------------------------------
-- 3. Canonical ten-role topology.
-- ---------------------------------------------------------------------------
-- Never mutate the referenced `agent_role_definitions.role` primary key: the
-- replacement row is inserted first (without claiming the single-supervisor
-- slot yet), every child reference is moved to it, the legacy definition is
-- deleted and only then does it become the sole supervisor definition. This is
-- safe even when migration statements are applied outside an explicit
-- transaction with foreign keys enabled.
INSERT OR IGNORE INTO agent_role_definitions
  (role, display_name, role_class, requires_structured_output, requires_tool_calls,
   writes_artifacts, read_only, is_reviewer, is_supervisor,
   allowed_tool_packs_json, default_tool_pack, sort_order, created_at)
SELECT 'operation_manager', 'Operation Manager', 'SUPERVISION', 1, 1, 0, 1, 0, 0,
       '["SUPERVISION"]', 'SUPERVISION', 100, created_at
FROM agent_role_definitions WHERE role = 'supervisor';

INSERT OR IGNORE INTO agent_role_definitions
  (role, display_name, role_class, requires_structured_output, requires_tool_calls,
   writes_artifacts, read_only, is_reviewer, is_supervisor,
   allowed_tool_packs_json, default_tool_pack, sort_order, created_at)
VALUES
  ('reviewer', 'Reviewer', 'REVIEW', 1, 1, 0, 1, 1, 0,
   '["REVIEW"]', 'REVIEW', 90, '2026-12-23T00:00:00Z');

-- Move `supervisor` route history to `operation_manager` and
-- `semantic_reviewer` route history to the single `reviewer` base by copying
-- immutable revisions and heads instead of rewriting referenced primary keys.
INSERT OR IGNORE INTO agent_role_route_revisions
  (role, revision, source, schema_version, enabled, provider, model, base_url,
   thinking, max_input_tokens, max_output_tokens, timeout_seconds, max_retries,
   tool_pack, max_concurrency, fallback_policy, fallback_provider, fallback_model,
   fallback_thinking, actor, created_at)
SELECT CASE WHEN role = 'supervisor' THEN 'operation_manager' ELSE 'reviewer' END,
       revision, source, schema_version, enabled, provider, model, base_url,
       thinking, max_input_tokens, max_output_tokens, timeout_seconds, max_retries,
       tool_pack, max_concurrency, fallback_policy, fallback_provider, fallback_model,
       fallback_thinking, actor, created_at
FROM agent_role_route_revisions
WHERE role IN ('supervisor', 'semantic_reviewer');

INSERT OR IGNORE INTO agent_role_route_heads
  (role, current_revision, default_revision, source, updated_at)
SELECT CASE WHEN role = 'supervisor' THEN 'operation_manager' ELSE 'reviewer' END,
       current_revision, default_revision, source, updated_at
FROM agent_role_route_heads
WHERE role IN ('supervisor', 'semantic_reviewer');

-- Preserve each configured per-specialization reviewer route as an override.
INSERT OR IGNORE INTO agent_reviewer_route_override_revisions
  (specialization, revision, source, provider, model, actor, created_at)
SELECT CASE rh.role
         WHEN 'reviewer_functional' THEN 'functional'
         WHEN 'reviewer_architecture' THEN 'architecture'
         WHEN 'reviewer_code_quality' THEN 'code_quality'
         WHEN 'reviewer_security' THEN 'security'
         WHEN 'reviewer_testing' THEN 'testing'
         WHEN 'reviewer_operability' THEN 'operability'
       END,
       r.revision, r.source, r.provider, r.model, r.actor, r.created_at
FROM agent_role_route_heads rh
JOIN agent_role_route_revisions r
  ON r.role = rh.role AND r.revision = rh.current_revision
WHERE rh.role IN (
  'reviewer_functional', 'reviewer_architecture', 'reviewer_code_quality',
  'reviewer_security', 'reviewer_testing', 'reviewer_operability'
)
  AND length(trim(r.provider)) > 0
  AND length(trim(r.model)) > 0;

INSERT OR IGNORE INTO agent_reviewer_route_override_heads
  (specialization, current_revision, source, updated_at)
SELECT CASE rh.role
         WHEN 'reviewer_functional' THEN 'functional'
         WHEN 'reviewer_architecture' THEN 'architecture'
         WHEN 'reviewer_code_quality' THEN 'code_quality'
         WHEN 'reviewer_security' THEN 'security'
         WHEN 'reviewer_testing' THEN 'testing'
         WHEN 'reviewer_operability' THEN 'operability'
       END,
       rh.current_revision, rh.source, rh.updated_at
FROM agent_role_route_heads rh
JOIN agent_role_route_revisions r
  ON r.role = rh.role AND r.revision = rh.current_revision
WHERE rh.role IN (
  'reviewer_functional', 'reviewer_architecture', 'reviewer_code_quality',
  'reviewer_security', 'reviewer_testing', 'reviewer_operability'
)
  AND length(trim(r.provider)) > 0
  AND length(trim(r.model)) > 0;

-- Remap runtime role references before deleting legacy definitions. Immutable
-- child-table triggers were dropped above and are recreated byte-for-byte.
-- `agent_principals` is the parent of the composite session FK, so replacement
-- rows are inserted with a temporary unique principal id, sessions move to the
-- new composite keys, legacy rows are deleted and the original principal ids
-- are restored. No statement depends on deferred foreign keys.
INSERT INTO agent_principals(identity_id,role,principal_id,created_by,created_at)
SELECT identity_id,
       CASE WHEN role = 'supervisor' THEN 'operation_manager' ELSE 'reviewer' END,
       principal_id || '#cutover-tmp',
       created_by,
       created_at
FROM agent_principals
WHERE role IN (
  'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
  'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
);

UPDATE agent_sessions
SET role = CASE
             WHEN role = 'supervisor' THEN 'operation_manager'
             ELSE 'reviewer'
           END,
    reviewer_specialization = CASE role
      WHEN 'reviewer_functional' THEN 'functional'
      WHEN 'reviewer_architecture' THEN 'architecture'
      WHEN 'reviewer_code_quality' THEN 'code_quality'
      WHEN 'reviewer_security' THEN 'security'
      WHEN 'reviewer_testing' THEN 'testing'
      WHEN 'reviewer_operability' THEN 'operability'
      ELSE reviewer_specialization
    END,
    reviewer_mode = CASE
      WHEN role IN ('reviewer_functional', 'reviewer_architecture', 'reviewer_code_quality',
                    'reviewer_security', 'reviewer_testing', 'reviewer_operability')
        THEN 'INDEPENDENT'
      WHEN role = 'semantic_reviewer' THEN 'COMBINED'
      ELSE reviewer_mode
    END
WHERE role IN (
  'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
  'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
);

DELETE FROM agent_principals
WHERE role IN (
  'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
  'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
);

UPDATE agent_principals
SET principal_id = substr(principal_id, 1, length(principal_id) - length('#cutover-tmp'))
WHERE principal_id LIKE '%#cutover-tmp';

UPDATE agent_leases
SET role = CASE WHEN role = 'supervisor' THEN 'operation_manager' ELSE 'reviewer' END
WHERE role IN (
  'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
  'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
);

UPDATE role_verdicts
SET role = CASE WHEN role = 'supervisor' THEN 'operation_manager' ELSE 'reviewer' END,
    reviewer_specialization = CASE role
      WHEN 'reviewer_functional' THEN 'functional'
      WHEN 'reviewer_architecture' THEN 'architecture'
      WHEN 'reviewer_code_quality' THEN 'code_quality'
      WHEN 'reviewer_security' THEN 'security'
      WHEN 'reviewer_testing' THEN 'testing'
      WHEN 'reviewer_operability' THEN 'operability'
      ELSE reviewer_specialization
    END,
    reviewer_mode = CASE
      WHEN role IN ('reviewer_functional', 'reviewer_architecture', 'reviewer_code_quality',
                    'reviewer_security', 'reviewer_testing', 'reviewer_operability')
        THEN 'INDEPENDENT'
      WHEN role = 'semantic_reviewer' THEN 'COMBINED'
      ELSE reviewer_mode
    END
WHERE role IN (
  'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
  'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
);

UPDATE role_usage
SET role = CASE WHEN role = 'supervisor' THEN 'operation_manager' ELSE 'reviewer' END,
    reviewer_specialization = CASE role
      WHEN 'reviewer_functional' THEN 'functional'
      WHEN 'reviewer_architecture' THEN 'architecture'
      WHEN 'reviewer_code_quality' THEN 'code_quality'
      WHEN 'reviewer_security' THEN 'security'
      WHEN 'reviewer_testing' THEN 'testing'
      WHEN 'reviewer_operability' THEN 'operability'
      ELSE reviewer_specialization
    END,
    reviewer_mode = CASE
      WHEN role IN ('reviewer_functional', 'reviewer_architecture', 'reviewer_code_quality',
                    'reviewer_security', 'reviewer_testing', 'reviewer_operability')
        THEN 'INDEPENDENT'
      WHEN role = 'semantic_reviewer' THEN 'COMBINED'
      ELSE reviewer_mode
    END
WHERE role IN (
  'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
  'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
);

UPDATE agent_handoffs
SET from_role = CASE WHEN from_role = 'supervisor' THEN 'operation_manager' ELSE 'reviewer' END,
    to_role = CASE WHEN to_role = 'supervisor' THEN 'operation_manager' ELSE 'reviewer' END
WHERE from_role IN (
        'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
        'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
      )
   OR to_role IN (
        'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
        'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
      );

UPDATE agent_tool_grants
SET role = CASE WHEN role = 'supervisor' THEN 'operation_manager' ELSE 'reviewer' END
WHERE role IN (
  'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
  'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
);

UPDATE agent_tool_requests
SET role = CASE WHEN role = 'supervisor' THEN 'operation_manager' ELSE 'reviewer' END
WHERE role IN (
  'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
  'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
);

UPDATE agent_config_audit
SET role = CASE WHEN role = 'supervisor' THEN 'operation_manager' ELSE 'reviewer' END
WHERE role IN (
  'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
  'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
);

-- Remap remaining role-bearing columns and JSON role lists. These tables have
-- append-only/immutable guards that are restored below.
UPDATE intervention_proposals
SET target_role = CASE
  WHEN target_role = 'supervisor' THEN 'operation_manager'
  WHEN target_role IN (
    'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
    'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
    'reviewer_operability'
  ) THEN 'reviewer'
  ELSE target_role
END
WHERE target_role IN (
  'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
  'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
);

UPDATE quality_receipts
SET role = CASE
      WHEN role = 'supervisor' THEN 'operation_manager'
      WHEN role IN (
        'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
        'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
        'reviewer_operability'
      ) THEN 'reviewer'
      ELSE role
    END,
    reviewer_role = CASE reviewer_role
      WHEN 'reviewer_functional' THEN 'FUNCTIONAL'
      WHEN 'reviewer_architecture' THEN 'ARCHITECTURE'
      WHEN 'reviewer_code_quality' THEN 'CODE_QUALITY'
      WHEN 'reviewer_security' THEN 'SECURITY'
      WHEN 'reviewer_testing' THEN 'TESTING'
      WHEN 'reviewer_operability' THEN 'OPERABILITY'
      WHEN 'semantic_reviewer' THEN ''
      WHEN 'supervisor' THEN ''
      ELSE reviewer_role
    END
WHERE role IN (
        'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
        'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
      )
   OR reviewer_role IN (
        'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
        'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
      );

UPDATE environment_plan_reviews
SET reviewer_role = 'LEAD'
WHERE reviewer_role IN (
  'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
  'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
);

UPDATE tool_gateway_calls
SET role = CASE
  WHEN role = 'supervisor' THEN 'operation_manager'
  WHEN role IN (
    'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
    'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
    'reviewer_operability'
  ) THEN 'reviewer'
  ELSE role
END
WHERE role IN (
  'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
  'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
);

UPDATE campaign_review_requirements
SET required_roles_json = (
  SELECT json_group_array(role)
  FROM (
    SELECT role, MIN(ord) AS ord
    FROM (
      SELECT CAST(key AS INTEGER) AS ord,
             CASE value
               WHEN 'reviewer_functional' THEN 'FUNCTIONAL'
               WHEN 'reviewer_architecture' THEN 'ARCHITECTURE'
               WHEN 'reviewer_code_quality' THEN 'CODE_QUALITY'
               WHEN 'reviewer_security' THEN 'SECURITY'
               WHEN 'reviewer_testing' THEN 'TESTING'
               WHEN 'reviewer_operability' THEN 'OPERABILITY'
               WHEN 'semantic_reviewer' THEN 'FUNCTIONAL'
               ELSE value
             END AS role
      FROM json_each(campaign_review_requirements.required_roles_json)
    )
    GROUP BY role
    ORDER BY ord
  )
)
WHERE EXISTS (
  SELECT 1 FROM json_each(campaign_review_requirements.required_roles_json)
  WHERE value IN (
    'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
    'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
    'reviewer_operability'
  )
);

UPDATE agent_tool_catalog_entries
SET roles_json = (
  SELECT json_group_array(role)
  FROM (
    SELECT role, MIN(ord) AS ord
    FROM (
      SELECT CAST(key AS INTEGER) AS ord,
             CASE value
               WHEN 'supervisor' THEN 'operation_manager'
               WHEN 'semantic_reviewer' THEN 'reviewer'
               WHEN 'reviewer_functional' THEN 'reviewer'
               WHEN 'reviewer_architecture' THEN 'reviewer'
               WHEN 'reviewer_code_quality' THEN 'reviewer'
               WHEN 'reviewer_security' THEN 'reviewer'
               WHEN 'reviewer_testing' THEN 'reviewer'
               WHEN 'reviewer_operability' THEN 'reviewer'
               ELSE value
             END AS role
      FROM json_each(agent_tool_catalog_entries.roles_json)
    )
    GROUP BY role
    ORDER BY ord
  )
)
WHERE EXISTS (
  SELECT 1 FROM json_each(agent_tool_catalog_entries.roles_json)
  WHERE value IN (
    'supervisor', 'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
    'reviewer_code_quality', 'reviewer_security', 'reviewer_testing', 'reviewer_operability'
  )
);

-- Base reviewer and operation-manager routes are mandatory in the canonical
-- topology. A seeded default is created only when no mapped head existed.
INSERT OR IGNORE INTO agent_role_route_revisions
  (role, revision, source, schema_version, enabled, provider, model, base_url,
   thinking, max_input_tokens, max_output_tokens, timeout_seconds, max_retries,
   tool_pack, max_concurrency, fallback_policy, fallback_provider, fallback_model,
   fallback_thinking, actor, created_at)
SELECT d.role, 1, 'SEEDED_DEFAULT', 1, 0, '', '', '', 'DEFAULT', 90000, 32768,
       300, 2, d.default_tool_pack,
       CASE
         WHEN d.role IN ('implementer', 'repairer') THEN 1
         WHEN d.is_reviewer = 1 THEN 2
         ELSE 1
       END,
       'FAIL_CLOSED', '', '', 'DEFAULT', 'migration', '2026-12-23T00:00:00Z'
FROM agent_role_definitions d
WHERE NOT EXISTS (
  SELECT 1 FROM agent_role_route_heads h WHERE h.role = d.role
);
INSERT OR IGNORE INTO agent_role_route_heads
  (role, current_revision, default_revision, source, updated_at)
SELECT d.role, 1, 1, 'SEEDED_DEFAULT', '2026-12-23T00:00:00Z'
FROM agent_role_definitions d
WHERE NOT EXISTS (
  SELECT 1 FROM agent_role_route_heads h WHERE h.role = d.role
);

DELETE FROM agent_role_route_heads
WHERE role NOT IN (
  'lead', 'triage', 'planner', 'spec_manager', 'explorer', 'librarian',
  'implementer', 'repairer', 'reviewer', 'operation_manager'
);
DELETE FROM agent_role_route_revisions
WHERE role NOT IN (
  'lead', 'triage', 'planner', 'spec_manager', 'explorer', 'librarian',
  'implementer', 'repairer', 'reviewer', 'operation_manager'
);
DELETE FROM agent_role_definitions
WHERE role NOT IN (
  'lead', 'triage', 'planner', 'spec_manager', 'explorer', 'librarian',
  'implementer', 'repairer', 'reviewer', 'operation_manager'
);

UPDATE agent_role_definitions
SET is_supervisor = 1
WHERE role = 'operation_manager';

-- Backfill verdict/usage metadata from the now-canonical session rows.
UPDATE role_verdicts SET schema_id = schema;
UPDATE role_verdicts
SET role_definition_revision = COALESCE((
      SELECT s.role_definition_revision FROM agent_sessions s
      WHERE s.session_id = role_verdicts.session_id
    ), role_definition_revision),
    route_revision = COALESCE((
      SELECT s.route_revision FROM agent_sessions s
      WHERE s.session_id = role_verdicts.session_id
    ), route_revision),
    reviewer_mode = COALESCE((
      SELECT s.reviewer_mode FROM agent_sessions s
      WHERE s.session_id = role_verdicts.session_id
    ), reviewer_mode),
    reviewer_specialization = COALESCE((
      SELECT s.reviewer_specialization FROM agent_sessions s
      WHERE s.session_id = role_verdicts.session_id
    ), reviewer_specialization);

UPDATE role_usage
SET role_definition_revision = COALESCE((
      SELECT s.role_definition_revision FROM agent_sessions s
      WHERE s.session_id = role_usage.session_id
    ), role_definition_revision),
    route_revision = COALESCE((
      SELECT s.route_revision FROM agent_sessions s
      WHERE s.session_id = role_usage.session_id
    ), route_revision),
    reviewer_mode = COALESCE((
      SELECT s.reviewer_mode FROM agent_sessions s
      WHERE s.session_id = role_usage.session_id
    ), reviewer_mode),
    reviewer_specialization = COALESCE((
      SELECT s.reviewer_specialization FROM agent_sessions s
      WHERE s.session_id = role_usage.session_id
    ), reviewer_specialization);

-- ---------------------------------------------------------------------------
-- 4. Execution profiles are policy-only (schema version 3).
-- ---------------------------------------------------------------------------
-- Fail closed when legacy profile content was not converted by the Core
-- preflight: applying migrations directly (for example with the sqlx CLI) must
-- never silently relabel legacy V1/V2 content as schema 3.
CREATE TEMP TABLE _execution_profile_cutover_assert (
  ok INTEGER NOT NULL CHECK (ok = 1)
);
INSERT INTO _execution_profile_cutover_assert (ok)
SELECT CASE WHEN NOT EXISTS (
  SELECT 1 FROM execution_profile_revisions
  WHERE json_type(content_json, '$.roles') IS NOT NULL
     OR json_type(content_json, '$.semanticReviewer') IS NOT NULL
) THEN 1 ELSE 0 END;
DROP TABLE _execution_profile_cutover_assert;

-- Widen the original schema_version CHECK (IN (1,2)) and make 3 the only
-- accepted content version. Child FKs are deferred by this migration's
-- `PRAGMA defer_foreign_keys=ON`; the table identity is preserved.
DROP TRIGGER IF EXISTS execution_profile_revisions_immutable_update;
DROP TRIGGER IF EXISTS execution_profile_revisions_immutable_delete;
CREATE TABLE execution_profile_revisions_new (
  revision_id TEXT PRIMARY KEY,
  profile_id TEXT NOT NULL REFERENCES execution_profiles(id),
  revision INTEGER NOT NULL CHECK (revision > 0),
  content_json TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  actor TEXT NOT NULL,
  created_at TEXT NOT NULL,
  schema_version INTEGER NOT NULL DEFAULT 3 CHECK (schema_version = 3),
  UNIQUE (profile_id, revision)
);
INSERT INTO execution_profile_revisions_new
  (revision_id,profile_id,revision,content_json,content_hash,actor,created_at,schema_version)
SELECT revision_id,profile_id,revision,content_json,content_hash,actor,created_at,3
FROM execution_profile_revisions;
DROP TABLE execution_profile_revisions;
ALTER TABLE execution_profile_revisions_new RENAME TO execution_profile_revisions;
CREATE INDEX execution_profile_revisions_profile_idx
  ON execution_profile_revisions(profile_id, revision);
CREATE TRIGGER execution_profile_revisions_immutable_update
BEFORE UPDATE ON execution_profile_revisions
BEGIN SELECT RAISE(ABORT, 'ExecutionProfileRevision is immutable'); END;
CREATE TRIGGER execution_profile_revisions_immutable_delete
BEFORE DELETE ON execution_profile_revisions
BEGIN SELECT RAISE(ABORT, 'ExecutionProfileRevision is immutable'); END;
CREATE TRIGGER execution_profile_revisions_versioned_content
BEFORE INSERT ON execution_profile_revisions
WHEN NEW.schema_version <> 3
  OR json_type(NEW.content_json, '$.roles') IS NOT NULL
  OR json_type(NEW.content_json, '$.semanticReviewer') IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'execution profile revision is not canonical schema 3'); END;

-- ---------------------------------------------------------------------------
-- 5. Supervision is always active; the `enabled` column does not exist.
-- ---------------------------------------------------------------------------
ALTER TABLE agent_supervisor_policy_revisions DROP COLUMN enabled;

UPDATE agent_supervisor_policy_revisions
SET trigger_stage_transition = 1
WHERE trigger_stage_transition = 0
  AND failed_attempts_threshold IS NULL
  AND repair_threshold IS NULL
  AND no_progress_percent IS NULL
  AND trigger_reviewer_blocked = 0
  AND trigger_risk_change = 0
  AND trigger_budget_warning_percent = 0
  AND trigger_spec_ambiguity = 0
  AND trigger_provider_failure_threshold IS NULL
  AND trigger_owner_message = 0;

UPDATE agent_supervisor_policy_revisions
SET max_interventions_per_campaign = 3
WHERE max_interventions_per_campaign = 0;

UPDATE agent_supervisor_policy_revisions
SET cooldown_seconds = 300
WHERE intervention_mode = 'PROPOSAL_WITH_BOUNDED_PAUSE' AND cooldown_seconds = 0;

-- ---------------------------------------------------------------------------
-- 6. Dynamic capability declarations: configured facts and real probes only.
-- ---------------------------------------------------------------------------
DELETE FROM agent_model_capabilities
WHERE declaration_source = 'TESTED_ROUTE_REGISTRY'
  AND NOT EXISTS (
    SELECT 1 FROM agent_capability_probes p
    WHERE p.provider = agent_model_capabilities.provider
      AND p.model = agent_model_capabilities.model
      AND p.applied = 1
      AND 'capability-probe:' || p.probe_id = agent_model_capabilities.evidence_ref
  )
  AND NOT EXISTS (
    SELECT 1 FROM provider_settings s
    WHERE s.provider = agent_model_capabilities.provider
      AND s.model = agent_model_capabilities.model
  );

INSERT OR IGNORE INTO agent_model_capabilities
  (provider, model, declared_supports_structured_output, declared_supports_tool_calls,
   declared_max_context_tokens, declared_max_output_tokens, declaration_source,
   verified_supports_structured_output, verified_supports_tool_calls,
   verified_at, verification_source, evidence_ref, verification_applied_at, updated_at)
SELECT provider, model, 1, 1,
       MAX(COALESCE(max_input_tokens, 0) + COALESCE(max_output_tokens, 0), 1),
       MAX(COALESCE(max_output_tokens, 0), 1),
       'PROVIDER_SETTINGS', 0, 0, '', '', '', '',
       strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
FROM provider_settings
WHERE length(trim(model)) > 0;

-- ---------------------------------------------------------------------------
-- 7. Recreate immutable guards and add metadata guards.
-- ---------------------------------------------------------------------------
CREATE TRIGGER agent_role_definitions_immutable_update
BEFORE UPDATE ON agent_role_definitions
BEGIN SELECT RAISE(ABORT, 'agent role definitions are code-owned and immutable'); END;
CREATE TRIGGER agent_role_definitions_immutable_delete
BEFORE DELETE ON agent_role_definitions
BEGIN SELECT RAISE(ABORT, 'agent role definitions are code-owned and immutable'); END;
CREATE TRIGGER agent_role_route_revisions_immutable_update
BEFORE UPDATE ON agent_role_route_revisions
BEGIN SELECT RAISE(ABORT, 'agent role route revisions are immutable'); END;
CREATE TRIGGER agent_role_route_revisions_immutable_delete
BEFORE DELETE ON agent_role_route_revisions
BEGIN SELECT RAISE(ABORT, 'agent role route revisions are immutable'); END;
CREATE TRIGGER agent_supervisor_policy_revisions_immutable_update
BEFORE UPDATE ON agent_supervisor_policy_revisions
BEGIN SELECT RAISE(ABORT, 'agent supervisor policy revisions are immutable'); END;
CREATE TRIGGER agent_supervisor_policy_revisions_immutable_delete
BEFORE DELETE ON agent_supervisor_policy_revisions
BEGIN SELECT RAISE(ABORT, 'agent supervisor policy revisions are immutable'); END;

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

CREATE TRIGGER role_verdicts_immutable_update
BEFORE UPDATE ON role_verdicts
BEGIN SELECT RAISE(ABORT, 'role verdicts are append-only'); END;
CREATE TRIGGER role_verdicts_immutable_delete
BEFORE DELETE ON role_verdicts
BEGIN SELECT RAISE(ABORT, 'role verdicts are append-only'); END;
CREATE TRIGGER role_usage_immutable_update
BEFORE UPDATE ON role_usage
BEGIN SELECT RAISE(ABORT, 'role usage is append-only'); END;
CREATE TRIGGER role_usage_immutable_delete
BEFORE DELETE ON role_usage
BEGIN SELECT RAISE(ABORT, 'role usage is append-only'); END;
CREATE TRIGGER agent_config_audit_immutable_update
BEFORE UPDATE ON agent_config_audit
BEGIN SELECT RAISE(ABORT, 'agent config audit is immutable'); END;
CREATE TRIGGER agent_config_audit_immutable_delete
BEFORE DELETE ON agent_config_audit
BEGIN SELECT RAISE(ABORT, 'agent config audit is immutable'); END;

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

CREATE TRIGGER inference_reservations_metadata_immutable
BEFORE UPDATE ON inference_reservations
WHEN OLD.role_definition_revision <> NEW.role_definition_revision
  OR OLD.route_revision <> NEW.route_revision
  OR OLD.prompt_bundle_revision <> NEW.prompt_bundle_revision
  OR OLD.prompt_bundle_sha256 <> NEW.prompt_bundle_sha256
  OR OLD.skill_revisions_json <> NEW.skill_revisions_json
  OR OLD.skill_hashes_json <> NEW.skill_hashes_json
  OR OLD.schema_id <> NEW.schema_id
  OR OLD.schema_sha256 <> NEW.schema_sha256
  OR OLD.reviewer_mode <> NEW.reviewer_mode
  OR OLD.reviewer_specialization <> NEW.reviewer_specialization
BEGIN SELECT RAISE(ABORT, 'inference reservation metadata is immutable'); END;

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

CREATE TRIGGER quality_receipts_immutable_update
BEFORE UPDATE ON quality_receipts
BEGIN SELECT RAISE(ABORT, 'quality receipt is immutable'); END;
CREATE TRIGGER quality_receipts_immutable_delete
BEFORE DELETE ON quality_receipts
BEGIN SELECT RAISE(ABORT, 'quality receipt is immutable'); END;

CREATE TRIGGER tool_gateway_calls_no_update
BEFORE UPDATE ON tool_gateway_calls
BEGIN SELECT RAISE(ABORT, 'tool gateway audit rows are immutable'); END;
CREATE TRIGGER tool_gateway_calls_no_delete
BEFORE DELETE ON tool_gateway_calls
BEGIN SELECT RAISE(ABORT, 'tool gateway audit rows are immutable'); END;

CREATE TRIGGER agent_tool_catalog_entries_immutable_update
BEFORE UPDATE ON agent_tool_catalog_entries
BEGIN SELECT RAISE(ABORT, 'agent tool catalog entries are immutable'); END;
CREATE TRIGGER agent_tool_catalog_entries_no_delete
BEFORE DELETE ON agent_tool_catalog_entries
BEGIN SELECT RAISE(ABORT, 'agent tool catalog entries are never deleted'); END;

-- ---------------------------------------------------------------------------
-- 8. Fail-closed topology and profile assertions.
-- ---------------------------------------------------------------------------
CREATE TEMP TABLE _agent_execution_topology_assert (
  ok INTEGER NOT NULL CHECK (ok = 1)
);

INSERT INTO _agent_execution_topology_assert (ok)
SELECT CASE WHEN
  (SELECT COUNT(*) FROM agent_role_definitions) = 10
  AND (SELECT COUNT(*) FROM agent_role_definitions WHERE role IN (
    'lead', 'triage', 'planner', 'spec_manager', 'explorer', 'librarian',
    'implementer', 'repairer', 'reviewer', 'operation_manager'
  )) = 10
  AND NOT EXISTS (
    SELECT 1 FROM agent_role_definitions WHERE role IN (
      'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
      'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
      'reviewer_operability', 'supervisor'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM agent_sessions WHERE role IN (
      'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
      'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
      'reviewer_operability', 'supervisor'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM agent_principals WHERE role IN (
      'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
      'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
      'reviewer_operability', 'supervisor'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM agent_leases WHERE role IN (
      'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
      'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
      'reviewer_operability', 'supervisor'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM role_verdicts WHERE role IN (
      'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
      'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
      'reviewer_operability', 'supervisor'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM role_usage WHERE role IN (
      'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
      'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
      'reviewer_operability', 'supervisor'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM agent_handoffs
    WHERE from_role IN (
        'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
        'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
        'reviewer_operability', 'supervisor'
      )
       OR to_role IN (
        'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
        'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
        'reviewer_operability', 'supervisor'
      )
  )
  AND NOT EXISTS (
    SELECT 1 FROM agent_tool_grants WHERE role IN (
      'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
      'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
      'reviewer_operability', 'supervisor'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM agent_tool_requests WHERE role IN (
      'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
      'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
      'reviewer_operability', 'supervisor'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM agent_config_audit WHERE role IN (
      'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
      'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
      'reviewer_operability', 'supervisor'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM intervention_proposals WHERE target_role IN (
      'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
      'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
      'reviewer_operability', 'supervisor'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM tool_gateway_calls WHERE role IN (
      'semantic_reviewer', 'reviewer_functional', 'reviewer_architecture',
      'reviewer_code_quality', 'reviewer_security', 'reviewer_testing',
      'reviewer_operability', 'supervisor'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM quality_receipts
    WHERE role IN ('semantic_reviewer', 'supervisor')
       OR reviewer_role IN (
        'semantic_reviewer', 'supervisor', 'reviewer_functional',
        'reviewer_architecture', 'reviewer_code_quality', 'reviewer_security',
        'reviewer_testing', 'reviewer_operability'
      )
  )
  AND NOT EXISTS (
    SELECT 1 FROM environment_plan_reviews
    WHERE reviewer_role IN (
      'semantic_reviewer', 'supervisor', 'reviewer_functional',
      'reviewer_architecture', 'reviewer_code_quality', 'reviewer_security',
      'reviewer_testing', 'reviewer_operability'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM campaign_review_requirements r,
                  json_each(r.required_roles_json) j
    WHERE j.value IN (
      'semantic_reviewer', 'supervisor', 'reviewer_functional',
      'reviewer_architecture', 'reviewer_code_quality', 'reviewer_security',
      'reviewer_testing', 'reviewer_operability'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM agent_tool_catalog_entries e,
                  json_each(e.roles_json) j
    WHERE j.value IN (
      'semantic_reviewer', 'supervisor', 'reviewer_functional',
      'reviewer_architecture', 'reviewer_code_quality', 'reviewer_security',
      'reviewer_testing', 'reviewer_operability'
    )
  )
  AND NOT EXISTS (
    SELECT 1 FROM execution_profile_revisions
    WHERE schema_version <> 3
       OR json_type(content_json, '$.roles') IS NOT NULL
       OR json_type(content_json, '$.semanticReviewer') IS NOT NULL
  )
  AND NOT EXISTS (
    SELECT 1 FROM pragma_table_info('agent_supervisor_policy_revisions') WHERE name = 'enabled'
  )
THEN 1 ELSE 0 END;

DROP TABLE _agent_execution_topology_assert;
