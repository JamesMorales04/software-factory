-- Database/planning integrity convergence for the agent-execution cutover.
--
-- This migration is safe on both a fresh database that already applied the
-- updated 0123/0126 migrations and on databases that applied the previous
-- 0123/0126 shape before 0128 existed. Every remap/trigger/index below is
-- idempotent: on a fresh database the remap statements affect zero rows.

PRAGMA defer_foreign_keys = ON;

-- ---------------------------------------------------------------------------
-- 0. Fail closed on unconverted legacy profile content.
-- ---------------------------------------------------------------------------
CREATE TEMP TABLE _db_planning_0128_profile_assert (
  ok INTEGER NOT NULL CHECK (ok = 1)
);
INSERT INTO _db_planning_0128_profile_assert (ok)
SELECT CASE WHEN NOT EXISTS (
  SELECT 1 FROM execution_profile_revisions
  WHERE schema_version <> 3
     OR json_type(content_json, '$.roles') IS NOT NULL
     OR json_type(content_json, '$.semanticReviewer') IS NOT NULL
) THEN 1 ELSE 0 END;
DROP TABLE _db_planning_0128_profile_assert;

DROP TRIGGER IF EXISTS execution_profile_revisions_versioned_content;
CREATE TRIGGER execution_profile_revisions_versioned_content
BEFORE INSERT ON execution_profile_revisions
WHEN NEW.schema_version <> 3
  OR json_type(NEW.content_json, '$.roles') IS NOT NULL
  OR json_type(NEW.content_json, '$.semanticReviewer') IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'execution profile revision is not canonical schema 3'); END;

-- ---------------------------------------------------------------------------
-- 1. Execution profile archival for explicit replace-import semantics.
-- ---------------------------------------------------------------------------
ALTER TABLE execution_profiles
  ADD COLUMN archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1));

-- ---------------------------------------------------------------------------
-- 2. Plan review ordering: durable monotonic sequence instead of rowid.
-- ---------------------------------------------------------------------------
ALTER TABLE plan_reviews
  ADD COLUMN sequence INTEGER NOT NULL DEFAULT 0 CHECK (sequence >= 0);

UPDATE plan_reviews
SET sequence = (
  SELECT COUNT(*)
  FROM plan_reviews older
  WHERE older.request_id = plan_reviews.request_id
    AND older.rowid <= plan_reviews.rowid
);

CREATE INDEX IF NOT EXISTS plan_reviews_request_sequence_idx
  ON plan_reviews(request_id, sequence DESC);

CREATE TRIGGER plan_reviews_sequence_assign
AFTER INSERT ON plan_reviews
WHEN NEW.sequence = 0
BEGIN
  UPDATE plan_reviews
  SET sequence = (
    SELECT COALESCE(MAX(sequence), 0) + 1
    FROM plan_reviews
    WHERE request_id = NEW.request_id AND rowid <> NEW.rowid
  )
  WHERE id = NEW.id AND sequence = 0;
END;

-- ---------------------------------------------------------------------------
-- 3. factory_settings remains the durable W6/W7 runtime/access config store;
--    the retired semantic-review toggle columns must not exist.
-- ---------------------------------------------------------------------------

-- ---------------------------------------------------------------------------
-- 4. Gate decision role verdict index and reviewer-only validation.
-- ---------------------------------------------------------------------------
CREATE INDEX IF NOT EXISTS gate_decision_role_verdicts_verdict_idx
  ON gate_decision_role_verdicts(verdict_id);

DROP TRIGGER IF EXISTS gate_decision_role_verdicts_reviewer_only_insert;
CREATE TRIGGER gate_decision_role_verdicts_reviewer_only_insert
BEFORE INSERT ON gate_decision_role_verdicts
WHEN NOT EXISTS (
  SELECT 1 FROM role_verdicts v
  WHERE v.verdict_id = NEW.verdict_id AND v.role = 'reviewer'
)
BEGIN
  SELECT RAISE(ABORT, 'gate decision role verdict must be a reviewer verdict');
END;

DROP TRIGGER IF EXISTS gate_decision_role_verdicts_reviewer_only_update;
CREATE TRIGGER gate_decision_role_verdicts_reviewer_only_update
BEFORE UPDATE ON gate_decision_role_verdicts
WHEN NOT EXISTS (
  SELECT 1 FROM role_verdicts v
  WHERE v.verdict_id = NEW.verdict_id AND v.role = 'reviewer'
)
BEGIN
  SELECT RAISE(ABORT, 'gate decision role verdict must be a reviewer verdict');
END;

