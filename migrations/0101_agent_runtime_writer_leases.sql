-- S4 per-WorkUnit implementer/repairer writes and bounded repair packets.
--
-- A repair packet is derived from durable Core state: the exact rejected
-- candidate, its Gate decision, failed check receipts and WorkGraph unit. The
-- caller supplies only the campaign and candidate id. Evidence references are
-- stored with a Core-computed SHA-256 so a different ref with the same content
-- is still rejected as reuse.
--
-- Internal-only: this migration adds no Office surface and does not change the
-- current Core campaign path.

-- The contract requires structured output for both writer roles. The S1 seed
-- predates that requirement; reconcile the code-owned definition before S4
-- route validation can accept a writer route. The immutable trigger is restored
-- byte-for-byte after this one controlled definition correction.
DROP TRIGGER IF EXISTS agent_role_definitions_immutable_update;
UPDATE agent_role_definitions
SET requires_structured_output = 1
WHERE role IN ('implementer', 'repairer');
CREATE TRIGGER agent_role_definitions_immutable_update
BEFORE UPDATE ON agent_role_definitions
BEGIN SELECT RAISE(ABORT, 'agent role definitions are code-owned and immutable'); END;

CREATE TABLE agent_repair_packets (
  packet_id TEXT PRIMARY KEY,
  campaign_id TEXT NOT NULL REFERENCES campaigns(id) ON DELETE RESTRICT,
  operation_id TEXT NOT NULL CHECK (length(trim(operation_id)) > 0),
  work_unit_id TEXT NOT NULL CHECK (length(trim(work_unit_id)) > 0),
  rejected_candidate_id TEXT NOT NULL
    REFERENCES candidates(id) ON DELETE RESTRICT,
  rejected_candidate_sha TEXT NOT NULL
    CHECK (
      length(rejected_candidate_sha) = 40
      AND rejected_candidate_sha NOT GLOB '*[^0-9a-f]*'
    ),
  parent_candidate_sha TEXT
    CHECK (
      parent_candidate_sha IS NULL OR (
        length(parent_candidate_sha) = 40
        AND parent_candidate_sha NOT GLOB '*[^0-9a-f]*'
      )
    ),
  candidate_ordinal INTEGER NOT NULL CHECK (candidate_ordinal > 0),
  next_candidate_ordinal INTEGER NOT NULL
    CHECK (next_candidate_ordinal = candidate_ordinal + 1),
  risk TEXT NOT NULL CHECK (risk IN ('R0', 'R1', 'R2', 'R3')),
  assurance TEXT NOT NULL
    CHECK (assurance IN ('NONE', 'STANDARD', 'ELEVATED', 'CRITICAL')),
  allowed_paths_json TEXT NOT NULL,
  forbidden_paths_json TEXT NOT NULL,
  allowed_commands_json TEXT NOT NULL,
  rejected_evidence_refs_json TEXT NOT NULL,
  failed_check_refs_json TEXT NOT NULL,
  finding_refs_json TEXT NOT NULL,
  state TEXT NOT NULL
    CHECK (state IN ('OPEN', 'BOUND', 'CONSUMED', 'CANCELLED', 'EXPIRED')),
  handoff_id TEXT REFERENCES agent_handoffs(handoff_id) ON DELETE RESTRICT,
  expires_at TEXT,
  result_candidate_id TEXT REFERENCES candidates(id) ON DELETE RESTRICT,
  result_candidate_sha TEXT
    CHECK (
      result_candidate_sha IS NULL OR (
        length(result_candidate_sha) = 40
        AND result_candidate_sha NOT GLOB '*[^0-9a-f]*'
      )
    ),
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  created_at TEXT NOT NULL,
  bound_at TEXT,
  closed_at TEXT,
  closed_by TEXT,
  updated_at TEXT NOT NULL,
  UNIQUE (campaign_id, rejected_candidate_sha),
  CHECK (state IN ('OPEN', 'CANCELLED') OR handoff_id IS NOT NULL),
  CHECK (state <> 'CONSUMED' OR (
    result_candidate_id IS NOT NULL
    AND result_candidate_sha IS NOT NULL
    AND closed_at IS NOT NULL
    AND closed_by IS NOT NULL
  ))
);

CREATE INDEX agent_repair_packets_campaign_idx
  ON agent_repair_packets(campaign_id, state, created_at DESC);
