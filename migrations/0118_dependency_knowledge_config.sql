-- ADR-0051 W4: configurable project dependency/knowledge policy.
--
-- Adds the validated dependencies policy object to project configs. Defaults
-- are Nix-first/generic (mode AUTO, no fixed ecosystem default, adapter-default
-- registries). The config hash covers this field; no legacy conversion is
-- required because the column default is the current schema's default.
ALTER TABLE project_configs
  ADD COLUMN dependencies_json TEXT NOT NULL DEFAULT '{"mode":"AUTO","adapters":[],"excludedAdapters":[],"manifestPaths":[],"ignoredPaths":[],"registries":[],"egressHosts":[]}';
