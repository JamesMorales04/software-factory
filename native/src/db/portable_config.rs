//! Durable export/import of the canonical portable configuration.
//!
//! Export round-trips the policy-only profiles, their global/project default
//! bindings, `agents.routes` (including reviewer specialization overrides) and
//! the always-active supervisor policy. Import validates the whole document
//! first and applies it in one transaction; it never imports work state or
//! dynamic skills.
//!
//! Import semantics are explicit and convergent:
//!
//! - routes, the supervisor policy and present execution profiles are merged
//!   as immutable revisions (unchanged content is a no-op);
//! - absent execution profiles are archived, and profiles with the same name
//!   are reactivated;
//! - execution-profile defaults are replaced by the document's bindings, so an
//!   absent/empty defaults section clears all defaults.
//!
//! Re-exporting after an import is therefore deterministic and idempotent.

use chrono::Utc;
use sqlx::row::Row;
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
use super::{Database, Error};
use crate::agent_roles::{
    AgentFallbackPolicy, AgentRoleRoute, AgentThinking, ReviewerSpecialization, SEEDED_ROLES,
};
use crate::portable_config::{
    AgentRouteConfig, AgentRoutesConfig, AgentsConfig, ExecutionProfileDefaultsConfig,
    PortableConfig, ReviewerRouteConfig,
};

impl Database {
    pub async fn export_portable_config(&self) -> Result<PortableConfig, Error> {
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
        let config = PortableConfig {
            agents: AgentsConfig { routes },
            supervisor_policy,
            execution_profiles,
            execution_profile_defaults: defaults,
        };
        config.validate()?;
        Ok(config)
    }

    pub async fn import_portable_config(
        &self,
        config: &PortableConfig,
        actor: &str,
    ) -> Result<(), Error> {
        config.validate()?;
        validate_actor(actor)?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let now = Utc::now().to_rfc3339();

        // Validate every reviewer override against current provider,
        // capability and reviewer-route facts inside this transaction before
        // persisting any revision.
        if let Some(reviewer) = &config.agents.routes.reviewer {
            let cache = self.provider_model_cache();
            for route in reviewer.specialization_overrides.values() {
                super::agent_roles::validate_reviewer_route_override_in_tx(
                    &mut transaction,
                    &cache,
                    &route.provider,
                    &route.model,
                    route.thinking,
                )
                .await?;
            }
        }

        let current_routes = load_current_role_routes(&mut transaction).await?;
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
            let definition = load_role_definition(&mut transaction, role).await?;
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
            let head = load_role_head(&mut transaction, role).await?;
            let next = head.next_revision()?;
            insert_role_revision(
                &mut transaction,
                role,
                next,
                crate::agent_roles::AgentConfigSource::Explicit,
                &route,
                actor,
                &now,
            )
            .await?;
            sqlx::query::query(
                "UPDATE agent_role_route_heads
                 SET current_revision=?1, source='EXPLICIT', updated_at=?2
                 WHERE role=?3",
            )
            .bind(i64::from(next))
            .bind(&now)
            .bind(role)
            .execute(&mut *transaction)
            .await?;
            insert_audit(
                &mut transaction,
                Some(role),
                None,
                "role_route_imported",
                actor,
                &format!(
                    "revision={next} source=EXPLICIT provider={}/{}",
                    route.provider, route.model
                ),
                &now,
            )
            .await?;
        }