-- ---------------------------------------------------------------------------
-- 5. Issue intake policy legacy columns become nullable; V2 rows store NULL.
-- ---------------------------------------------------------------------------
DROP TRIGGER IF EXISTS issue_intake_policy_v2_placeholders;
DROP TRIGGER IF EXISTS issue_intake_policy_revisions_immutable_update;
DROP TRIGGER IF EXISTS issue_intake_policy_revisions_immutable_delete;

CREATE TABLE issue_intake_policy_revisions_new (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  revision INTEGER NOT NULL CHECK (revision > 0),
  enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
  repository_full_name TEXT NOT NULL,
  repository_github_id INTEGER CHECK (repository_github_id IS NULL OR repository_github_id > 0),
  connection_revision INTEGER NOT NULL CHECK (connection_revision > 0),
  required_labels_json TEXT NOT NULL,
  excluded_labels_json TEXT NOT NULL,
  author_ids_json TEXT NOT NULL,
  author_associations_json TEXT NOT NULL,
  profile_id TEXT NOT NULL REFERENCES execution_profiles(id),
  profile_revision_id TEXT NOT NULL REFERENCES execution_profile_revisions(revision_id),
  profile_revision INTEGER NOT NULL CHECK (profile_revision > 0),
  profile_hash TEXT NOT NULL,
  project_config_hash TEXT NOT NULL,
  allowed_paths_json TEXT NOT NULL,
  capabilities_json TEXT NOT NULL,
  max_risk_class TEXT NOT NULL CHECK (max_risk_class = 'R0'),
  max_issues INTEGER NOT NULL CHECK (max_issues BETWEEN 1 AND 20),
  max_concurrent INTEGER NOT NULL CHECK (max_concurrent = 1),
  max_cost_micros_per_issue INTEGER NOT NULL CHECK (max_cost_micros_per_issue > 0),
  max_total_cost_micros INTEGER NOT NULL CHECK (max_total_cost_micros > 0),
  max_attempts INTEGER CHECK (max_attempts IS NULL OR max_attempts BETWEEN 1 AND 5),
  max_sessions INTEGER CHECK (max_sessions IS NULL OR max_sessions > 0),
  max_turns INTEGER CHECK (max_turns IS NULL OR max_turns > 0),
  max_wall_clock_secs INTEGER CHECK (max_wall_clock_secs IS NULL OR max_wall_clock_secs > 0),
  expires_at TEXT NOT NULL,
  acknowledged INTEGER NOT NULL CHECK (acknowledged = 1),
  principal_id TEXT NOT NULL,
  principal_label TEXT,
  reason TEXT NOT NULL,
  idempotency_key TEXT NOT NULL UNIQUE,
  content_hash TEXT NOT NULL,
  created_at TEXT NOT NULL,
  schema_version INTEGER NOT NULL DEFAULT 1
    CHECK (schema_version IN (1, 2)),
  UNIQUE (project_id, revision),
  CHECK (
    (schema_version = 1
      AND max_attempts IS NOT NULL
      AND max_sessions IS NOT NULL
      AND max_turns IS NOT NULL
      AND max_wall_clock_secs IS NOT NULL)
    OR
    (schema_version = 2
      AND max_attempts IS NULL
      AND max_sessions IS NULL
      AND max_turns IS NULL
      AND max_wall_clock_secs IS NULL)
  )
);

INSERT INTO issue_intake_policy_revisions_new
  (id,project_id,revision,enabled,repository_full_name,repository_github_id,
   connection_revision,required_labels_json,excluded_labels_json,author_ids_json,
   author_associations_json,profile_id,profile_revision_id,profile_revision,
   profile_hash,project_config_hash,allowed_paths_json,capabilities_json,
   max_risk_class,max_issues,max_concurrent,max_cost_micros_per_issue,
   max_total_cost_micros,max_attempts,max_sessions,max_turns,max_wall_clock_secs,
   expires_at,acknowledged,principal_id,principal_label,reason,idempotency_key,
   content_hash,created_at,schema_version)
SELECT
  id,project_id,revision,enabled,repository_full_name,repository_github_id,
  connection_revision,required_labels_json,excluded_labels_json,author_ids_json,
  author_associations_json,profile_id,profile_revision_id,profile_revision,
  profile_hash,project_config_hash,allowed_paths_json,capabilities_json,
  max_risk_class,max_issues,max_concurrent,max_cost_micros_per_issue,
  max_total_cost_micros,
  CASE WHEN schema_version = 2 THEN NULL ELSE max_attempts END,
  CASE WHEN schema_version = 2 THEN NULL ELSE max_sessions END,
  CASE WHEN schema_version = 2 THEN NULL ELSE max_turns END,
  CASE WHEN schema_version = 2 THEN NULL ELSE max_wall_clock_secs END,
  expires_at,acknowledged,principal_id,principal_label,reason,idempotency_key,
  content_hash,created_at,schema_version
