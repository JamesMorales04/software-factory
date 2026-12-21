-- Delivery attempt optimistic concurrency control and terminal state guard.
-- state_version increments on every operational update; transition helpers
-- require the expected version and append the audit event in the same
-- transaction. The guard prevents a stale writer from downgrading a terminal
-- MERGED attempt; only incident attention or a manual revert may follow.
ALTER TABLE delivery_attempts
  ADD COLUMN state_version INTEGER NOT NULL DEFAULT 0 CHECK (state_version >= 0);
CREATE TRIGGER IF NOT EXISTS delivery_attempts_terminal_state_guard
BEFORE UPDATE OF state ON delivery_attempts
WHEN (OLD.state = 'REVERTED' AND NEW.state <> 'REVERTED')
  OR (OLD.state = 'MERGED' AND NEW.state NOT IN ('MERGED', 'NEEDS_ATTENTION', 'REVERTED'))
BEGIN SELECT RAISE(ABORT, 'delivery attempt terminal state cannot be downgraded'); END;
