-- Per-role agent topology: canonical role registry, versioned model routes,
-- explicit defaults, global runtime/supervisor policy and audit.
--
-- Authority remains in Core. These rows are configuration only: they grant no
-- authorization, budget, tool or delivery authority. A role is added by a data
-- migration (definition + route revision + head); no Rust match on role names
-- is required. Secrets stay in the existing provider settings and never enter
-- these tables.
--
-- Every route/policy revision is immutable. The head table selects the current
-- effective revision and the explicit default revision; a reset only repoints
-- the head, so history remains auditable.

CREATE TABLE IF NOT EXISTS agent_role_definitions (
  role TEXT PRIMARY KEY
    CHECK (length(role) BETWEEN 1 AND 64 AND role = lower(role) AND role NOT GLOB '*[^a-z0-9_]*'),
  display_name TEXT NOT NULL CHECK (length(trim(display_name)) BETWEEN 1 AND 80),
  role_class TEXT NOT NULL
    CHECK (role_class IN (
      'COORDINATION', 'ASSESSMENT', 'PLANNING', 'SPECIFICATION', 'DISCOVERY',
      'IMPLEMENTATION', 'REPAIR', 'REVIEW', 'SUPERVISION'
    )),
  requires_structured_output INTEGER NOT NULL CHECK (requires_structured_output IN (0, 1)),
  requires_tool_calls INTEGER NOT NULL CHECK (requires_tool_calls IN (0, 1)),
  writes_artifacts INTEGER NOT NULL CHECK (writes_artifacts IN (0, 1)),
  read_only INTEGER NOT NULL CHECK (read_only IN (0, 1)),
  is_reviewer INTEGER NOT NULL CHECK (is_reviewer IN (0, 1)),
  is_supervisor INTEGER NOT NULL CHECK (is_supervisor IN (0, 1)),
  allowed_tool_packs_json TEXT NOT NULL,
  default_tool_pack TEXT NOT NULL
    CHECK (default_tool_pack IN (
      'NONE', 'INTAKE', 'PLANNING', 'SPEC', 'DISCOVERY', 'IMPLEMENTATION',
      'REVIEW', 'SUPERVISION'
    )),
  sort_order INTEGER NOT NULL CHECK (sort_order > 0),
  created_at TEXT NOT NULL,
  CHECK (read_only = 0 OR writes_artifacts = 0)
);

CREATE TABLE IF NOT EXISTS agent_model_capabilities (
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  declared_supports_structured_output INTEGER NOT NULL
    CHECK (declared_supports_structured_output IN (0, 1)),
  declared_supports_tool_calls INTEGER NOT NULL
    CHECK (declared_supports_tool_calls IN (0, 1)),
  declared_max_context_tokens INTEGER NOT NULL CHECK (declared_max_context_tokens > 0),
  declared_max_output_tokens INTEGER NOT NULL CHECK (declared_max_output_tokens > 0),
  declaration_source TEXT NOT NULL CHECK (length(trim(declaration_source)) > 0),
  verified_supports_structured_output INTEGER NOT NULL
    CHECK (verified_supports_structured_output IN (0, 1)),
  verified_supports_tool_calls INTEGER NOT NULL
    CHECK (verified_supports_tool_calls IN (0, 1)),
  verified_at TEXT NOT NULL,
  verification_source TEXT NOT NULL,
  evidence_ref TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  PRIMARY KEY (provider, model),
  CHECK (
    (verified_at = '' AND verification_source = '' AND evidence_ref = '')
    OR
    (verified_at <> '' AND verification_source <> '' AND evidence_ref <> '')
  )
);

