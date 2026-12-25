//! Atomic portable configuration export/import.
//!
//! Export reads only durable configuration tables and secrets. Work state
//! (Campaigns, Runs, Attempts, candidates, receipts, workspaces, events/audit,
//! sessions, caches) is deliberately never queried or exported.
//!
//! Import validates the entire portable file before mutation, refuses while
//! active work exists, applies every section inside one write transaction and
//! records only non-secret bookkeeping/audit. Any failure rolls back.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use chrono::Utc;
use sqlx::row::Row;
use sqlx_sqlite::SqliteConnection;
use uuid::Uuid;

use super::agent_roles::{
    insert_audit, insert_role_revision, insert_supervisor_policy_revision,
    load_current_role_routes, load_policy_head, load_reviewer_route_overrides,
    load_role_definition, load_role_head, load_supervisor_policy, update_policy_head,
};
use super::execution_profiles::{
    EXECUTION_PROFILE_SCHEMA_VERSION, decode_profile_content, ensure_project,
    insert_audit as insert_profile_audit,
};
use super::{Error, ProviderConnectionMetadata, ProviderSettingsRecord, sha256_hex};
use crate::agent_roles::{
    AgentFallbackPolicy, AgentRoleRoute, AgentThinking, ReviewerSpecialization, SEEDED_ROLES,
};
use crate::portable_config::{
    AgentRouteConfig, AgentRoutesConfig, AgentsConfig, ConfigSummary,
    ExecutionProfileDefaultsConfig, GitHubIntegration, PortableCatalogEntry, PortableCatalogSource,
    PortableCharter, PortableConfig, PortableMcpServer, PortableProject, PortableProvider,
    ProjectSource, ReviewerRouteConfig, ToolsSection,
};

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortableConfigImport {
    pub import_id: String,
    pub schema_version: u32,
    pub content_sha256: String,
    pub summary: ConfigSummary,
}