        if let Some(reviewer) = &config.agents.routes.reviewer {
            let existing = load_reviewer_route_overrides(&mut transaction).await?;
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
                        .bind(&now)
                        .execute(&mut *transaction)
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
                        .bind(&now)
                        .execute(&mut *transaction)
                        .await?;
                        insert_audit(
                            &mut transaction,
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
                            &now,
                        )
                        .await?;
                    }
                    (None, Some(previous)) => {
                        sqlx::query::query(
                            "DELETE FROM agent_reviewer_route_override_heads
                             WHERE specialization=?1",
                        )
                        .bind(specialization.as_str())
                        .execute(&mut *transaction)
                        .await?;
                        insert_audit(
                            &mut transaction,
                            Some("reviewer"),
                            None,
                            "reviewer_override_cleared",
                            actor,
                            &format!(
                                "specialization={} previous_revision={}",
                                specialization.as_str(),
                                previous.revision
                            ),
                            &now,
                        )
                        .await?;
                    }
                    (None, None) => {}
                }
            }
        }

        if let Some(policy) = &config.supervisor_policy {
            let (effective, _) = load_supervisor_policy(&mut transaction).await?;
            if &effective != policy {
                let head = load_policy_head(&mut transaction, "supervisor").await?;
                let next = head.next_revision()?;
                insert_supervisor_policy_revision(
                    &mut transaction,
                    next,
                    crate::agent_roles::AgentConfigSource::Explicit,
                    policy,
                    actor,
                    &now,
                )
                .await?;
                update_policy_head(&mut transaction, "supervisor", next, false, &now).await?;
                insert_audit(
                    &mut transaction,
                    None,
                    Some("supervisor"),
                    "policy_imported",
                    actor,
                    &format!("revision={next} source=EXPLICIT"),
                    &now,
                )
                .await?;
            }
        }

        let rows = sqlx::query::query(
            "SELECT p.id,p.current_revision,p.archived,r.content_json,r.content_hash,r.schema_version
             FROM execution_profiles p
             JOIN execution_profile_revisions r
               ON r.profile_id=p.id AND r.revision=p.current_revision",
        )
        .fetch_all(&mut *transaction)
        .await?;
        let mut existing_profiles = std::collections::BTreeMap::new();
        for row in rows.iter() {
            let id: String = row.try_get("id")?;
            let revision = u32::try_from(row.try_get::<i64, _>("current_revision")?)
                .map_err(|_| Error::Conflict("stored execution profile revision is invalid"))?;
            let archived = row.try_get::<i64, _>("archived")? != 0;
            let content_json: String = row.try_get("content_json")?;
            let content_hash: String = row.try_get("content_hash")?;
            let schema_version =
                u32::try_from(row.try_get::<i64, _>("schema_version")?).map_err(|_| {
                    Error::Conflict("stored execution profile schema version is invalid")
                })?;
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
                            .bind(&now)
                            .bind(id)
                            .execute(&mut *transaction)
                            .await?;
                            insert_profile_audit(
                                &mut transaction,
                                id,
                                Some(*revision),
                                "reactivated",
                                actor,
                                &format!("content_hash={hash}"),
                                &now,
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
                    .bind(&now)
                    .bind(i64::from(EXECUTION_PROFILE_SCHEMA_VERSION))
                    .execute(&mut *transaction)
                    .await?;
                    sqlx::query::query(
                        "UPDATE execution_profiles
                         SET current_revision=?1, content_hash=?2, archived=0, updated_at=?3
                         WHERE id=?4",
                    )
                    .bind(i64::from(next))
                    .bind(&hash)
                    .bind(&now)
                    .bind(id)
                    .execute(&mut *transaction)
                    .await?;
                    insert_profile_audit(
                        &mut transaction,
                        id,
                        Some(next),
                        "imported",
                        actor,
                        &format!("revision={next} content_hash={hash}"),
                        &now,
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
                    .bind(&now)
                    .execute(&mut *transaction)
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
                    .bind(&now)
                    .bind(i64::from(EXECUTION_PROFILE_SCHEMA_VERSION))
                    .execute(&mut *transaction)
                    .await?;
                    insert_profile_audit(
                        &mut transaction,
                        &id,
                        Some(1),
                        "imported",
                        actor,
                        &format!("content_hash={hash}"),
                        &now,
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
                .bind(&now)
                .bind(id)
                .execute(&mut *transaction)
                .await?;
                insert_profile_audit(
                    &mut transaction,
                    id,
                    Some(*revision),
                    "archived",
                    actor,
                    &format!("absent from portable config; content_hash={content_hash}"),
                    &now,
                )
                .await?;
            }
        }

        // Defaults are replaced by the document's bindings.
        sqlx::query::query("DELETE FROM execution_profile_defaults")
            .execute(&mut *transaction)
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
            .bind(&now)
            .execute(&mut *transaction)
            .await?;
        }
        for (project_id, profile_name) in &config.execution_profile_defaults.projects {
            let profile_id = profile_ids
                .get(profile_name)
                .ok_or(Error::Conflict("project default profile is missing"))?;
            ensure_project(&mut transaction, project_id).await?;
            sqlx::query::query(
                "INSERT INTO execution_profile_defaults
                 (scope,project_id,profile_id,actor,updated_at)
                 VALUES ('project',?1,?2,?3,?4)",
            )
            .bind(project_id)
            .bind(profile_id)
            .bind(actor)
            .bind(&now)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }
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

fn validate_actor(actor: &str) -> Result<(), Error> {
    if actor.trim().is_empty() || actor.len() > 128 || actor.trim() != actor {
        return Err(Error::Invalid("portable config actor"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution_policy::{OperationLimits, ProgressPolicy};
    use crate::execution_profile::{
        AutoStartPolicy, ExecutionProfileCategory, ExecutionProfileContent, ReviewPolicy,
    };
    use std::num::NonZeroU32;
    use uuid::Uuid;

    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "factory-portable-config-{label}-{}",
                Uuid::new_v4()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn path(&self) -> std::path::PathBuf {
            self.0.join("factory.sqlite")
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn profile(name: &str) -> ExecutionProfileContent {
        ExecutionProfileContent {
            name: name.into(),
            description: "portable config test profile".into(),
            category: ExecutionProfileCategory::Balanced,
            operations: OperationLimits {
                model_request_timeout_secs: NonZeroU32::new(300).unwrap(),
                tool_call_timeout_secs: NonZeroU32::new(600).unwrap(),
                max_request_bytes: NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                max_response_bytes: NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                max_generation_tokens: NonZeroU32::new(8_192).unwrap(),
                max_in_flight_operations: NonZeroU32::new(4).unwrap(),
            },
            progress: ProgressPolicy {
                diagnose_after_stagnant_checkpoints: NonZeroU32::new(2).unwrap(),
                escalate_after_unsuccessful_replans: NonZeroU32::new(1).unwrap(),
                observation_timeout_secs: NonZeroU32::new(300).unwrap(),
                autonomy: Default::default(),
            },
            auto_start: AutoStartPolicy {
                enabled: false,
                risk_classes: Vec::new(),
            },
            review_policy: ReviewPolicy::default(),
        }
    }

    fn example_config() -> PortableConfig {
        let raw = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../factory.example.json"
        ))
        .unwrap();
        PortableConfig::import_json(&raw).unwrap()
    }

    async fn seeded_db(dir: &TempDir) -> Database {
        let db = Database::open(&dir.path()).await.unwrap();
        for (role, provider, model) in [
            ("lead", "opencode-go", "deepseek-v4.1-flash"),
            ("implementer", "opencode-go", "deepseek-v4.1-flash"),
            ("reviewer", "codex", "gpt-6-luna"),
        ] {
            db.seed_agent_role_route_fixture(role, provider, model)
                .await
                .unwrap();
        }
        db
    }

    fn base_config_with_profile(
        name: &str,
        global: Option<&str>,
        project: Option<&str>,
    ) -> PortableConfig {
        let mut config = example_config();
        config.execution_profiles = vec![profile(name)];
        config.execution_profile_defaults = ExecutionProfileDefaultsConfig {
            global: global.map(str::to_owned),
            projects: project
                .map(|project_id| {
                    [(project_id.to_owned(), name.to_owned())]
                        .into_iter()
                        .collect()
                })
                .unwrap_or_default(),
        };
        config
    }

    #[tokio::test]
    async fn import_and_export_roundtrip_the_canonical_config() {
        let dir = TempDir::new("roundtrip");
        let db = seeded_db(&dir).await;
        let config = example_config();
        db.import_portable_config(&config, "owner").await.unwrap();
        let exported = db.export_portable_config().await.unwrap();
        assert_eq!(exported, config);
        assert_eq!(
            exported
                .agents
                .routes
                .reviewer
                .as_ref()
                .unwrap()
                .route_for(ReviewerSpecialization::Security)
                .provider,
            "codex"
        );
        assert_eq!(
            exported
                .agents
                .routes
                .reviewer
                .as_ref()
                .unwrap()
                .route_for(ReviewerSpecialization::Functional)
                .provider,
            "opencode-go"
        );
        assert!(exported.execution_profiles[0].name == "Balanced");
        db.close().await;
    }

    #[tokio::test]
    async fn import_replaces_absent_profiles_and_defaults_and_converges() {
        let dir = TempDir::new("dirty");
        let db = seeded_db(&dir).await;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES ('project-1','/fixture','base',?1,'')",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let keep = db
            .create_execution_profile(&profile("Keep"), "owner")
            .await
            .unwrap();
        let drop = db
            .create_execution_profile(&profile("Drop"), "owner")
            .await
            .unwrap();
        db.set_execution_profile_default(&drop.id, None, "owner")
            .await
            .unwrap();
        db.set_execution_profile_default(&keep.id, Some("project-1"), "owner")
            .await
            .unwrap();

        let config = base_config_with_profile("Imported", Some("Imported"), Some("project-1"));
        db.import_portable_config(&config, "owner").await.unwrap();
        let exported = db.export_portable_config().await.unwrap();
        assert_eq!(exported, config);
        let archived: Vec<(i64, i64)> = sqlx::query_as::query_as(
            "SELECT current_revision,archived FROM execution_profiles p
             JOIN execution_profile_revisions r ON r.profile_id=p.id AND r.revision=p.current_revision
             WHERE r.content_json LIKE '%\"name\":\"Keep\"%'
                OR r.content_json LIKE '%\"name\":\"Drop\"%'
             ORDER BY archived",
        )
        .fetch_all(&db.pool)
        .await
        .unwrap();
        assert_eq!(archived.len(), 2);
        assert!(archived.iter().all(|(_, archived)| *archived == 1));
        let revision_count: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM execution_profile_revisions")
                .fetch_one(&db.pool)
                .await
                .unwrap();

        db.import_portable_config(&config, "owner").await.unwrap();
        let revision_count_after: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM execution_profile_revisions")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(revision_count_after, revision_count);
        assert_eq!(db.export_portable_config().await.unwrap(), config);
        db.close().await;
    }

    #[tokio::test]
    async fn import_rejects_invalid_reviewer_override_before_mutating_state() {
        let dir = TempDir::new("invalid-override");
        let db = seeded_db(&dir).await;
        let mut config = base_config_with_profile("Imported", None, None);
        config
            .agents
            .routes
            .reviewer
            .as_mut()
            .unwrap()
            .specialization_overrides
            .insert(
                ReviewerSpecialization::Security,
                AgentRouteConfig {
                    provider: "codex".into(),
                    model: "gpt-6-luna".into(),
                    thinking: crate::agent_roles::AgentThinking::High,
                },
            );
        // Disable the provider while keeping the stored capability declaration.
        let settings = db.provider_settings("codex").await.unwrap();
        db.save_provider_settings(
            &super::super::ProviderSettingsWrite {
                provider: settings.provider.clone(),
                kind: settings.kind.clone(),
                model: settings.model.clone(),
                base_url: settings.base_url.clone(),
                auth_mode: settings.auth_mode.clone(),
                credential_ciphertext: settings.credential_ciphertext.clone(),
                credential_nonce: settings.credential_nonce.clone(),
                credential_fingerprint: settings.credential_fingerprint.clone(),
                enabled: false,
                is_default: settings.is_default,
                max_turns: settings.max_turns,
                max_input_tokens: settings.max_input_tokens,
                max_output_tokens: settings.max_output_tokens,
                max_cost_micros: settings.max_cost_micros,
                input_micros_per_million: settings.input_micros_per_million,
                output_micros_per_million: settings.output_micros_per_million,
            },
            "test-owner",
        )
        .await
        .unwrap();
        let error = db
            .import_portable_config(&config, "owner")
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                Error::AgentRole(crate::agent_roles::AgentRoleError::ProviderDisabled(_))
            ),
            "{error:?}"
        );
        assert!(db.execution_profiles().await.unwrap().is_empty());
        db.close().await;
    }
}
