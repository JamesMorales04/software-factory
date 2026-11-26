-- S4 per-WorkUnit implementer/repairer writes and bounded repair packets.
--
-- A repair packet binds one exact rejected candidate (Gate outcome
-- REPAIR_REQUIRED), its C+1 ordinal, the repair scope and the evidence that must
-- not be reused. A writer lease remains the single active-writer fence from
-- 0094/0096. Frozen commands are the only commands a change set may declare.
--
-- Internal-only: this migration adds no Office surface and does not change the
-- current Core campaign path.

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
  candidate_ordinal INTEGER NOT NULL CHECK (candidate_ordinal > 0),
  next_candidate_ordinal INTEGER NOT NULL
    CHECK (next_candidate_ordinal = candidate_ordinal + 1),
  risk TEXT NOT NULL CHECK (risk IN ('R0', 'R1', 'R2', 'R3')),
  assurance TEXT NOT NULL
    CHECK (assurance IN ('NONE', 'STANDARD', 'ELEVATED', 'CRITICAL')),
  allowed_paths_json TEXT NOT NULL,
  forbidden_paths_json TEXT NOT NULL,
  rejected_evidence_refs_json TEXT NOT NULL,
  failed_check_refs_json TEXT NOT NULL,
  finding_refs_json TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('OPEN', 'BOUND', 'CONSUMED', 'CANCELLED')),
  handoff_id TEXT REFERENCES agent_handoffs(handoff_id) ON DELETE RESTRICT,
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  created_at TEXT NOT NULL,
  bound_at TEXT,
  updated_at TEXT NOT NULL,
  UNIQUE (campaign_id, rejected_candidate_sha),
  CHECK (state = 'OPEN' OR handoff_id IS NOT NULL OR state = 'CANCELLED')
);

CREATE INDEX agent_repair_packets_campaign_idx
  ON agent_repair_packets(campaign_id, state, created_at DESC);
CREATE UNIQUE INDEX agent_repair_packets_handoff_idx
  ON agent_repair_packets(handoff_id)
  WHERE handoff_id IS NOT NULL;

CREATE TRIGGER agent_repair_packets_immutable_identity
BEFORE UPDATE ON agent_repair_packets
WHEN OLD.packet_id <> NEW.packet_id
  OR OLD.campaign_id <> NEW.campaign_id
  OR OLD.operation_id <> NEW.operation_id
  OR OLD.work_unit_id <> NEW.work_unit_id
  OR OLD.rejected_candidate_id <> NEW.rejected_candidate_id
  OR OLD.rejected_candidate_sha <> NEW.rejected_candidate_sha
  OR OLD.candidate_ordinal <> NEW.candidate_ordinal
  OR OLD.next_candidate_ordinal <> NEW.next_candidate_ordinal
  OR OLD.risk <> NEW.risk
  OR OLD.assurance <> NEW.assurance
  OR OLD.allowed_paths_json <> NEW.allowed_paths_json
  OR OLD.forbidden_paths_json <> NEW.forbidden_paths_json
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