impl super::Database {
    /// Export durable configuration only. Work state and audit tables are not
    /// read or included.
    pub async fn export_portable_config(
        &self,
        allow_insecure_git: bool,
    ) -> Result<PortableConfig, Error> {
        let runtime = self.runtime_config().await?;
        let access = self.access_config().await?;

        let records = self.execution_profiles().await?;
        let mut defaults = ExecutionProfileDefaultsConfig::default();
        let mut matched_defaults = 0usize;
        let mut execution_profiles = Vec::with_capacity(records.len());
        for record in &records {
            if record.global_default {
                defaults.global = Some(record.content.name.clone());
                matched_defaults += 1;
            }
            for project_id in &record.project_defaults {
                defaults
                    .projects
                    .insert(project_id.clone(), record.content.name.clone());
                matched_defaults += 1;
            }
            execution_profiles.push(record.content.clone());
        }
        let (stored_defaults,): (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM execution_profile_defaults")
                .fetch_one(&self.pool)
                .await?;
        if usize::try_from(stored_defaults).unwrap_or(usize::MAX) != matched_defaults {
            return Err(Error::Conflict(
                "execution profile default references an archived or missing profile",
            ));
        }
        execution_profiles.sort_by(|left, right| {
            left.name.cmp(&right.name).then_with(|| {
                left.compute_content_hash()
                    .cmp(&right.compute_content_hash())
            })
        });

        let mut providers = Vec::new();
        for record in self.provider_settings_all().await? {
            providers.push(provider_export(&record)?);
        }

        let views = self.agent_role_views().await?;
        let overrides = self.agent_reviewer_route_overrides().await?;
        let mut routes = empty_routes();
        for view in views {
            let provider = view.configured_route.provider.clone();
            let model = view.configured_route.model.clone();
            let thinking = view.configured_route.thinking;
            if provider.is_empty() || model.is_empty() {
                continue;
            }
            let route = AgentRouteConfig {
                provider,
                model,
                thinking,
            };
            match view.role.as_str() {
                "lead" => routes.lead = Some(route),
                "triage" => routes.triage = Some(route),
                "planner" => routes.planner = Some(route),
                "spec_manager" => routes.spec_manager = Some(route),
                "explorer" => routes.explorer = Some(route),
                "librarian" => routes.librarian = Some(route),
                "implementer" => routes.implementer = Some(route),
                "repairer" => routes.repairer = Some(route),
                "operation_manager" => routes.operation_manager = Some(route),
                "reviewer" => {
                    routes.reviewer = Some(ReviewerRouteConfig {
                        provider: route.provider,
                        model: route.model,
                        thinking: route.thinking,
                        specialization_overrides: overrides
                            .iter()
                            .map(|(specialization, route)| {
                                (
                                    *specialization,
                                    AgentRouteConfig {
                                        provider: route.provider.clone(),
                                        model: route.model.clone(),
                                        thinking: route.thinking,
                                    },
                                )
                            })
                            .collect(),
                    });
                }
                _ => {}
            }
        }
        let supervisor_policy = Some(self.agent_supervisor_policy_view().await?.effective_policy);

        let mut projects = Vec::new();
        for project in self.projects().await? {
            let config = self.project_config(&project.id).await?;
            let charter = self
                .get_latest_active_autonomy_charter(&project.id)
                .await?
                .map(|charter| PortableCharter::from_charter(&charter));
            projects.push(PortableProject {
                id: project.id.clone(),
                name: project.name.clone(),
                source: ProjectSource {
                    kind: if project.source_kind.is_empty() {
                        "local".into()
                    } else {
                        project.source_kind.clone()
                    },
                    url: project.source_url.clone(),
                    default_branch: project.default_branch.clone(),
                    base_commit: project.base_commit.clone(),
                },
                repository: project.repository.clone(),
                allowed_paths: config.allowed_paths.clone(),
                excluded_paths: config.excluded_paths.clone(),
                capabilities: config.capabilities.clone(),
                quality_profile: config.quality_profile.clone(),
                license_policy: config.license_policy.clone(),
                documentation_baseline: config.documentation_baseline.clone(),
                platforms: config.platforms.clone(),
                planning: config.planning.clone(),
                dependencies: config.dependencies.clone(),
                environment: config.environment.clone(),
                charter,
            });
        }

        let policy_view = self
            .agent_tool_grant_policy_view(&crate::agent_tools::ToolPolicyScopeRef::Deployment)
            .await?;
        let mut catalog_sources = Vec::new();
        for row in sqlx::query::query(
            "SELECT source_id,source_kind,display_name,source_uri,trusted,reason
             FROM agent_tool_catalog_sources ORDER BY source_id",
        )
        .fetch_all(&self.pool)
        .await?
        {
            let kind: String = row.try_get("source_kind")?;
            catalog_sources.push(PortableCatalogSource {
                source_id: row.try_get("source_id")?,
                source_kind: crate::agent_tools::AgentToolCatalogSourceKind::parse(&kind)
                    .ok_or(Error::Conflict("stored agent tool catalog source kind"))?,
                display_name: row.try_get("display_name")?,
                source_uri: row.try_get("source_uri")?,
                trusted: row.try_get::<i64, _>("trusted")? != 0,
                reason: row.try_get("reason")?,
            });
        }
        let mut catalog_overrides = Vec::new();
        for row in sqlx::query::query(
            "SELECT tool_id,source_id,capability_class,read_only,side_effects,tool_kind,
                    scope_requirement,schema_json,default_scope_json,roles_json,enabled
             FROM agent_tool_catalog_entries ORDER BY tool_id",
        )
        .fetch_all(&self.pool)
        .await?
        {
            let capability_class: String = row.try_get("capability_class")?;
            let tool_kind: String = row.try_get("tool_kind")?;
            let scope_requirement: String = row.try_get("scope_requirement")?;
            let schema_json: String = row.try_get("schema_json")?;
            let default_scope_json: String = row.try_get("default_scope_json")?;
            let roles_json: String = row.try_get("roles_json")?;
            catalog_overrides.push(PortableCatalogEntry {
                tool_id: row.try_get("tool_id")?,
                source_id: row.try_get("source_id")?,
                capability_class: crate::agent_tools::ToolCapabilityClass::parse(&capability_class)
                    .ok_or(Error::Conflict("stored tool capability class"))?,
                read_only: row.try_get::<i64, _>("read_only")? != 0,
                side_effects: row.try_get::<i64, _>("side_effects")? != 0,
                tool_kind: crate::tool_registry::ToolKind::parse(&tool_kind)
                    .ok_or(Error::Conflict("stored tool kind"))?,
                scope_requirement: crate::tool_registry::ToolScopeRequirement::parse(
                    &scope_requirement,
                )
                .ok_or(Error::Conflict("stored tool scope requirement"))?,
                schema: serde_json::from_str(&schema_json)
                    .map_err(|_| Error::Conflict("stored tool schema"))?,
                default_scope: serde_json::from_str(&default_scope_json)
                    .map_err(|_| Error::Conflict("stored tool default scope"))?,
                roles: serde_json::from_str(&roles_json)
                    .map_err(|_| Error::Conflict("stored tool roles"))?,
                enabled: row.try_get::<i64, _>("enabled")? != 0,
            });
        }
        let mut mcp_servers = Vec::new();
        for row in sqlx::query::query(
            "SELECT id,transport,endpoint,command_json,env_json,token_env,token_secret,
                    allow_loopback_http,enabled
             FROM mcp_server_configs ORDER BY id",
        )
        .fetch_all(&self.pool)
        .await?
        {
            let command_json: String = row.try_get("command_json")?;
            let env_json: String = row.try_get("env_json")?;
            mcp_servers.push(PortableMcpServer {
                id: row.try_get("id")?,
                transport: row.try_get("transport")?,
                endpoint: row.try_get("endpoint")?,
                command: serde_json::from_str(&command_json)
                    .map_err(|_| Error::Conflict("stored MCP command"))?,
                env: serde_json::from_str(&env_json)
                    .map_err(|_| Error::Conflict("stored MCP env"))?,
                token_env: row.try_get("token_env")?,
                token: row.try_get("token_secret")?,
                allow_loopback_http: row.try_get::<i64, _>("allow_loopback_http")? != 0,
                enabled: row.try_get::<i64, _>("enabled")? != 0,
            });
        }

        let github = match self.github_connection().await {
            Ok(record) => GitHubIntegration {
                token: record.credential_secret.clone(),
                default_branch: record.default_branch.clone(),
                login: record.login.clone(),
                scopes: record.scopes.clone(),
                scopes_reported: record.scopes_reported,
                enabled: record.enabled,
            },
            Err(Error::NotFound) => GitHubIntegration::default(),
            Err(error) => return Err(error),
        };

        let config = PortableConfig {
            schema_version: crate::portable_config::PORTABLE_CONFIG_SCHEMA_VERSION,
            runtime,
            access: access.clone(),
            providers,
            agents: AgentsConfig { routes },
            supervisor_policy,
            execution_profiles,
            execution_profile_defaults: defaults,
            projects,
            tools: ToolsSection {
                acquisition_policy: policy_view.policy.clone(),
                catalog_sources,
                catalog_overrides,
                mcp_servers,
            },
            integrations: crate::portable_config::IntegrationsSection {
                github,
                tailscale: access.tailscale,
            },
        };
        config
            .validate_with_insecure_git(allow_insecure_git)
            .map_err(|error| Error::Validation(error.to_string()))?;
        Ok(config)
    }

    /// Validate a portable config against the same domain rules used by import
    /// without mutating any database row.
    pub async fn validate_portable_config(
        &self,
        config: &PortableConfig,
        allow_insecure_git: bool,
    ) -> Result<ConfigSummary, Error> {
        config
            .validate_with_insecure_git(allow_insecure_git)
            .map_err(|error| Error::Validation(error.to_string()))?;
        Ok(config.summary(false))
    }

    /// Atomically replace configuration sections from a validated portable
    /// config. Active work causes a typed conflict. Work-state tables are
    /// never modified.
    pub async fn import_portable_config(
        &self,
        config: &PortableConfig,
        projects_root: Option<&Path>,
        allow_insecure_git: bool,
        actor: &str,
        source: &str,
        content_sha256: &str,
    ) -> Result<PortableConfigImport, Error> {
        config
            .validate_with_insecure_git(allow_insecure_git)
            .map_err(|error| Error::Validation(error.to_string()))?;
        validate_actor(actor)?;
        if source.trim().is_empty() || source.len() > 512 {
            return Err(Error::Invalid("config import source"));
        }
        if content_sha256.len() != 64
            || !content_sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(Error::Invalid("config import digest"));
        }

        // Resolve and revalidate every project repository before any mutation.
        let mut resolved_projects = Vec::with_capacity(config.projects.len());
        for project in &config.projects {
            let resolved = resolve_import_project(
                project,
                &config.integrations.github,
                projects_root,
                allow_insecure_git,
            )
            .await?;
            resolved_projects.push(resolved);
        }

        let now = Utc::now().to_rfc3339();
        let import_id = Uuid::new_v4().to_string();
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let connection = &mut *transaction;

        ensure_idle_for_import(connection).await?;
        ensure_no_existing_project_work(connection).await?;

        replace_runtime_and_access(connection, config, &now).await?;
        replace_providers(connection, &config.providers, actor, &now).await?;
        let cache = self.provider_model_cache();
        import_agent_configuration(connection, config, &cache, actor, &now).await?;
        import_execution_profiles(connection, config, actor, &now).await?;
        replace_projects(
            connection,
            &config.projects,
            &resolved_projects,
            actor,
            &now,
        )
        .await?;
        replace_tools(connection, &config.tools, actor, &now).await?;
        replace_integrations(connection, &config.integrations.github, &now).await?;

        let summary = config.summary(true);
        let summary_json = serde_json::to_string(&summary)
            .map_err(|_| Error::Invalid("config import summary encoding"))?;
        sqlx::query::query(
            "INSERT INTO config_imports
             (import_id,schema_version,source,content_sha256,summary_json,actor,imported_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
        )
        .bind(&import_id)
        .bind(i64::from(config.schema_version))
        .bind(source)
        .bind(content_sha256)
        .bind(&summary_json)
        .bind(actor)
        .bind(&now)
        .execute(&mut *connection)
        .await?;
        super::record_event(
            connection,
            "configuration",
            "config.imported",
            &format!(
                "import_id={import_id} schema_version={} sha256={} providers={} profiles={} projects={} tools={}",
                config.schema_version,
                content_sha256,
                summary.providers,
                summary.execution_profiles,
                summary.projects,
                summary.catalog_entries + summary.mcp_servers
            ),
        )
        .await?;
        match transaction.commit().await {
            Ok(()) => {}
            Err(sqlx::Error::Database(database))
                if database.is_foreign_key_violation()
                    || database.is_unique_violation()
                    || database.is_check_violation() =>
            {
                return Err(Error::Conflict(
                    "existing work state references configuration that cannot be replaced atomically",
                ));
            }
            Err(error) => return Err(error.into()),
        }
        Ok(PortableConfigImport {
            import_id,
            schema_version: config.schema_version,
            content_sha256: content_sha256.to_owned(),
            summary,
        })
    }

    /// Append one configuration audit event. Detail is bounded and must never
    /// carry secrets; callers pass only counts/hashes/identifiers.
    pub async fn record_config_event(
        &self,
        subject_id: &str,
        kind: &str,
        detail: &str,
    ) -> Result<(), Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        super::record_event(&mut transaction, subject_id, kind, detail).await?;
        transaction.commit().await?;
        Ok(())
    }

    /// Compute the stable digest used for import bookkeeping.
    pub fn portable_config_digest(config: &PortableConfig) -> String {
        let raw = serde_json::to_vec(config).unwrap_or_default();
        sha256_hex(&raw)
    }
}

fn validate_actor(actor: &str) -> Result<(), Error> {
    if actor.trim().is_empty() || actor.len() > 128 || actor.chars().any(char::is_control) {
        return Err(Error::Invalid("config import actor"));
    }
    Ok(())
}

fn provider_export(record: &ProviderSettingsRecord) -> Result<PortableProvider, Error> {
    let connection = record.provider_connection()?;
    Ok(PortableProvider {
        id: record.provider.clone(),
        adapter: record.kind.clone(),
        display_name: connection.display_name,
        base_url: record.base_url.clone(),
        api_key: record.credential_secret.clone(),
        auth_mode: record.auth_mode.clone(),
        default_model: record.model.clone(),
        models: connection.models,
        enabled: record.enabled,
        is_default: record.is_default,
        max_turns: record.max_turns,
        max_input_tokens: record.max_input_tokens,
        max_output_tokens: record.max_output_tokens,
        max_cost_micros: record.max_cost_micros,
        pricing: connection.pricing,
        funding: connection.funding,
        catalog: connection.catalog,
    })
}