FROM issue_intake_policy_revisions;

DROP TABLE issue_intake_policy_revisions;
ALTER TABLE issue_intake_policy_revisions_new RENAME TO issue_intake_policy_revisions;

CREATE INDEX IF NOT EXISTS issue_intake_policy_project_idx
  ON issue_intake_policy_revisions(project_id, revision DESC);

CREATE TRIGGER issue_intake_policy_revisions_immutable_update
BEFORE UPDATE ON issue_intake_policy_revisions
BEGIN
  SELECT RAISE(ABORT, 'issue intake policy revision is immutable');
END;

CREATE TRIGGER issue_intake_policy_revisions_immutable_delete
BEFORE DELETE ON issue_intake_policy_revisions
BEGIN
  SELECT RAISE(ABORT, 'issue intake policy revision is immutable');
END;

-- ---------------------------------------------------------------------------
-- 6. Model-call legacy attribution convergence for pre-0128 databases.
-- ---------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS model_call_legacy_roles_cutover (
  reservation_id TEXT PRIMARY KEY,
  legacy_role TEXT NOT NULL CHECK (legacy_role IN ('SEMANTIC_REVIEWER'))
);

DROP INDEX IF EXISTS model_call_settled_identity_idx;
DROP INDEX IF EXISTS model_call_unresolved_identity_idx;
DROP INDEX IF EXISTS model_call_scope_idx;
DROP INDEX IF EXISTS model_call_objective_idx;
DROP INDEX IF EXISTS model_call_ledger_reservation_idx;

CREATE TABLE model_call_reservations_0128 (
  reservation_id TEXT PRIMARY KEY,
  role TEXT NOT NULL CHECK (role IN ('LEAD','EVALUATION','AGENT')),
  legacy_role TEXT NOT NULL DEFAULT '' CHECK (legacy_role IN ('', 'SEMANTIC_REVIEWER')),
  principal_id TEXT NOT NULL,
  project_id TEXT NOT NULL,
  objective_id TEXT NOT NULL,
  scope_id TEXT NOT NULL,
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  purpose TEXT NOT NULL,
  request_sha256 TEXT NOT NULL,
  max_input_tokens INTEGER NOT NULL CHECK (max_input_tokens > 0),
  max_output_tokens INTEGER NOT NULL CHECK (max_output_tokens > 0),
  max_total_tokens INTEGER NOT NULL CHECK (max_total_tokens > 0),
  max_cost_micros INTEGER NOT NULL CHECK (max_cost_micros > 0),
  input_tokens INTEGER NOT NULL DEFAULT 0 CHECK (input_tokens >= 0),
  output_tokens INTEGER NOT NULL DEFAULT 0 CHECK (output_tokens >= 0),
  total_tokens INTEGER NOT NULL DEFAULT 0 CHECK (total_tokens >= 0),
  cost_micros INTEGER NOT NULL DEFAULT 0 CHECK (cost_micros >= 0),
  usage_known INTEGER NOT NULL DEFAULT 0 CHECK (usage_known IN (0,1)),
  response_text TEXT,
  state TEXT NOT NULL CHECK
    (state IN ('RESERVED','SETTLED','RELEASED','AMBIGUOUS','UNKNOWN')),
  error TEXT,
  expires_at_ms INTEGER NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  ledger_reservation_id TEXT
    REFERENCES inference_reservations(id) ON DELETE RESTRICT,
  dispatched_at_ms INTEGER CHECK (dispatched_at_ms IS NULL OR dispatched_at_ms > 0),
  provider_request_id TEXT
);

INSERT INTO model_call_reservations_0128
  (reservation_id,role,legacy_role,principal_id,project_id,objective_id,scope_id,provider,model,
   purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
   max_cost_micros,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
   response_text,state,error,expires_at_ms,created_at,updated_at,
   ledger_reservation_id,dispatched_at_ms,provider_request_id)
SELECT
  m.reservation_id,
  CASE
    WHEN COALESCE(
      (SELECT legacy_role FROM model_call_legacy_roles_cutover c
       WHERE c.reservation_id = m.reservation_id),
      CASE WHEN m.role IN ('LEAD','EVALUATION') AND m.purpose LIKE 'semantic_review%'
           THEN 'SEMANTIC_REVIEWER' ELSE '' END
    ) = 'SEMANTIC_REVIEWER' THEN 'AGENT'
    ELSE m.role
  END,
  COALESCE(
    (SELECT legacy_role FROM model_call_legacy_roles_cutover c
     WHERE c.reservation_id = m.reservation_id),
    CASE WHEN m.role IN ('LEAD','EVALUATION') AND m.purpose LIKE 'semantic_review%'
         THEN 'SEMANTIC_REVIEWER' ELSE '' END
  ),
  m.principal_id,m.project_id,m.objective_id,m.scope_id,m.provider,m.model,
  m.purpose,m.request_sha256,m.max_input_tokens,m.max_output_tokens,m.max_total_tokens,
  m.max_cost_micros,m.input_tokens,m.output_tokens,m.total_tokens,m.cost_micros,m.usage_known,
  m.response_text,m.state,m.error,m.expires_at_ms,m.created_at,m.updated_at,
  m.ledger_reservation_id,m.dispatched_at_ms,m.provider_request_id
