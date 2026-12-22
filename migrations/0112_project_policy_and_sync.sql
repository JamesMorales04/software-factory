-- Per-project path exclusions and synchronization state.
--
-- Path policy defaults to allow-all; excluded paths narrow writes on top of
-- Core hard exclusions. project_configs holds one current row per project, so
-- the new column is added in place with an empty-list default.

ALTER TABLE project_configs
  ADD COLUMN excluded_paths_json TEXT NOT NULL DEFAULT '[]';

CREATE TABLE IF NOT EXISTS project_sync_states (
  project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE RESTRICT,
  remote_url TEXT NOT NULL DEFAULT '',
  branch TEXT NOT NULL CHECK (length(trim(branch)) > 0),
  local_base_commit TEXT NOT NULL CHECK (length(local_base_commit) > 0),
  remote_commit TEXT,
  state TEXT NOT NULL CHECK (state IN (
    'UP_TO_DATE', 'BEHIND', 'DIVERGED', 'LOCAL_ONLY', 'FETCH_ERROR', 'UNKNOWN'
  )),
  last_fetched_at TEXT,
  last_error TEXT,
  updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS project_sync_states_state_idx
  ON project_sync_states(state);
CREATE INDEX IF NOT EXISTS project_sync_states_updated_idx
  ON project_sync_states(updated_at DESC);
