-- S3 Explorer/Librarian discovery roles.
--
-- Migration 0089 seeded both read-only discovery roles with
-- `requires_structured_output = 0`, which is incompatible with their typed
-- `factory.evidence_pack.v1` and `factory.knowledge_pack.v1` outputs. The role
-- definition is code-owned, so this is a code-owned definition correction, not
-- an Owner configuration change. The immutable triggers are recreated exactly
-- as 0089 defined them.

DROP TRIGGER IF EXISTS agent_role_definitions_immutable_update;
DROP TRIGGER IF EXISTS agent_role_definitions_immutable_delete;

UPDATE agent_role_definitions
SET requires_structured_output = 1
WHERE role IN ('explorer', 'librarian');

CREATE TRIGGER agent_role_definitions_immutable_update
BEFORE UPDATE ON agent_role_definitions
BEGIN SELECT RAISE(ABORT, 'agent role definitions are code-owned and immutable'); END;
CREATE TRIGGER agent_role_definitions_immutable_delete
BEFORE DELETE ON agent_role_definitions
BEGIN SELECT RAISE(ABORT, 'agent role definitions are code-owned and immutable'); END;