FROM model_call_reservations m;

DROP TABLE model_call_reservations;
ALTER TABLE model_call_reservations_0128 RENAME TO model_call_reservations;

CREATE UNIQUE INDEX model_call_settled_identity_idx
  ON model_call_reservations(role, legacy_role, objective_id, request_sha256)
  WHERE state='SETTLED';
CREATE UNIQUE INDEX model_call_unresolved_identity_idx
  ON model_call_reservations(role, legacy_role, objective_id, request_sha256)
  WHERE state IN ('RESERVED','AMBIGUOUS','UNKNOWN');
CREATE INDEX model_call_scope_idx
  ON model_call_reservations(scope_id, state);
CREATE INDEX model_call_objective_idx
  ON model_call_reservations(objective_id, created_at);
CREATE UNIQUE INDEX model_call_ledger_reservation_idx
  ON model_call_reservations(ledger_reservation_id)
  WHERE ledger_reservation_id IS NOT NULL;

DROP TABLE model_call_legacy_roles_cutover;

-- ---------------------------------------------------------------------------
-- 7. Idempotent legacy-role remap for databases that applied the old 0123.
-- ---------------------------------------------------------------------------
DROP TRIGGER IF EXISTS intervention_proposals_immutable_identity;
DROP TRIGGER IF EXISTS quality_receipts_immutable_update;
DROP TRIGGER IF EXISTS quality_receipts_immutable_delete;
DROP TRIGGER IF EXISTS tool_gateway_calls_no_update;
DROP TRIGGER IF EXISTS tool_gateway_calls_no_delete;
DROP TRIGGER IF EXISTS agent_tool_catalog_entries_immutable_update;
DROP TRIGGER IF EXISTS agent_tool_catalog_entries_no_delete;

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
-- 8. Final fail-closed verification.
-- ---------------------------------------------------------------------------
CREATE TEMP TABLE _db_planning_0128_assert (
  ok INTEGER NOT NULL CHECK (ok = 1)
);
INSERT INTO _db_planning_0128_assert (ok)
SELECT CASE WHEN
  NOT EXISTS (
    SELECT 1 FROM execution_profile_revisions
    WHERE schema_version <> 3
       OR json_type(content_json, '$.roles') IS NOT NULL
       OR json_type(content_json, '$.semanticReviewer') IS NOT NULL
  )
  AND EXISTS (
    SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'factory_settings'
  )
  AND EXISTS (
    SELECT 1 FROM pragma_table_info('factory_settings') WHERE name = 'runtime_config_json'
  )
  AND EXISTS (
    SELECT 1 FROM pragma_table_info('factory_settings') WHERE name = 'access_config_json'
  )
  AND NOT EXISTS (
    SELECT 1 FROM pragma_table_info('factory_settings') WHERE name LIKE 'semantic%'
  )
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
    SELECT 1 FROM environment_plan_reviews
    WHERE reviewer_role IN (
      'semantic_reviewer', 'supervisor', 'reviewer_functional',
      'reviewer_architecture', 'reviewer_code_quality', 'reviewer_security',
      'reviewer_testing', 'reviewer_operability'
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
    SELECT 1
    FROM gate_decision_role_verdicts g
    JOIN role_verdicts v ON v.verdict_id = g.verdict_id
    WHERE v.role <> 'reviewer'
  )
  AND NOT EXISTS (
    SELECT 1 FROM model_call_reservations
    WHERE role NOT IN ('LEAD','EVALUATION','AGENT')
       OR legacy_role NOT IN ('', 'SEMANTIC_REVIEWER')
  )
  AND NOT EXISTS (
    SELECT 1 FROM issue_intake_policy_revisions
    WHERE (schema_version = 2 AND (
             max_attempts IS NOT NULL OR max_sessions IS NOT NULL
             OR max_turns IS NOT NULL OR max_wall_clock_secs IS NOT NULL))
       OR (schema_version = 1 AND (
             max_attempts IS NULL OR max_sessions IS NULL
             OR max_turns IS NULL OR max_wall_clock_secs IS NULL))
  )
THEN 1 ELSE 0 END;
DROP TABLE _db_planning_0128_assert;