CREATE UNIQUE INDEX agent_repair_packets_handoff_idx
  ON agent_repair_packets(handoff_id)
  WHERE handoff_id IS NOT NULL;
CREATE INDEX agent_repair_packets_expiry_idx
  ON agent_repair_packets(state, expires_at);

-- Exact WorkGraph revision and unit for one Attempt. Repair packet derivation
-- uses this durable binding, never the latest WorkGraph revision.
CREATE TABLE agent_attempt_work_units (
  attempt_id TEXT PRIMARY KEY REFERENCES attempts(id) ON DELETE RESTRICT,
  campaign_id TEXT NOT NULL REFERENCES campaigns(id) ON DELETE RESTRICT,
  work_graph_revision INTEGER NOT NULL CHECK (work_graph_revision > 0),
  work_unit_id TEXT NOT NULL CHECK (length(trim(work_unit_id)) > 0),
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  created_at TEXT NOT NULL
);

CREATE TRIGGER agent_attempt_work_units_immutable_update
BEFORE UPDATE ON agent_attempt_work_units
BEGIN SELECT RAISE(ABORT, 'attempt WorkUnit binding is immutable'); END;
CREATE TRIGGER agent_attempt_work_units_immutable_delete
BEFORE DELETE ON agent_attempt_work_units
BEGIN SELECT RAISE(ABORT, 'attempt WorkUnit binding is immutable'); END;

CREATE TRIGGER agent_repair_packets_immutable_identity
BEFORE UPDATE ON agent_repair_packets
WHEN OLD.packet_id <> NEW.packet_id
  OR OLD.campaign_id <> NEW.campaign_id
  OR OLD.operation_id <> NEW.operation_id
  OR OLD.work_unit_id <> NEW.work_unit_id
  OR OLD.rejected_candidate_id <> NEW.rejected_candidate_id
  OR OLD.rejected_candidate_sha <> NEW.rejected_candidate_sha
  OR OLD.parent_candidate_sha IS NOT NEW.parent_candidate_sha
  OR OLD.candidate_ordinal <> NEW.candidate_ordinal
  OR OLD.next_candidate_ordinal <> NEW.next_candidate_ordinal
  OR OLD.risk <> NEW.risk
  OR OLD.assurance <> NEW.assurance
  OR OLD.allowed_paths_json <> NEW.allowed_paths_json
  OR OLD.forbidden_paths_json <> NEW.forbidden_paths_json
  OR OLD.allowed_commands_json <> NEW.allowed_commands_json
  OR OLD.rejected_evidence_refs_json <> NEW.rejected_evidence_refs_json
  OR OLD.failed_check_refs_json <> NEW.failed_check_refs_json
  OR OLD.finding_refs_json <> NEW.finding_refs_json
  OR OLD.created_by <> NEW.created_by
  OR OLD.created_at <> NEW.created_at
BEGIN SELECT RAISE(ABORT, 'agent repair packet identity is immutable'); END;

CREATE TRIGGER agent_repair_packets_immutable_delete
BEFORE DELETE ON agent_repair_packets
BEGIN SELECT RAISE(ABORT, 'agent repair packets are append-only'); END;

CREATE TABLE agent_frozen_commands (
  campaign_id TEXT NOT NULL REFERENCES campaigns(id) ON DELETE RESTRICT,
  work_unit_id TEXT NOT NULL CHECK (length(trim(work_unit_id)) > 0),
  command TEXT NOT NULL
    CHECK (
      length(trim(command)) BETWEEN 1 AND 1024
      AND instr(command, char(0)) = 0
      AND instr(command, char(10)) = 0
      AND instr(command, char(13)) = 0
    ),
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  created_at TEXT NOT NULL,
  PRIMARY KEY (campaign_id, work_unit_id, command)
);

CREATE INDEX agent_frozen_commands_work_unit_idx
  ON agent_frozen_commands(campaign_id, work_unit_id);

CREATE TRIGGER agent_frozen_commands_immutable_update
BEFORE UPDATE ON agent_frozen_commands
BEGIN SELECT RAISE(ABORT, 'frozen writer commands are immutable'); END;
CREATE TRIGGER agent_frozen_commands_immutable_delete
BEFORE DELETE ON agent_frozen_commands
BEGIN SELECT RAISE(ABORT, 'frozen writer commands are immutable'); END;
