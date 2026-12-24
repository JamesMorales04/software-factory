-- Carry per-specialization reviewer thinking/effort in portable configuration.
-- Existing override rows inherit the canonical default effort; future imports
-- persist the exact configured value.
ALTER TABLE agent_reviewer_route_override_revisions
  ADD COLUMN thinking TEXT NOT NULL DEFAULT 'DEFAULT'
    CHECK (thinking IN ('DEFAULT', 'LOW', 'MEDIUM', 'HIGH'));
