-- ADR-0051 W7: local single-owner secret storage and portable-config
-- bookkeeping.
--
-- Local Factory no longer keeps a master key or encryption-at-rest layer for
-- provider/GitHub credentials. Credentials are stored in clear-text columns in
-- the local SQLite database and are exported only to an ignored 0600
-- factory.local.json file. Legacy ciphertext is not decoded or converted:
-- existing secret material is cleared and affected connections are disabled so
-- the Owner re-enters them explicitly.

DROP TABLE IF EXISTS provider_settings_w7;
CREATE TABLE provider_settings_w7 (
  provider TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  model TEXT NOT NULL,
  base_url TEXT NOT NULL,
  auth_mode TEXT NOT NULL,
  credential_secret TEXT NOT NULL DEFAULT '',
  credential_fingerprint TEXT NOT NULL DEFAULT '',
  metadata_json TEXT NOT NULL DEFAULT '',
  enabled INTEGER NOT NULL CHECK (enabled IN (0,1)),
  is_default INTEGER NOT NULL CHECK (is_default IN (0,1)),
  max_turns INTEGER NOT NULL CHECK (max_turns > 0),
  max_input_tokens INTEGER NOT NULL CHECK (max_input_tokens > 0),
  max_output_tokens INTEGER NOT NULL CHECK (max_output_tokens > 0),
  max_cost_micros INTEGER NOT NULL CHECK (max_cost_micros > 0),
  input_micros_per_million INTEGER NOT NULL CHECK (input_micros_per_million >= 0),
  output_micros_per_million INTEGER NOT NULL CHECK (output_micros_per_million >= 0),
  revision INTEGER NOT NULL CHECK (revision > 0),
  updated_at TEXT NOT NULL
);
INSERT INTO provider_settings_w7
  (provider,kind,model,base_url,auth_mode,credential_secret,
   credential_fingerprint,metadata_json,enabled,is_default,max_turns,
   max_input_tokens,max_output_tokens,max_cost_micros,
   input_micros_per_million,output_micros_per_million,revision,updated_at)
SELECT provider,kind,model,base_url,auth_mode,'','','',0,is_default,max_turns,
       max_input_tokens,max_output_tokens,max_cost_micros,
       input_micros_per_million,output_micros_per_million,revision,updated_at
FROM provider_settings;
DROP TABLE provider_settings;
ALTER TABLE provider_settings_w7 RENAME TO provider_settings;
CREATE UNIQUE INDEX provider_settings_default_idx
  ON provider_settings(is_default) WHERE is_default=1;

DROP TABLE IF EXISTS github_connections_w7;
CREATE TABLE github_connections_w7 (
  id TEXT PRIMARY KEY CHECK (id = 'default'),
  login TEXT NOT NULL,
  scopes_json TEXT NOT NULL,
  scopes_reported INTEGER NOT NULL CHECK (scopes_reported IN (0, 1)),
  credential_secret TEXT NOT NULL DEFAULT '',
  credential_fingerprint TEXT NOT NULL DEFAULT '',
  default_branch TEXT NOT NULL DEFAULT 'main',
  enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
  revision INTEGER NOT NULL CHECK (revision > 0),
  verified_at TEXT NOT NULL,
  revoked_at TEXT,
  rate_limited_until TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO github_connections_w7
  (id,login,scopes_json,scopes_reported,credential_secret,credential_fingerprint,
   default_branch,enabled,revision,verified_at,revoked_at,rate_limited_until,
   created_at,updated_at)
SELECT id,login,scopes_json,scopes_reported,'','','main',0,revision,verified_at,
       revoked_at,rate_limited_until,created_at,updated_at
FROM github_connections;
DROP TABLE github_connections;
ALTER TABLE github_connections_w7 RENAME TO github_connections;

-- Local access/Tailscale configuration is durable portable configuration, not
-- work state. Environment variables still override it at runtime.
ALTER TABLE factory_settings
  ADD COLUMN access_config_json TEXT NOT NULL DEFAULT '{}';

-- MCP server definitions restored from portable config. Token references are
-- environment variable names or a locally stored secret (never logged).
CREATE TABLE IF NOT EXISTS mcp_server_configs (
  id TEXT PRIMARY KEY CHECK (length(trim(id)) BETWEEN 1 AND 64),
  transport TEXT NOT NULL CHECK (transport IN ('http', 'stdio')),
  endpoint TEXT NOT NULL DEFAULT '',
  command_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(command_json)),
  env_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(env_json)),
  token_env TEXT NOT NULL DEFAULT '',
  token_secret TEXT NOT NULL DEFAULT '',
  allow_loopback_http INTEGER NOT NULL DEFAULT 0
    CHECK (allow_loopback_http IN (0, 1)),
  enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
  updated_at TEXT NOT NULL
);

-- Portable configuration import bookkeeping. Only a content digest and the
-- restored section counts are recorded; secrets are never written to audit
-- rows or events.
CREATE TABLE IF NOT EXISTS config_imports (
  import_id TEXT PRIMARY KEY,
  schema_version INTEGER NOT NULL CHECK (schema_version = 1),
  source TEXT NOT NULL CHECK (length(trim(source)) > 0),
  content_sha256 TEXT NOT NULL
    CHECK (length(content_sha256) = 64 AND content_sha256 NOT GLOB '*[^0-9a-f]*'),
  summary_json TEXT NOT NULL CHECK (json_valid(summary_json)),
  actor TEXT NOT NULL CHECK (length(trim(actor)) > 0),
  imported_at TEXT NOT NULL
);

-- Defensive cleanup for retired local auth tables (already removed by 0115).
DROP TABLE IF EXISTS device_session_audit;
DROP TABLE IF EXISTS owner_bootstrap_claim;
DROP TABLE IF EXISTS device_pairing_audit;
DROP TABLE IF EXISTS device_pairing_challenges;
DROP TABLE IF EXISTS device_sessions;
DROP TABLE IF EXISTS access_security_epoch;