struct ResolvedImportProject {
    id: String,
    repository: String,
    base_commit: String,
    identity: String,
    default_branch: String,
    remote_origin: String,
    source_kind: &'static str,
    source_url: String,
    source_key: String,
}

async fn resolve_import_project(
    project: &PortableProject,
    github: &GitHubIntegration,
    projects_root: Option<&Path>,
    allow_insecure_git: bool,
) -> Result<ResolvedImportProject, Error> {
    let explicit_path =
        (!project.repository.is_empty()).then(|| PathBuf::from(&project.repository));
    let repository_path = match explicit_path {
        Some(path) if path.exists() => path,
        _ => match project.source.kind.as_str() {
            "github" => {
                let (owner, repo) =
                    crate::github::repository_coordinates_from_url(&project.source.url).ok_or(
                        Error::Validation("GitHub project source URL is invalid".into()),
                    )?;
                let root = projects_root.ok_or(Error::Validation(
                    "restoring a GitHub project requires an absolute managed projects root".into(),
                ))?;
                let root = absolute_root(root)?;
                if github.token.is_empty() {
                    return Err(Error::Validation(
                        "restoring a GitHub project requires the imported GitHub token".into(),
                    ));
                }
                crate::project_import::import_github(&owner, &repo, &github.token, &root)
                    .await
                    .map_err(|error| Error::Repository(error.to_string()))?
            }
            "git" => {
                let root = projects_root.ok_or(Error::Validation(
                    "restoring a Git project requires an absolute managed projects root".into(),
                ))?;
                let root = absolute_root(root)?;
                crate::project_import::import(&project.source.url, &root, allow_insecure_git)
                    .await
                    .map_err(|error| Error::Repository(error.to_string()))?
            }
            "local" => {
                return Err(Error::Repository(format!(
                    "local project repository is unavailable: {}",
                    project.repository
                )));
            }
            _ => return Err(Error::Validation("project source kind is invalid".into())),
        },
    };
    let requested = repository_path.clone();
    let resolved =
        tokio::task::spawn_blocking(move || super::projects::resolve_repository(&requested))
            .await
            .map_err(|error| {
                Error::Repository(format!("repository resolution task failed: {error}"))
            })??;
    if !project.source.base_commit.is_empty()
        && !resolved
            .base_commit
            .eq_ignore_ascii_case(&project.source.base_commit)
    {
        return Err(Error::Conflict(
            "project base commit does not match the pinned source configuration",
        ));
    }
    let source_kind = match project.source.kind.as_str() {
        "local" => "local",
        "github" => "github",
        _ => "git",
    };
    let source_url = if source_kind == "local" {
        String::new()
    } else {
        project.source.url.clone()
    };
    let source_key = match source_kind {
        "local" => format!("local:{}", resolved.repository),
        "github" => format!("github:{}", project.source.url),
        _ => format!("git:{}", project.source.url),
    };
    let default_branch = if project.source.default_branch.is_empty() {
        resolved.branch
    } else {
        project.source.default_branch.clone()
    };
    Ok(ResolvedImportProject {
        id: if project.id.is_empty() {
            Uuid::new_v4().to_string()
        } else {
            project.id.clone()
        },
        repository: resolved.repository,
        base_commit: resolved.base_commit,
        identity: resolved.identity,
        default_branch,
        remote_origin: resolved.remote_origin,
        source_kind,
        source_url,
        source_key,
    })
}

fn absolute_root(root: &Path) -> Result<PathBuf, Error> {
    if !root.is_absolute() {
        return Err(Error::Validation(
            "managed projects root must be absolute".into(),
        ));
    }
    Ok(root.to_path_buf())
}

async fn ensure_idle_for_import(connection: &mut SqliteConnection) -> Result<(), Error> {
    let active_campaigns: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM campaigns
         WHERE status NOT IN ('CANCELLED','FAILED','COMPLETED','ACCEPTED','REJECTED')",
    )
    .fetch_one(&mut *connection)
    .await?;
    let active_runs: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM runs
         WHERE status NOT IN ('COMPLETED','FAILED','CANCELLED')",
    )
    .fetch_one(&mut *connection)
    .await?;
    let leases: i64 = sqlx::query_scalar::query_scalar("SELECT COUNT(*) FROM worker_leases")
        .fetch_one(&mut *connection)
        .await?;
    if active_campaigns > 0 || active_runs > 0 || leases > 0 {
        return Err(Error::Conflict(
            "active Campaign, Run or Worker lease exists; finish or cancel work before importing configuration",
        ));
    }
    Ok(())
}

async fn ensure_no_existing_project_work(connection: &mut SqliteConnection) -> Result<(), Error> {
    let work_references: i64 = sqlx::query_scalar::query_scalar(
        "SELECT
           (SELECT COUNT(*) FROM actions)
         + (SELECT COUNT(*) FROM intake_requests)
         + (SELECT COUNT(*) FROM lead_requests)
         + (SELECT COUNT(*) FROM environment_plans)
         + (SELECT COUNT(*) FROM environment_specs)",
    )
    .fetch_one(&mut *connection)
    .await?;
    if work_references > 0 {
        return Err(Error::Conflict(
            "existing work-state records reference Projects; configuration replacement requires a fresh or work-free database",
        ));
    }
    Ok(())
}