-- One bounded, auditable capability probe per executed Owner action. Only a
-- real probe outcome may set `verified_*`; declaration or a static seed never
-- does. The detail is a bounded, sanitized status string; no prompt, provider
-- body or credential is stored.
CREATE TABLE IF NOT EXISTS agent_capability_probes (
  probe_id TEXT PRIMARY KEY,
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  request_digest TEXT NOT NULL
    CHECK (length(request_digest) = 64 AND request_digest NOT GLOB '*[^0-9a-f]*'),
  status TEXT NOT NULL CHECK (status IN ('PASSED', 'PARTIAL', 'FAILED')),
  structured_output_passed INTEGER NOT NULL CHECK (structured_output_passed IN (0, 1)),
  tool_calls_passed INTEGER NOT NULL CHECK (tool_calls_passed IN (0, 1)),
  response_digest TEXT NOT NULL,
  detail TEXT NOT NULL CHECK (length(detail) <= 1024),
  actor TEXT NOT NULL,
  started_at TEXT NOT NULL,
  completed_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS agent_capability_probes_model_idx
  ON agent_capability_probes(provider, model, completed_at DESC);

CREATE TABLE IF NOT EXISTS agent_role_route_revisions (
  role TEXT NOT NULL REFERENCES agent_role_definitions(role) ON DELETE CASCADE,
  revision INTEGER NOT NULL CHECK (revision > 0),
  source TEXT NOT NULL CHECK (source IN ('SEEDED_DEFAULT', 'DEFAULT', 'EXPLICIT')),
  schema_version INTEGER NOT NULL CHECK (schema_version = 1),
  enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  base_url TEXT NOT NULL,
  thinking TEXT NOT NULL CHECK (thinking IN ('DEFAULT', 'LOW', 'MEDIUM', 'HIGH')),
  max_input_tokens INTEGER NOT NULL CHECK (max_input_tokens > 0),
  max_output_tokens INTEGER NOT NULL CHECK (max_output_tokens > 0),
  timeout_seconds INTEGER NOT NULL CHECK (timeout_seconds > 0),
  max_retries INTEGER NOT NULL CHECK (max_retries >= 0),
  tool_pack TEXT NOT NULL
    CHECK (tool_pack IN (
      'NONE', 'INTAKE', 'PLANNING', 'SPEC', 'DISCOVERY', 'IMPLEMENTATION',
      'REVIEW', 'SUPERVISION'
    )),
  max_concurrency INTEGER NOT NULL CHECK (max_concurrency > 0),
  fallback_policy TEXT NOT NULL CHECK (fallback_policy IN ('FAIL_CLOSED', 'DECLARED_ROUTE')),
  fallback_provider TEXT NOT NULL,
  fallback_model TEXT NOT NULL,
  fallback_thinking TEXT NOT NULL
    CHECK (fallback_thinking IN ('DEFAULT', 'LOW', 'MEDIUM', 'HIGH')),
  actor TEXT NOT NULL,
  created_at TEXT NOT NULL,
  PRIMARY KEY (role, revision),
  CHECK (
    (fallback_policy = 'FAIL_CLOSED'
      AND fallback_provider = '' AND fallback_model = '' AND fallback_thinking = 'DEFAULT')
    OR
    (fallback_policy = 'DECLARED_ROUTE' AND fallback_provider <> '' AND fallback_model <> '')
  )
);

CREATE TABLE IF NOT EXISTS agent_role_route_heads (
  role TEXT PRIMARY KEY REFERENCES agent_role_definitions(role) ON DELETE CASCADE,
  current_revision INTEGER NOT NULL CHECK (current_revision > 0),
  default_revision INTEGER NOT NULL CHECK (default_revision > 0),
  source TEXT NOT NULL CHECK (source IN ('SEEDED_DEFAULT', 'DEFAULT', 'EXPLICIT')),
  updated_at TEXT NOT NULL,
  FOREIGN KEY (role, current_revision)
    REFERENCES agent_role_route_revisions(role, revision),
  FOREIGN KEY (role, default_revision)
    REFERENCES agent_role_route_revisions(role, revision)
);

CREATE TABLE IF NOT EXISTS agent_runtime_policy_revisions (
  revision INTEGER PRIMARY KEY CHECK (revision > 0),
  source TEXT NOT NULL CHECK (source IN ('SEEDED_DEFAULT', 'DEFAULT', 'EXPLICIT')),
  schema_version INTEGER NOT NULL CHECK (schema_version = 1),
  max_implementer_concurrency INTEGER NOT NULL CHECK (max_implementer_concurrency > 0),
  max_reviewer_concurrency INTEGER NOT NULL CHECK (max_reviewer_concurrency > 0),
  default_timeout_seconds INTEGER NOT NULL CHECK (default_timeout_seconds > 0),
  default_max_retries INTEGER NOT NULL CHECK (default_max_retries >= 0),
  handoff_ttl_seconds INTEGER NOT NULL CHECK (handoff_ttl_seconds > 0),
  no_progress_threshold_percent INTEGER NOT NULL
    CHECK (no_progress_threshold_percent BETWEEN 1 AND 100),
  fallback_mode TEXT NOT NULL CHECK (fallback_mode IN ('FAIL_CLOSED', 'PER_ROLE_DECLARED')),
  actor TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_supervisor_policy_revisions (
  revision INTEGER PRIMARY KEY CHECK (revision > 0),
  source TEXT NOT NULL CHECK (source IN ('SEEDED_DEFAULT', 'DEFAULT', 'EXPLICIT')),
  schema_version INTEGER NOT NULL CHECK (schema_version = 1),
  enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
  trigger_stage_transition INTEGER NOT NULL CHECK (trigger_stage_transition IN (0, 1)),
  failed_attempts_threshold INTEGER CHECK (failed_attempts_threshold IS NULL OR failed_attempts_threshold > 0),
  repair_threshold INTEGER CHECK (repair_threshold IS NULL OR repair_threshold > 0),
  no_progress_percent INTEGER CHECK (no_progress_percent IS NULL OR no_progress_percent BETWEEN 1 AND 100),
  trigger_reviewer_blocked INTEGER NOT NULL CHECK (trigger_reviewer_blocked IN (0, 1)),
  max_interventions_per_campaign INTEGER NOT NULL CHECK (max_interventions_per_campaign >= 0),
  intervention_mode TEXT NOT NULL CHECK (intervention_mode IN ('PROPOSAL_ONLY', 'PROPOSAL_WITH_BOUNDED_PAUSE')),
  cooldown_seconds INTEGER NOT NULL CHECK (cooldown_seconds >= 0),
  escalate_to_owner INTEGER NOT NULL CHECK (escalate_to_owner IN (0, 1)),
  actor TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_policy_heads (
  policy TEXT PRIMARY KEY CHECK (policy IN ('runtime', 'supervisor')),
  current_revision INTEGER NOT NULL CHECK (current_revision > 0),
  default_revision INTEGER NOT NULL CHECK (default_revision > 0),
  source TEXT NOT NULL CHECK (source IN ('SEEDED_DEFAULT', 'DEFAULT', 'EXPLICIT')),
  updated_at TEXT NOT NULL
);

-- Prepared handoff persistence for the runtime lanes. S1 writes no handoff and
-- exposes no handoff API. The unique key is the replay identity: a runtime must
-- validate the schema first, then look up (campaign_id, idempotency_key) before
-- expiry, lease or state checks, and return the previous receipt with
-- `replayed=true` when the canonical digest matches. `risk` and `assurance` are
-- Core echoes, never model-upscaled values.
CREATE TABLE IF NOT EXISTS agent_handoffs (
  handoff_id TEXT PRIMARY KEY,
  schema TEXT NOT NULL CHECK (schema = 'factory.handoff.v1'),
  campaign_id TEXT NOT NULL CHECK (length(trim(campaign_id)) > 0),
  idempotency_key TEXT NOT NULL CHECK (length(trim(idempotency_key)) > 0),
  request_digest TEXT NOT NULL
    CHECK (length(request_digest) = 64 AND request_digest NOT GLOB '*[^0-9a-f]*'),
  from_role TEXT NOT NULL REFERENCES agent_role_definitions(role),
  to_role TEXT NOT NULL REFERENCES agent_role_definitions(role),
  task TEXT NOT NULL,
  expected_schema TEXT NOT NULL,
  risk TEXT NOT NULL,
  assurance TEXT NOT NULL,
  lease_id TEXT,
  state TEXT NOT NULL
    CHECK (state IN ('PENDING', 'ACCEPTED', 'REJECTED', 'EXPIRED', 'COMPLETED')),
  expires_at TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE (campaign_id, idempotency_key)
);

CREATE INDEX IF NOT EXISTS agent_handoffs_campaign_digest_idx
  ON agent_handoffs(campaign_id, request_digest);
CREATE INDEX IF NOT EXISTS agent_handoffs_expiry_idx
  ON agent_handoffs(expires_at);

CREATE TABLE IF NOT EXISTS agent_config_audit (
  audit_id TEXT PRIMARY KEY,
  subject TEXT NOT NULL,
  role TEXT,
  policy TEXT,
  action TEXT NOT NULL,
  actor TEXT NOT NULL,
  detail TEXT NOT NULL,
  created_at TEXT NOT NULL,
  CHECK (role IS NOT NULL OR policy IS NOT NULL)
);

CREATE INDEX IF NOT EXISTS agent_config_audit_role_idx
  ON agent_config_audit(role, created_at DESC);
CREATE INDEX IF NOT EXISTS agent_config_audit_policy_idx
  ON agent_config_audit(policy, created_at DESC);

-- The topology has exactly one Supervisor role. A second row fails the
-- migration instead of silently creating a second supervisor identity.
CREATE UNIQUE INDEX IF NOT EXISTS agent_role_single_supervisor_idx
  ON agent_role_definitions(is_supervisor) WHERE is_supervisor = 1;

CREATE TRIGGER IF NOT EXISTS agent_role_route_revisions_immutable_update
BEFORE UPDATE ON agent_role_route_revisions
BEGIN SELECT RAISE(ABORT, 'agent role route revisions are immutable'); END;
CREATE TRIGGER IF NOT EXISTS agent_role_route_revisions_immutable_delete
BEFORE DELETE ON agent_role_route_revisions
BEGIN SELECT RAISE(ABORT, 'agent role route revisions are immutable'); END;
CREATE TRIGGER IF NOT EXISTS agent_role_definitions_immutable_update
BEFORE UPDATE ON agent_role_definitions
BEGIN SELECT RAISE(ABORT, 'agent role definitions are code-owned and immutable'); END;
CREATE TRIGGER IF NOT EXISTS agent_role_definitions_immutable_delete
BEFORE DELETE ON agent_role_definitions
BEGIN SELECT RAISE(ABORT, 'agent role definitions are code-owned and immutable'); END;
CREATE TRIGGER IF NOT EXISTS agent_runtime_policy_revisions_immutable_update
BEFORE UPDATE ON agent_runtime_policy_revisions
BEGIN SELECT RAISE(ABORT, 'agent runtime policy revisions are immutable'); END;
CREATE TRIGGER IF NOT EXISTS agent_runtime_policy_revisions_immutable_delete
BEFORE DELETE ON agent_runtime_policy_revisions
BEGIN SELECT RAISE(ABORT, 'agent runtime policy revisions are immutable'); END;
CREATE TRIGGER IF NOT EXISTS agent_supervisor_policy_revisions_immutable_update
BEFORE UPDATE ON agent_supervisor_policy_revisions
BEGIN SELECT RAISE(ABORT, 'agent supervisor policy revisions are immutable'); END;
CREATE TRIGGER IF NOT EXISTS agent_supervisor_policy_revisions_immutable_delete
BEFORE DELETE ON agent_supervisor_policy_revisions
BEGIN SELECT RAISE(ABORT, 'agent supervisor policy revisions are immutable'); END;
CREATE TRIGGER IF NOT EXISTS agent_config_audit_immutable_update
BEFORE UPDATE ON agent_config_audit
BEGIN SELECT RAISE(ABORT, 'agent config audit is immutable'); END;
CREATE TRIGGER IF NOT EXISTS agent_config_audit_immutable_delete
BEFORE DELETE ON agent_config_audit
BEGIN SELECT RAISE(ABORT, 'agent config audit is immutable'); END;

-- Canonical role registry. Adding a role is a data migration: insert its
-- definition, a first DEFAULT route revision and a head row. No runtime code
-- enumerates role names for behaviour; capabilities and tool packs are data.
INSERT INTO agent_role_definitions
  (role, display_name, role_class, requires_structured_output, requires_tool_calls,
   writes_artifacts, read_only, is_reviewer, is_supervisor,
   allowed_tool_packs_json, default_tool_pack, sort_order, created_at)
VALUES
  ('lead', 'Lead Coordinator', 'COORDINATION', 1, 1, 0, 1, 0, 0,
   '["SUPERVISION"]', 'SUPERVISION', 10, '2026-11-25T00:00:00Z'),
  ('triage', 'Triage', 'ASSESSMENT', 1, 1, 0, 1, 0, 0,
   '["INTAKE"]', 'INTAKE', 20, '2026-11-25T00:00:00Z'),
  ('planner', 'Planner', 'PLANNING', 1, 1, 0, 1, 0, 0,
   '["PLANNING"]', 'PLANNING', 30, '2026-11-25T00:00:00Z'),
  ('spec_manager', 'Spec Manager', 'SPECIFICATION', 1, 1, 0, 1, 0, 0,
   '["SPEC"]', 'SPEC', 40, '2026-11-25T00:00:00Z'),
  ('explorer', 'Explorer', 'DISCOVERY', 0, 1, 0, 1, 0, 0,
   '["DISCOVERY"]', 'DISCOVERY', 50, '2026-11-25T00:00:00Z'),
  ('librarian', 'Librarian', 'DISCOVERY', 0, 1, 0, 1, 0, 0,
   '["DISCOVERY"]', 'DISCOVERY', 60, '2026-11-25T00:00:00Z'),
  ('implementer', 'Implementer', 'IMPLEMENTATION', 0, 1, 1, 0, 0, 0,
   '["IMPLEMENTATION"]', 'IMPLEMENTATION', 70, '2026-11-25T00:00:00Z'),
  ('repairer', 'Repairer', 'REPAIR', 0, 1, 1, 0, 0, 0,
   '["IMPLEMENTATION"]', 'IMPLEMENTATION', 80, '2026-11-25T00:00:00Z'),
  ('semantic_reviewer', 'Semantic Reviewer', 'REVIEW', 1, 1, 0, 1, 1, 0,
   '["REVIEW"]', 'REVIEW', 90, '2026-11-25T00:00:00Z'),
  ('reviewer_functional', 'Functional Reviewer', 'REVIEW', 1, 1, 0, 1, 1, 0,
   '["REVIEW"]', 'REVIEW', 100, '2026-11-25T00:00:00Z'),
  ('reviewer_architecture', 'Architecture Reviewer', 'REVIEW', 1, 1, 0, 1, 1, 0,
   '["REVIEW"]', 'REVIEW', 110, '2026-11-25T00:00:00Z'),
  ('reviewer_code_quality', 'Code Quality Reviewer', 'REVIEW', 1, 1, 0, 1, 1, 0,
   '["REVIEW"]', 'REVIEW', 120, '2026-11-25T00:00:00Z'),
  ('reviewer_security', 'Security Reviewer', 'REVIEW', 1, 1, 0, 1, 1, 0,
   '["REVIEW"]', 'REVIEW', 130, '2026-11-25T00:00:00Z'),
  ('reviewer_testing', 'Testing Reviewer', 'REVIEW', 1, 1, 0, 1, 1, 0,
   '["REVIEW"]', 'REVIEW', 140, '2026-11-25T00:00:00Z'),
  ('reviewer_operability', 'Operability Reviewer', 'REVIEW', 1, 1, 0, 1, 1, 0,
   '["REVIEW"]', 'REVIEW', 150, '2026-11-25T00:00:00Z'),
  ('supervisor', 'Supervisor', 'SUPERVISION', 1, 1, 0, 1, 0, 1,
   '["SUPERVISION"]', 'SUPERVISION', 160, '2026-11-25T00:00:00Z');

INSERT INTO agent_model_capabilities
  (provider, model, declared_supports_structured_output, declared_supports_tool_calls,
   declared_max_context_tokens, declared_max_output_tokens, declaration_source,
   verified_supports_structured_output, verified_supports_tool_calls,
   verified_at, verification_source, evidence_ref, updated_at)
VALUES
  ('opencode-go', 'deepseek-v4.1-flash', 1, 1, 128000, 32768,
   'TESTED_ROUTE_REGISTRY', 0, 0, '', '', '',
   '2026-11-25T00:00:00Z'),
  ('opencode', 'deepseek-v4.1-flash', 1, 1, 128000, 32768,
   'TESTED_ROUTE_REGISTRY', 0, 0, '', '', '',
   '2026-11-25T00:00:00Z'),
  ('codex', 'gpt-6-luna', 1, 1, 200000, 32768,
   'TESTED_ROUTE_REGISTRY', 0, 0, '', '', '',
   '2026-11-25T00:00:00Z');

-- Explicit default route per role. Defaults are disabled and unconfigured so
-- no provider, model or credential is assumed. Every value is visible through
-- the API and reset returns exactly this revision.
INSERT INTO agent_role_route_revisions
  (role, revision, source, schema_version, enabled, provider, model, base_url,
   thinking, max_input_tokens, max_output_tokens, timeout_seconds, max_retries,
   tool_pack, max_concurrency, fallback_policy, fallback_provider, fallback_model,
   fallback_thinking, actor, created_at)
SELECT role, 1, 'SEEDED_DEFAULT', 1, 0, '', '', '', 'DEFAULT', 90000, 32768, 300, 2,
       default_tool_pack,
       CASE
         WHEN role IN ('implementer', 'repairer') THEN 1
         WHEN is_reviewer = 1 THEN 2
         ELSE 1
       END,
       'FAIL_CLOSED', '', '', 'DEFAULT', 'migration', '2026-11-25T00:00:00Z'
FROM agent_role_definitions;

INSERT INTO agent_role_route_heads (role, current_revision, default_revision, source, updated_at)
SELECT role, 1, 1, 'SEEDED_DEFAULT', '2026-11-25T00:00:00Z'
FROM agent_role_definitions;

INSERT INTO agent_runtime_policy_revisions
  (revision, source, schema_version, max_implementer_concurrency,
   max_reviewer_concurrency, default_timeout_seconds, default_max_retries,
   handoff_ttl_seconds, no_progress_threshold_percent, fallback_mode, actor, created_at)
VALUES
  (1, 'SEEDED_DEFAULT', 1, 1, 4, 300, 2, 900, 70, 'FAIL_CLOSED', 'migration',
   '2026-11-25T00:00:00Z');

INSERT INTO agent_supervisor_policy_revisions
  (revision, source, schema_version, enabled, trigger_stage_transition,
   failed_attempts_threshold, repair_threshold, no_progress_percent,
   trigger_reviewer_blocked, max_interventions_per_campaign, intervention_mode,
   cooldown_seconds, escalate_to_owner, actor, created_at)
VALUES
  (1, 'SEEDED_DEFAULT', 1, 0, 1, 3, 2, 80, 1, 3, 'PROPOSAL_ONLY', 300, 1,
   'migration', '2026-11-25T00:00:00Z');

INSERT INTO agent_policy_heads (policy, current_revision, default_revision, source, updated_at)
VALUES
  ('runtime', 1, 1, 'SEEDED_DEFAULT', '2026-11-25T00:00:00Z'),
  ('supervisor', 1, 1, 'SEEDED_DEFAULT', '2026-11-25T00:00:00Z');