async fn replace_runtime_and_access(
    connection: &mut SqliteConnection,
    config: &PortableConfig,
    now: &str,
) -> Result<(), Error> {
    let runtime_json = serde_json::to_string(&config.runtime)
        .map_err(|_| Error::Invalid("runtime config encoding"))?;
    let access_json = serde_json::to_string(&config.access)
        .map_err(|_| Error::Invalid("access config encoding"))?;
    let updated = sqlx::query::query(
        "UPDATE factory_settings
         SET runtime_config_json=?1, access_config_json=?2, updated_at=?3
         WHERE id=1",
    )
    .bind(&runtime_json)
    .bind(&access_json)
    .bind(now)
    .execute(&mut *connection)
    .await?
    .rows_affected();
    if updated == 0 {
        sqlx::query::query(
            "INSERT INTO factory_settings
             (id,updated_at,runtime_config_json,access_config_json)
             VALUES (1,?1,?2,?3)",
        )
        .bind(now)
        .bind(&runtime_json)
        .bind(&access_json)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

async fn replace_providers(
    connection: &mut SqliteConnection,
    providers: &[PortableProvider],
    actor: &str,
    now: &str,
) -> Result<(), Error> {
    sqlx::query::query("DELETE FROM provider_settings")
        .execute(&mut *connection)
        .await?;
    for provider in providers {
        let metadata = ProviderConnectionMetadata {
            display_name: provider.display_name.clone(),
            models: provider.models.clone(),
            funding: Some(provider.funding.clone()),
            catalog: Some(provider.catalog.clone()),
        };
        let metadata_json = serde_json::to_string(&metadata)
            .map_err(|_| Error::Invalid("provider metadata encoding"))?;
        let fingerprint = if provider.api_key.is_empty() {
            String::new()
        } else {
            crate::secrets::credential_fingerprint(&provider.api_key)
        };
        sqlx::query::query(
            "INSERT INTO provider_settings
             (provider,kind,model,base_url,auth_mode,credential_secret,
              credential_fingerprint,metadata_json,enabled,is_default,max_turns,
              max_input_tokens,max_output_tokens,max_cost_micros,
              input_micros_per_million,output_micros_per_million,revision,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,1,?17)",
        )
        .bind(&provider.id)
        .bind(&provider.adapter)
        .bind(&provider.default_model)
        .bind(&provider.base_url)
        .bind(&provider.auth_mode)
        .bind(&provider.api_key)
        .bind(&fingerprint)
        .bind(&metadata_json)
        .bind(i64::from(u8::from(provider.enabled)))
        .bind(i64::from(u8::from(provider.is_default)))
        .bind(i64::from(provider.max_turns))
        .bind(i64::try_from(provider.max_input_tokens).unwrap_or(i64::MAX))
        .bind(i64::try_from(provider.max_output_tokens).unwrap_or(i64::MAX))
        .bind(i64::try_from(provider.max_cost_micros).unwrap_or(i64::MAX))
        .bind(i64::try_from(provider.pricing.input_micros_per_million).unwrap_or(i64::MAX))
        .bind(i64::try_from(provider.pricing.output_micros_per_million).unwrap_or(i64::MAX))
        .bind(now)
        .execute(&mut *connection)
        .await?;
        let declared_context = provider
            .max_input_tokens
            .saturating_add(provider.max_output_tokens)
            .max(1);
        let declared_output = provider.max_output_tokens.max(1);
        if !provider.default_model.trim().is_empty() {
            sqlx::query::query(
                "INSERT OR IGNORE INTO agent_model_capabilities
                 (provider,model,declared_supports_structured_output,declared_supports_tool_calls,
                  declared_max_context_tokens,declared_max_output_tokens,declaration_source,
                  verified_supports_structured_output,verified_supports_tool_calls,
                  verified_at,verification_source,evidence_ref,verification_applied_at,updated_at)
                 VALUES (?1,?2,1,1,?3,?4,'PROVIDER_SETTINGS',0,0,'','','','',?5)",
            )
            .bind(&provider.id)
            .bind(&provider.default_model)
            .bind(i64::try_from(declared_context).unwrap_or(i64::MAX))
            .bind(i64::try_from(declared_output).unwrap_or(i64::MAX))
            .bind(now)
            .execute(&mut *connection)
            .await?;
        }
        // Configuration import is not an Owner provider edit; record a bounded
        // non-secret audit row through the existing provider audit projection.
        sqlx::query::query(
            "INSERT INTO provider_settings_audit
             (audit_id,provider,revision,action,actor,detail,created_at)
             VALUES (?1,?2,1,'config_imported',?3,?4,?5)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&provider.id)
        .bind(actor)
        .bind(format!(
            "adapter={} model={} enabled={} default={}",
            provider.adapter, provider.default_model, provider.enabled, provider.is_default
        ))
        .bind(now)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

async fn replace_projects(
    connection: &mut SqliteConnection,
    projects: &[PortableProject],
    resolved: &[ResolvedImportProject],
    actor: &str,
    now: &str,
) -> Result<(), Error> {
    sqlx::query::query("DELETE FROM project_configs")
        .execute(&mut *connection)
        .await?;
    sqlx::query::query("DELETE FROM project_github_bindings")
        .execute(&mut *connection)
        .await?;
    sqlx::query::query("DELETE FROM project_sync_states")
        .execute(&mut *connection)
        .await?;
    sqlx::query::query("DROP TRIGGER IF EXISTS autonomy_charters_immutable_delete")
        .execute(&mut *connection)
        .await?;
    sqlx::query::query("DELETE FROM autonomy_charters")
        .execute(&mut *connection)
        .await?;
    sqlx::query::query("DROP TRIGGER IF EXISTS delivery_policies_append_only_delete")
        .execute(&mut *connection)
        .await?;
    sqlx::query::query("DELETE FROM delivery_policies")
        .execute(&mut *connection)
        .await?;
    sqlx::query::query("DELETE FROM agentic_owner_charters")
        .execute(&mut *connection)
        .await?;
    sqlx::query::query("DELETE FROM projects")
        .execute(&mut *connection)
        .await?;
    sqlx::query::query(
        "CREATE TRIGGER autonomy_charters_immutable_delete
         BEFORE DELETE ON autonomy_charters
         BEGIN SELECT RAISE(ABORT, 'autonomy charters are never deleted'); END",
    )
    .execute(&mut *connection)
    .await?;
    sqlx::query::query(
        "CREATE TRIGGER delivery_policies_append_only_delete
         BEFORE DELETE ON delivery_policies
         BEGIN SELECT RAISE(ABORT, 'delivery policies are append-only'); END",
    )
    .execute(&mut *connection)
    .await?;

    let mut seen_ids = BTreeSet::new();
    for (project, resolved) in projects.iter().zip(resolved.iter()) {
        if !seen_ids.insert(resolved.id.as_str()) {
            return Err(Error::Validation("duplicate imported project id".into()));
        }
        sqlx::query::query(
            "INSERT INTO projects
             (id,repository,base_commit,created_at,identity,name,source_kind,source_url,
              source_key,source_visibility,default_branch,remote_origin)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'',?10,?11)",
        )
        .bind(&resolved.id)
        .bind(&resolved.repository)
        .bind(&resolved.base_commit)
        .bind(now)
        .bind(&resolved.identity)
        .bind(&project.name)
        .bind(resolved.source_kind)
        .bind(&resolved.source_url)
        .bind(&resolved.source_key)
        .bind(&resolved.default_branch)
        .bind(&resolved.remote_origin)
        .execute(&mut *connection)
        .await?;
        let allowed_paths = if project.allowed_paths.is_empty() {
            vec![".".to_owned()]
        } else {
            project.allowed_paths.clone()
        };
        let config = crate::lead::ProjectConfig {
            project_id: resolved.id.clone(),
            revision: 1,
            config_hash: String::new(),
            repository: resolved.repository.clone(),
            base_commit: resolved.base_commit.clone(),
            allowed_paths,
            excluded_paths: project.excluded_paths.clone(),
            capabilities: project.capabilities.clone(),
            quality_profile: project.quality_profile.clone(),
            license_policy: project.license_policy.clone(),
            dependencies: project.dependencies.clone(),
            environment: project.environment.clone(),
            documentation_baseline: project.documentation_baseline.clone(),
            platforms: project.platforms.clone(),
            planning: project.planning.clone(),
            active: true,
            updated_at: now.to_owned(),
        };
        let config = crate::lead::ProjectConfig {
            config_hash: config.compute_hash(),
            ..config
        };
        super::project_configs::write_project_config(connection, &config).await?;
        if let Some(portable) = &project.charter {
            let charter = portable.charter_at(&resolved.id, 1, now);
            charter
                .validate()
                .map_err(|error| Error::Validation(error.to_string()))?;
            let content_json = serde_json::to_string(&charter)
                .map_err(|_| Error::Invalid("autonomy charter encoding"))?;
            sqlx::query::query(
                "INSERT INTO autonomy_charters
                 (charter_id,project_id,revision,content_hash,content_json,active,created_by,created_at)
                 VALUES (?1,?2,1,?3,?4,1,?5,?6)",
            )
            .bind(Uuid::new_v4().to_string())
            .bind(&resolved.id)
            .bind(&charter.content_hash)
            .bind(&content_json)
            .bind(actor)
            .bind(now)
            .execute(&mut *connection)
            .await?;
        }
    }
    Ok(())
}

async fn replace_tools(
    connection: &mut SqliteConnection,
    tools: &ToolsSection,
    actor: &str,
    now: &str,
) -> Result<(), Error> {
    for source in &tools.catalog_sources {
        restore_catalog_source(connection, source, actor, now).await?;
    }
    for entry in &tools.catalog_overrides {
        restore_catalog_entry(connection, entry, actor, now).await?;
    }
    restore_tool_policy(connection, tools, actor, now).await?;
    sqlx::query::query("DELETE FROM mcp_server_configs")
        .execute(&mut *connection)
        .await?;
    for server in &tools.mcp_servers {
        let command_json = serde_json::to_string(&server.command)
            .map_err(|_| Error::Invalid("MCP command encoding"))?;
        let env_json =
            serde_json::to_string(&server.env).map_err(|_| Error::Invalid("MCP env encoding"))?;
        sqlx::query::query(
            "INSERT INTO mcp_server_configs
             (id,transport,endpoint,command_json,env_json,token_env,token_secret,
              allow_loopback_http,enabled,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        )
        .bind(&server.id)
        .bind(&server.transport)
        .bind(&server.endpoint)
        .bind(command_json)
        .bind(env_json)
        .bind(&server.token_env)
        .bind(&server.token)
        .bind(i64::from(u8::from(server.allow_loopback_http)))
        .bind(i64::from(u8::from(server.enabled)))
        .bind(now)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

async fn restore_catalog_source(
    connection: &mut SqliteConnection,
    source: &PortableCatalogSource,
    actor: &str,
    now: &str,
) -> Result<(), Error> {
    let existing: Option<(i64,)> = sqlx::query_as::query_as(
        "SELECT trusted FROM agent_tool_catalog_sources WHERE source_id=?1",
    )
    .bind(&source.source_id)
    .fetch_optional(&mut *connection)
    .await?;
    match existing {
        Some((trusted,)) => {
            if source.trusted && trusted == 0 {
                sqlx::query::query(
                    "UPDATE agent_tool_catalog_sources
                     SET trusted=1,revision=revision+1 WHERE source_id=?1",
                )
                .bind(&source.source_id)
                .execute(&mut *connection)
                .await?;
            }
        }
        None => {
            sqlx::query::query(
                "INSERT INTO agent_tool_catalog_sources
                 (source_id,source_kind,display_name,source_uri,trusted,revision,
                  registered_by,registered_at,reason)
                 VALUES (?1,?2,?3,?4,?5,1,?6,?7,?8)",
            )
            .bind(&source.source_id)
            .bind(source.source_kind.as_str())
            .bind(&source.display_name)
            .bind(&source.source_uri)
            .bind(i64::from(u8::from(source.trusted)))
            .bind(actor)
            .bind(now)
            .bind(if source.reason.is_empty() {
                "portable configuration import"
            } else {
                &source.reason
            })
            .execute(&mut *connection)
            .await?;
        }
    }
    Ok(())
}

async fn restore_catalog_entry(
    connection: &mut SqliteConnection,
    entry: &PortableCatalogEntry,
    actor: &str,
    now: &str,
) -> Result<(), Error> {
    let existing: Option<(String,)> =
        sqlx::query_as::query_as("SELECT tool_id FROM agent_tool_catalog_entries WHERE tool_id=?1")
            .bind(&entry.tool_id)
            .fetch_optional(&mut *connection)
            .await?;
    if existing.is_some() {
        // Catalog entries are immutable; imported catalog preserves the
        // existing validated identity instead of rewriting it.
        return Ok(());
    }
    for role in &entry.roles {
        let exists: Option<(String,)> =
            sqlx::query_as::query_as("SELECT role FROM agent_role_definitions WHERE role=?1")
                .bind(role)
                .fetch_optional(&mut *connection)
                .await?;
        if exists.is_none() {
            return Err(Error::Validation(format!(
                "catalog tool {} references unknown role {role}",
                entry.tool_id
            )));
        }
    }
    let schema_json = serde_json::to_string(&entry.schema)
        .map_err(|_| Error::Invalid("catalog schema encoding"))?;
    let schema_sha = crate::agent_tools::schema_sha256(&entry.schema);
    let default_scope_json = serde_json::to_string(&entry.default_scope)
        .map_err(|_| Error::Invalid("catalog scope encoding"))?;
    let roles_json = serde_json::to_string(&entry.roles)
        .map_err(|_| Error::Invalid("catalog roles encoding"))?;
    sqlx::query::query(
        "INSERT INTO agent_tool_catalog_entries
         (tool_id,source_id,capability_class,read_only,side_effects,tool_kind,
          scope_requirement,schema_json,schema_sha256,default_scope_json,roles_json,
          enabled,registered_by,registered_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
    )
    .bind(&entry.tool_id)
    .bind(&entry.source_id)
    .bind(entry.capability_class.as_str())
    .bind(i64::from(u8::from(entry.read_only)))
    .bind(i64::from(u8::from(entry.side_effects)))
    .bind(entry.tool_kind.as_str())
    .bind(entry.scope_requirement.as_str())
    .bind(schema_json)
    .bind(&schema_sha)
    .bind(default_scope_json)
    .bind(roles_json)
    .bind(i64::from(u8::from(entry.enabled)))
    .bind(actor)
    .bind(now)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

async fn restore_tool_policy(
    connection: &mut SqliteConnection,
    tools: &ToolsSection,
    actor: &str,
    now: &str,
) -> Result<(), Error> {
    let policy = tools.acquisition_policy.clone().normalized();
    policy
        .validate()
        .map_err(|error| Error::Validation(format!("tool acquisition policy: {error}")))?;
    let head: Option<(i64, i64)> = sqlx::query_as::query_as(
        "SELECT current_revision,default_revision FROM agent_tool_grant_policy_heads
         WHERE scope_kind='DEPLOYMENT' AND scope_id=''",
    )
    .fetch_optional(&mut *connection)
    .await?;
    let (next, default_revision) = match head {
        Some((current, default)) => (current.max(default) + 1, default),
        None => (1, 1),
    };
    let manifest = crate::agent_tools::policy_source_manifest(&policy);
    let manifest_json =
        serde_json::to_string(&manifest).map_err(|_| Error::Invalid("policy manifest encoding"))?;
    let trusted_json = serde_json::to_string(&policy.trusted_sources)
        .map_err(|_| Error::Invalid("policy sources encoding"))?;
    let auto_json = serde_json::to_string(
        &policy
            .auto_grant_classes
            .iter()
            .map(|class| class.as_str())
            .collect::<Vec<_>>(),
    )
    .map_err(|_| Error::Invalid("policy auto classes encoding"))?;
    let owner_json = serde_json::to_string(
        &policy
            .owner_grant_classes
            .iter()
            .map(|class| class.as_str())
            .collect::<Vec<_>>(),
    )
    .map_err(|_| Error::Invalid("policy owner classes encoding"))?;
    sqlx::query::query(
        "INSERT INTO agent_tool_grant_policy_revisions
         (scope_kind,scope_id,revision,enabled,trusted_sources_json,
          auto_grant_classes_json,owner_grant_classes_json,max_grants_per_attempt,
          grant_ttl_secs,max_ttl_secs,max_replans_before_escalation,on_missing_tool,
          source_manifest_json,created_by,reason,created_at)
         VALUES ('DEPLOYMENT','',?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,'portable configuration import',?13)",
    )
    .bind(next)
    .bind(i64::from(u8::from(policy.enabled)))
    .bind(trusted_json)
    .bind(auto_json)
    .bind(owner_json)
    .bind(policy.max_grants_per_attempt.map(i64::from))
    .bind(i64::from(policy.grant_ttl_secs))
    .bind(i64::from(policy.max_ttl_secs))
    .bind(policy.max_replans_before_escalation.map(i64::from))
    .bind(policy.on_missing_tool.as_str())
    .bind(manifest_json)
    .bind(actor)
    .bind(now)
    .execute(&mut *connection)
    .await?;
    sqlx::query::query(
        "INSERT INTO agent_tool_grant_policy_heads
         (scope_kind,scope_id,current_revision,default_revision,updated_at)
         VALUES ('DEPLOYMENT','',?1,?2,?3)
         ON CONFLICT(scope_kind,scope_id) DO UPDATE SET
           current_revision=excluded.current_revision,updated_at=excluded.updated_at",
    )
    .bind(next)
    .bind(default_revision)
    .bind(now)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

async fn import_agent_configuration(
    connection: &mut SqliteConnection,
    config: &PortableConfig,
    cache: &crate::provider_catalog::ProviderModelCache,
    actor: &str,
    now: &str,
) -> Result<(), Error> {
    // Validate every reviewer override against the provider and reviewer
    // route facts imported in this transaction. An imported model whose
    // capabilities are only declared (not yet probe-verified) is persisted so
    // configuration restore is complete; runtime routing stays fail-closed
    // until the Core capability registry verifies it.
    if let Some(reviewer) = &config.agents.routes.reviewer {
        for route in reviewer.specialization_overrides.values() {
            if let Err(error) = super::agent_roles::validate_reviewer_route_override_in_tx(
                &mut *connection,
                cache,
                &route.provider,
                &route.model,
                route.thinking,
            )
            .await
                && !matches!(
                    error,
                    Error::AgentRole(crate::agent_roles::AgentRoleError::CapabilityUnverified(_))
                )
            {
                return Err(error);
            }
        }
    }

    let current_routes = load_current_role_routes(&mut *connection).await?;
    for role in SEEDED_ROLES {
        let route_config = if role == "reviewer" {
            config
                .agents
                .routes
                .reviewer
                .as_ref()
                .map(|reviewer| AgentRouteConfig {
                    provider: reviewer.provider.clone(),
                    model: reviewer.model.clone(),
                    thinking: reviewer.thinking,
                })
        } else {
            config.agents.routes.route(role).cloned()
        };
        let Some(route_config) = route_config else {
            continue;
        };
        let definition = load_role_definition(&mut *connection, role).await?;
        let current = current_routes.get(role);
        let mut route = current
            .map(|current| current.route.clone())
            .unwrap_or_else(|| default_route(&definition));
        route.enabled = true;
        route.provider = route_config.provider.clone();
        route.model = route_config.model.clone();
        route.thinking = route_config.thinking;
        route.tool_pack = definition.default_tool_pack;
        route.fallback_policy = AgentFallbackPolicy::FailClosed;
        route.fallback = None;
        route.validate_shape(&definition)?;
        if current.is_some_and(|current| current.route == route) {
            continue;
        }
        let head = load_role_head(&mut *connection, role).await?;
        let next = head.next_revision()?;
        insert_role_revision(
            &mut *connection,
            role,
            next,
            crate::agent_roles::AgentConfigSource::Explicit,
            &route,
            actor,
            now,
        )
        .await?;
        sqlx::query::query(
            "UPDATE agent_role_route_heads
                 SET current_revision=?1, source='EXPLICIT', updated_at=?2
                 WHERE role=?3",
        )
        .bind(i64::from(next))
        .bind(now)
        .bind(role)
        .execute(&mut *connection)
        .await?;
        insert_audit(
            &mut *connection,
            Some(role),
            None,
            "role_route_imported",
            actor,
            &format!(
                "revision={next} source=EXPLICIT provider={}/{}",
                route.provider, route.model
            ),
            now,
        )
        .await?;
    }

    if let Some(reviewer) = &config.agents.routes.reviewer {
        let existing = load_reviewer_route_overrides(&mut *connection).await?;
        for specialization in ReviewerSpecialization::ALL {
            let desired = reviewer.specialization_overrides.get(&specialization);
            let previous = existing.get(&specialization);
            match (desired, previous) {
                (Some(desired), _) => {
                    if previous.is_some_and(|previous| {
                        previous.provider == desired.provider
                            && previous.model == desired.model
                            && previous.thinking == desired.thinking
                    }) {
                        continue;
                    }
                    let next = previous
                        .map(|previous| previous.revision)
                        .unwrap_or(0)
                        .checked_add(1)
                        .ok_or(Error::Conflict("reviewer route override revision overflow"))?;
                    sqlx::query::query(
                            "INSERT INTO agent_reviewer_route_override_revisions
                             (specialization,revision,source,provider,model,thinking,actor,created_at)
                             VALUES (?1,?2,'EXPLICIT',?3,?4,?5,?6,?7)",
                        )
                        .bind(specialization.as_str())
                        .bind(i64::from(next))
                        .bind(&desired.provider)
                        .bind(&desired.model)
                        .bind(desired.thinking.as_str())
                        .bind(actor)
                        .bind(now)
                        .execute(&mut *connection)
                        .await?;
                    sqlx::query::query(
                        "INSERT INTO agent_reviewer_route_override_heads
                             (specialization,current_revision,source,updated_at)
                             VALUES (?1,?2,'EXPLICIT',?3)
                             ON CONFLICT(specialization) DO UPDATE SET
                               current_revision=excluded.current_revision,
                               source=excluded.source,
                               updated_at=excluded.updated_at",
                    )
                    .bind(specialization.as_str())
                    .bind(i64::from(next))
                    .bind(now)
                    .execute(&mut *connection)
                    .await?;
                    insert_audit(
                        &mut *connection,
                        Some("reviewer"),
                        None,
                        "reviewer_override_imported",
                        actor,
                        &format!(
                            "specialization={} revision={next} provider={}/{} thinking={}",
                            specialization.as_str(),
                            desired.provider,
                            desired.model,
                            desired.thinking.as_str()
                        ),
                        now,
                    )
                    .await?;
                }
                (None, Some(previous)) => {
                    sqlx::query::query(
                        "DELETE FROM agent_reviewer_route_override_heads
                             WHERE specialization=?1",
                    )
                    .bind(specialization.as_str())
                    .execute(&mut *connection)
                    .await?;
                    insert_audit(
                        &mut *connection,
                        Some("reviewer"),
                        None,
                        "reviewer_override_cleared",
                        actor,
                        &format!(
                            "specialization={} previous_revision={}",
                            specialization.as_str(),
                            previous.revision
                        ),
                        now,
                    )
                    .await?;
                }
                (None, None) => {}
            }
        }
    }

    if let Some(policy) = &config.supervisor_policy {
        let (effective, _) = load_supervisor_policy(&mut *connection).await?;
        if &effective != policy {
            let head = load_policy_head(&mut *connection, "supervisor").await?;
            let next = head.next_revision()?;
            insert_supervisor_policy_revision(
                &mut *connection,
                next,
                crate::agent_roles::AgentConfigSource::Explicit,
                policy,
                actor,
                now,
            )
            .await?;
            update_policy_head(&mut *connection, "supervisor", next, false, now).await?;
            insert_audit(
                &mut *connection,
                None,
                Some("supervisor"),
                "policy_imported",
                actor,
                &format!("revision={next} source=EXPLICIT"),
                now,
            )
            .await?;
        }
    }

    Ok(())
}

async fn import_execution_profiles(
    connection: &mut SqliteConnection,
    config: &PortableConfig,
    actor: &str,
    now: &str,
) -> Result<(), Error> {
    let rows = sqlx::query::query(
        "SELECT p.id,p.current_revision,p.archived,r.content_json,r.content_hash,r.schema_version
             FROM execution_profiles p
             JOIN execution_profile_revisions r
               ON r.profile_id=p.id AND r.revision=p.current_revision",
    )
    .fetch_all(&mut *connection)
    .await?;
    let mut existing_profiles = std::collections::BTreeMap::new();
    for row in rows.iter() {
        let id: String = row.try_get("id")?;
        let revision = u32::try_from(row.try_get::<i64, _>("current_revision")?)
            .map_err(|_| Error::Conflict("stored execution profile revision is invalid"))?;
        let archived = row.try_get::<i64, _>("archived")? != 0;
        let content_json: String = row.try_get("content_json")?;
        let content_hash: String = row.try_get("content_hash")?;
        let schema_version = u32::try_from(row.try_get::<i64, _>("schema_version")?)
            .map_err(|_| Error::Conflict("stored execution profile schema version is invalid"))?;
        let content = decode_profile_content(schema_version, &content_json)?;
        if existing_profiles
            .insert(content.name.clone(), (id, revision, content_hash, archived))
            .is_some()
        {
            return Err(Error::Conflict(
                "duplicate execution profile name in the database",
            ));
        }
    }
    let desired_names: std::collections::BTreeSet<&str> = config
        .execution_profiles
        .iter()
        .map(|profile| profile.name.as_str())
        .collect();
    let mut profile_ids: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    for profile in &config.execution_profiles {
        let hash = profile.validate_and_hash()?;
        let content_json =
            serde_json::to_string(profile).map_err(|_| Error::Invalid("profile encoding"))?;
        match existing_profiles.get(&profile.name) {
            Some((id, revision, existing_hash, archived)) => {
                if existing_hash == &hash {
                    profile_ids.insert(profile.name.clone(), id.clone());
                    if *archived {
                        sqlx::query::query(
                            "UPDATE execution_profiles
                                 SET archived=0, updated_at=?1
                                 WHERE id=?2",
                        )
                        .bind(now)
                        .bind(id)
                        .execute(&mut *connection)
                        .await?;
                        insert_profile_audit(
                            &mut *connection,
                            id,
                            Some(*revision),
                            "reactivated",
                            actor,
                            &format!("content_hash={hash}"),
                            now,
                        )
                        .await?;
                    }
                    continue;
                }
                let next = revision
                    .checked_add(1)
                    .ok_or(Error::Conflict("execution profile revision overflow"))?;
                let revision_id = Uuid::new_v4().to_string();
                sqlx::query::query(
                        "INSERT INTO execution_profile_revisions
                         (revision_id,profile_id,revision,content_json,content_hash,actor,created_at,schema_version)
                         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                    )
                    .bind(&revision_id)
                    .bind(id)
                    .bind(i64::from(next))
                    .bind(&content_json)
                    .bind(&hash)
                    .bind(actor)
                    .bind(now)
                    .bind(i64::from(EXECUTION_PROFILE_SCHEMA_VERSION))
                    .execute(&mut *connection)
                    .await?;
                sqlx::query::query(
                    "UPDATE execution_profiles
                         SET current_revision=?1, content_hash=?2, archived=0, updated_at=?3
                         WHERE id=?4",
                )
                .bind(i64::from(next))
                .bind(&hash)
                .bind(now)
                .bind(id)
                .execute(&mut *connection)
                .await?;
                insert_profile_audit(
                    &mut *connection,
                    id,
                    Some(next),
                    "imported",
                    actor,
                    &format!("revision={next} content_hash={hash}"),
                    now,
                )
                .await?;
                profile_ids.insert(profile.name.clone(), id.clone());
            }
            None => {
                let id = Uuid::new_v4().to_string();
                let revision_id = Uuid::new_v4().to_string();
                sqlx::query::query(
                    "INSERT INTO execution_profiles
                         (id,current_revision,content_hash,created_at,updated_at,archived)
                         VALUES (?1,1,?2,?3,?3,0)",
                )
                .bind(&id)
                .bind(&hash)
                .bind(now)
                .execute(&mut *connection)
                .await?;
                sqlx::query::query(
                        "INSERT INTO execution_profile_revisions
                         (revision_id,profile_id,revision,content_json,content_hash,actor,created_at,schema_version)
                         VALUES (?1,?2,1,?3,?4,?5,?6,?7)",
                    )
                    .bind(&revision_id)
                    .bind(&id)
                    .bind(&content_json)
                    .bind(&hash)
                    .bind(actor)
                    .bind(now)
                    .bind(i64::from(EXECUTION_PROFILE_SCHEMA_VERSION))
                    .execute(&mut *connection)
                    .await?;
                insert_profile_audit(
                    &mut *connection,
                    &id,
                    Some(1),
                    "imported",
                    actor,
                    &format!("content_hash={hash}"),
                    now,
                )
                .await?;
                profile_ids.insert(profile.name.clone(), id);
            }
        }
    }
    for (name, (id, revision, content_hash, archived)) in &existing_profiles {
        if !archived && !desired_names.contains(name.as_str()) {
            sqlx::query::query(
                "UPDATE execution_profiles
                     SET archived=1, updated_at=?1
                     WHERE id=?2",
            )
            .bind(now)
            .bind(id)
            .execute(&mut *connection)
            .await?;
            insert_profile_audit(
                &mut *connection,
                id,
                Some(*revision),
                "archived",
                actor,
                &format!("absent from portable config; content_hash={content_hash}"),
                now,
            )
            .await?;
        }
    }

    // Defaults are replaced by the document's bindings.
    sqlx::query::query("DELETE FROM execution_profile_defaults")
        .execute(&mut *connection)
        .await?;
    if let Some(global) = &config.execution_profile_defaults.global {
        let profile_id = profile_ids
            .get(global)
            .ok_or(Error::Conflict("global default profile is missing"))?;
        sqlx::query::query(
            "INSERT INTO execution_profile_defaults
                 (scope,project_id,profile_id,actor,updated_at)
                 VALUES ('global',NULL,?1,?2,?3)",
        )
        .bind(profile_id)
        .bind(actor)
        .bind(now)
        .execute(&mut *connection)
        .await?;
    }
    for (project_id, profile_name) in &config.execution_profile_defaults.projects {
        let profile_id = profile_ids
            .get(profile_name)
            .ok_or(Error::Conflict("project default profile is missing"))?;
        ensure_project(&mut *connection, project_id).await?;
        sqlx::query::query(
            "INSERT INTO execution_profile_defaults
                 (scope,project_id,profile_id,actor,updated_at)
                 VALUES ('project',?1,?2,?3,?4)",
        )
        .bind(project_id)
        .bind(profile_id)
        .bind(actor)
        .bind(now)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

fn empty_routes() -> AgentRoutesConfig {
    AgentRoutesConfig {
        lead: None,
        triage: None,
        planner: None,
        spec_manager: None,
        explorer: None,
        librarian: None,
        implementer: None,
        repairer: None,
        reviewer: None,
        operation_manager: None,
    }
}

fn default_route(definition: &crate::agent_roles::AgentRoleDefinition) -> AgentRoleRoute {
    AgentRoleRoute {
        enabled: false,
        provider: String::new(),
        model: String::new(),
        base_url: String::new(),
        thinking: AgentThinking::Default,
        max_input_tokens: 90_000,
        max_output_tokens: 32_768,
        timeout_seconds: 300,
        max_retries: 2,
        tool_pack: definition.default_tool_pack,
        max_concurrency: if definition.is_reviewer { 2 } else { 1 },
        fallback_policy: AgentFallbackPolicy::FailClosed,
        fallback: None,
    }
}

async fn replace_integrations(
    connection: &mut SqliteConnection,
    github: &GitHubIntegration,
    now: &str,
) -> Result<(), Error> {
    sqlx::query::query("DELETE FROM github_connections")
        .execute(&mut *connection)
        .await?;
    if github.token.is_empty() {
        return Ok(());
    }
    let login = &github.login;
    let scopes_json =
        serde_json::to_string(&github.scopes).map_err(|_| Error::Invalid("GitHub scopes"))?;
    let fingerprint = crate::secrets::credential_fingerprint(&github.token);
    sqlx::query::query(
        "INSERT INTO github_connections
         (id,login,scopes_json,scopes_reported,credential_secret,credential_fingerprint,
          default_branch,enabled,revision,verified_at,revoked_at,rate_limited_until,
          created_at,updated_at)
         VALUES ('default',?1,?2,?3,?4,?5,?6,?7,1,?8,NULL,NULL,?8,?8)",
    )
    .bind(login)
    .bind(scopes_json)
    .bind(i64::from(u8::from(github.scopes_reported)))
    .bind(&github.token)
    .bind(&fingerprint)
    .bind(&github.default_branch)
    .bind(i64::from(u8::from(github.enabled)))
    .bind(now)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::portable_config::PortableConfig;
    use serde_json::{Value, json};

    fn temp_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "factory-portable-{label}-{}.sqlite",
            Uuid::new_v4()
        ))
    }

    fn git(repo: &Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn repository() -> (PathBuf, String) {
        let root = std::env::temp_dir().join(format!("factory-portable-repo-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["config", "user.email", "fixture@example.invalid"]);
        git(&root, &["config", "user.name", "Fixture"]);
        std::fs::write(root.join("seed.txt"), "seed\n").unwrap();
        git(&root, &["add", "--all"]);
        git(&root, &["commit", "-qm", "seed"]);
        let commit = String::from_utf8(
            std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["rev-parse", "HEAD"])
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap();
        (root, commit.trim().to_owned())
    }

    fn example_value(repo: &Path, commit: &str) -> Value {
        let mut value: Value = serde_json::from_slice(
            &std::fs::read(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../factory.example.json"
            ))
            .unwrap(),
        )
        .unwrap();
        value["projects"][0]["source"] = json!({
            "kind": "local",
            "url": "",
            "defaultBranch": "main",
            "baseCommit": commit,
        });
        value["projects"][0]["repository"] = json!(repo.to_string_lossy());
        value["projects"][0]["id"] = json!("project-roundtrip");
        value["providers"][0]["apiKey"] = json!("provider-secret-1234567890");
        value["integrations"]["github"] = json!({
            "token": "ghp_configtoken1234567890",
            "defaultBranch": "main",
            "login": "octo",
            "scopes": ["repo"],
            "scopesReported": true,
            "enabled": true,
        });
        value["tools"]["mcpServers"] = json!([{
            "id": "local-docs",
            "transport": "http",
            "endpoint": "https://mcp.example.invalid/mcp",
            "tokenEnv": "DOCS_MCP_TOKEN",
            "token": "mcp-token-secret-1234567890",
            "enabled": true,
        }]);
        value["tools"]["catalogSources"] = json!([{
            "sourceId": "custom-tools",
            "sourceKind": "MCP_SERVER",
            "displayName": "Custom tools",
            "sourceUri": "https://mcp.example.invalid/meta",
            "trusted": true,
            "reason": "portable config test",
        }]);
        value["tools"]["catalogOverrides"] = json!([{
            "toolId": "custom-tools.ping",
            "sourceId": "custom-tools",
            "capabilityClass": "MCP_READONLY",
            "readOnly": true,
            "sideEffects": false,
            "toolKind": "MCP_TOOL",
            "scopeRequirement": "NONE",
            "schema": {
                "type": "object",
                "properties": {"target": {"type": "string"}},
                "required": ["target"],
                "additionalProperties": false
            },
            "defaultScope": {},
            "roles": ["implementer"],
            "enabled": true,
        }]);
        value
    }

    #[tokio::test]
    async fn export_import_roundtrip_restores_every_section_without_work_state() {
        let (repo, commit) = repository();
        let value = example_value(&repo, &commit);
        let config =
            PortableConfig::parse_and_validate(&serde_json::to_vec(&value).unwrap()).unwrap();

        let source_path = temp_path("source");
        let source = crate::db::Database::open(&source_path).await.unwrap();
        let digest = crate::db::Database::portable_config_digest(&config);
        let imported = source
            .import_portable_config(&config, None, false, "owner", "test", &digest)
            .await
            .unwrap();
        assert_eq!(imported.summary.providers, 2);
        assert_eq!(imported.summary.secret_providers, 2);
        assert!(imported.summary.github_configured);
        assert_eq!(imported.summary.mcp_servers, 1);
        source
            .insert_event_for_test(
                "work-state-marker",
                "action.created",
                "objective-marker-should-not-export",
            )
            .await
            .unwrap();

        let exported = source.export_portable_config(false).await.unwrap();
        let encoded = serde_json::to_string(&exported).unwrap();
        assert!(encoded.contains("provider-secret-1234567890"));
        assert!(encoded.contains("ghp_configtoken1234567890"));
        assert!(encoded.contains("mcp-token-secret-1234567890"));
        assert!(!encoded.contains("objective-marker-should-not-export"));
        assert!(encoded.contains("custom-tools.ping"));

        // Validate summary never contains a secret.
        let summary_json = serde_json::to_string(&exported.summary(false)).unwrap();
        assert!(!summary_json.contains("provider-secret"));
        assert!(!summary_json.contains("ghp_configtoken"));
        assert!(!summary_json.contains("mcp-token-secret"));

        // Import into a fresh database and verify all sections round-trip.
        let target_path = temp_path("target");
        let target = crate::db::Database::open(&target_path).await.unwrap();
        let imported_target = target
            .import_portable_config(&exported, None, false, "owner", "test-restore", &digest)
            .await
            .unwrap();
        assert_eq!(imported_target.summary.providers, 2);
        let exported_again = target.export_portable_config(false).await.unwrap();
        assert_eq!(exported_again, exported);

        // Re-importing the same complete file over the now-configured database
        // is atomic and produces the same durable configuration.
        target
            .import_portable_config(
                &exported_again,
                None,
                false,
                "owner",
                "test-reimport",
                &digest,
            )
            .await
            .unwrap();
        assert_eq!(
            target.export_portable_config(false).await.unwrap(),
            exported
        );

        // Work-state tables are neither restored nor modified. The target has
        // no source work rows and only its own config.imported audit event.
        let work_count: (i64,) = sqlx::query_as::query_as(
            "SELECT (SELECT COUNT(*) FROM actions) + (SELECT COUNT(*) FROM campaigns)
                  + (SELECT COUNT(*) FROM runs) + (SELECT COUNT(*) FROM attempts)",
        )
        .fetch_one(&target.pool)
        .await
        .unwrap();
        assert_eq!(work_count.0, 0);
        let event_kinds: Vec<(String,)> =
            sqlx::query_as::query_as("SELECT kind FROM events ORDER BY sequence")
                .fetch_all(&target.pool)
                .await
                .unwrap();
        assert_eq!(
            event_kinds
                .into_iter()
                .map(|(kind,)| kind)
                .collect::<Vec<_>>(),
            vec!["config.imported".to_owned(), "config.imported".to_owned()]
        );
        source.close().await;
        target.close().await;
        let _ = std::fs::remove_file(source_path);
        let _ = std::fs::remove_file(target_path);
        let _ = std::fs::remove_dir_all(repo);
    }

    #[tokio::test]
    async fn invalid_or_partial_files_apply_nothing_and_active_work_conflicts() {
        let (repo, commit) = repository();
        let mut value = example_value(&repo, &commit);
        let config =
            PortableConfig::parse_and_validate(&serde_json::to_vec(&value).unwrap()).unwrap();
        let path = temp_path("atomic");
        let db = crate::db::Database::open(&path).await.unwrap();
        let digest = crate::db::Database::portable_config_digest(&config);
        db.import_portable_config(&config, None, false, "owner", "test", &digest)
            .await
            .unwrap();
        let before = db.export_portable_config(false).await.unwrap();

        // Parse/validation failure cannot change the database.
        value["unexpected"] = json!(true);
        assert!(PortableConfig::parse_and_validate(&serde_json::to_vec(&value).unwrap()).is_err());
        assert_eq!(db.export_portable_config(false).await.unwrap(), before);
        value.as_object_mut().unwrap().remove("unexpected");

        // Repository base-commit mismatch fails atomically after domain
        // validation and leaves existing configuration untouched.
        value["projects"][0]["source"]["baseCommit"] = json!("b".repeat(40));
        let mismatch =
            PortableConfig::parse_and_validate(&serde_json::to_vec(&value).unwrap()).unwrap();
        let error = db
            .import_portable_config(
                &mismatch,
                None,
                false,
                "owner",
                "test",
                &crate::db::Database::portable_config_digest(&mismatch),
            )
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Conflict(_)));
        assert_eq!(db.export_portable_config(false).await.unwrap(), before);

        // Active work refuses import with a typed conflict and no mutation.
        sqlx::query::query(
            "INSERT INTO actions
             (id,project_id,objective,provider,model,risk,status,objective_sha256,created_at)
             VALUES ('action-active','project-roundtrip','objective','p','m','R0',
                     'BLOCKED_AUTHORIZATION',?1,?2)",
        )
        .bind("a".repeat(64))
        .bind(Utc::now().to_rfc3339())
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO campaigns (id,action_id,status,created_at)
             VALUES ('campaign-active','action-active','AUTHORIZED',?1)",
        )
        .bind(Utc::now().to_rfc3339())
        .execute(&db.pool)
        .await
        .unwrap();
        let conflict = db
            .import_portable_config(&config, None, false, "owner", "test", &digest)
            .await
            .unwrap_err();
        assert!(matches!(conflict, Error::Conflict(_)));
        assert_eq!(db.export_portable_config(false).await.unwrap(), before);

        db.close().await;
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_dir_all(repo);
    }

    #[tokio::test]
    async fn migration_0121_removes_legacy_ciphertext_columns_and_adds_bookkeeping() {
        let path = temp_path("migration");
        let db = crate::db::Database::open(&path).await.unwrap();
        for (table, forbidden) in [
            ("provider_settings", "credential_ciphertext"),
            ("provider_settings", "credential_nonce"),
            ("github_connections", "credential_ciphertext"),
            ("github_connections", "credential_nonce"),
        ] {
            let count: (i64,) = sqlx::query_as::query_as(&format!(
                "SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name=?"
            ))
            .bind(forbidden)
            .fetch_one(&db.pool)
            .await
            .unwrap();
            assert_eq!(count.0, 0, "{table} still has {forbidden}");
        }
        for table in ["provider_settings", "github_connections"] {
            let count: (i64,) = sqlx::query_as::query_as(&format!(
                "SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name='credential_secret'"
            ))
            .fetch_one(&db.pool)
            .await
            .unwrap();
            assert_eq!(count.0, 1);
        }
        for table in ["config_imports", "mcp_server_configs"] {
            let exists: (i64,) = sqlx::query_as::query_as(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?",
            )
            .bind(table)
            .fetch_one(&db.pool)
            .await
            .unwrap();
            assert_eq!(exists.0, 1);
        }
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
