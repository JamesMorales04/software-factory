use super::Error;
use crate::execution_policy::ProgressPolicy;
use crate::portable_config::AccessSection;
use crate::runtime_config::{
    EnvironmentBuilderSettings, RuntimeConfig, StoragePolicy, bound_text_payload,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::Row;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FactorySettings {
    pub semantic_review_enabled: bool,
    pub office_port: u16,
    pub default_execution_profile: String,
    pub storage: StoragePolicy,
    pub progress: ProgressPolicy,
    pub environment_builder: EnvironmentBuilderSettings,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RuntimeConfigUpdate {
    #[serde(default)]
    pub storage: Option<StoragePolicy>,
    #[serde(default)]
    pub progress: Option<ProgressPolicy>,
    #[serde(default)]
    pub environment_builder: Option<EnvironmentBuilderSettings>,
}

impl RuntimeConfigUpdate {
    pub fn apply(&self, config: &mut RuntimeConfig) {
        if let Some(storage) = &self.storage {
            config.storage = storage.clone();
        }
        if let Some(progress) = &self.progress {
            config.progress = *progress;
        }
        if let Some(environment_builder) = &self.environment_builder {
            config.environment_builder = environment_builder.clone();
        }
    }
}

pub(super) async fn storage_policy_in(
    connection: &mut sqlx_sqlite::SqliteConnection,
) -> Result<StoragePolicy, Error> {
    let row: Option<(String,)> =
        sqlx::query_as::query_as("SELECT runtime_config_json FROM factory_settings WHERE id=1")
            .fetch_optional(&mut *connection)
            .await?;
    let stored = row.map(|(raw,)| raw);
    let config = RuntimeConfig::resolve(stored.as_deref(), &|name| std::env::var(name).ok())
        .map_err(Error::Validation)?;
    Ok(config.storage)
}

impl super::Database {
    async fn stored_runtime_config(&self) -> Result<RuntimeConfig, Error> {
        let row: Option<(String,)> =
            sqlx::query::query("SELECT runtime_config_json FROM factory_settings WHERE id=1")
                .fetch_optional(&self.pool)
                .await?
                .map(|row| (row.try_get::<String, _>(0).unwrap_or_else(|_| "{}".into()),));
        let stored = row.map(|(raw,)| raw);
        RuntimeConfig::resolve(stored.as_deref(), &|_| None).map_err(Error::Validation)
    }

    /// Effective runtime configuration: `env > config-file > persisted > defaults`.
    pub async fn runtime_config(&self) -> Result<RuntimeConfig, Error> {
        let row: Option<(String,)> =
            sqlx::query::query("SELECT runtime_config_json FROM factory_settings WHERE id=1")
                .fetch_optional(&self.pool)
                .await?
                .map(|row| (row.try_get::<String, _>(0).unwrap_or_else(|_| "{}".into()),));
        let stored = row.map(|(raw,)| raw);
        let configured =
            crate::portable_config::configured_runtime_from_env().map_err(Error::Validation)?;
        RuntimeConfig::resolve_with_config(stored.as_deref(), configured.as_ref(), &|name| {
            std::env::var(name).ok()
        })
        .map_err(Error::Validation)
    }

    /// Effective local/Tailscale access configuration:
    /// `env > config-file > stored > local-default`.
    pub async fn access_config(&self) -> Result<AccessSection, Error> {
        let row: Option<(String,)> =
            sqlx::query_as::query_as("SELECT access_config_json FROM factory_settings WHERE id=1")
                .fetch_optional(&self.pool)
                .await?;
        let stored = row.map(|(raw,)| raw);
        let configured =
            crate::portable_config::load_configured_local_file(&|name| std::env::var(name).ok())
                .map_err(|error| Error::Validation(error.to_string()))?;
        crate::portable_config::resolve_access_config(
            stored.as_deref(),
            configured.as_ref().map(|config| &config.access),
            &|name| std::env::var(name).ok(),
        )
        .map_err(Error::Validation)
    }

    pub async fn factory_settings(&self) -> Result<FactorySettings, Error> {
        let row: Option<(String,)> =
            sqlx::query_as::query_as("SELECT updated_at FROM factory_settings WHERE id=1")
                .fetch_optional(&self.pool)
                .await?;
        let (updated_at,) = row.ok_or(Error::NotFound)?;
        let runtime = self.runtime_config().await?;
        Ok(FactorySettings {
            // Semantic review is always enabled. The legacy column is retained
            // only for migration compatibility.
            semantic_review_enabled: true,
            office_port: runtime.office_port,
            default_execution_profile: runtime.default_execution_profile,
            storage: runtime.storage,
            progress: runtime.progress,
            environment_builder: runtime.environment_builder,
            updated_at,
        })
    }

    pub async fn update_factory_settings(
        &self,
        semantic_review_enabled: bool,
        actor: &str,
    ) -> Result<FactorySettings, Error> {
        self.update_factory_settings_with_config(semantic_review_enabled, None, actor)
            .await
    }

    pub async fn update_factory_settings_with_config(
        &self,
        semantic_review_enabled: bool,
        update: Option<RuntimeConfigUpdate>,
        actor: &str,
    ) -> Result<FactorySettings, Error> {
        if actor.trim().is_empty() || actor.len() > 128 {
            return Err(Error::Invalid("runtime settings"));
        }
        if !semantic_review_enabled {
            return Err(Error::Conflict(
                "semantic review is always enabled and cannot be disabled",
            ));
        }
        let mut runtime = self.stored_runtime_config().await?;
        if let Some(update) = update {
            update.apply(&mut runtime);
        }
        runtime.validate().map_err(Error::Validation)?;
        let runtime_json =
            serde_json::to_string(&runtime).map_err(|_| Error::Invalid("runtime settings"))?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "UPDATE factory_settings
             SET semantic_review_enabled=1, runtime_config_json=?1, updated_at=?2
             WHERE id=1",
        )
        .bind(&runtime_json)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        super::record_event(
            &mut transaction,
            "factory-settings",
            "settings.runtime_updated",
            &format!(
                "semantic_review_enabled=true (always on); runtime_config={}",
                bound_text_payload(&runtime_json, 512)
            ),
        )
        .await?;
        transaction.commit().await?;
        self.factory_settings().await
    }

    /// Apply configured retention to a small explicit allowlist of rebuildable
    /// ephemeral cache tables. Immutable evidence, configuration and audit
    /// tables are never pruned. `retention_days = None` is a no-op.
    pub async fn apply_storage_retention(
        &self,
        policy: &StoragePolicy,
        now: chrono::DateTime<Utc>,
    ) -> Result<u64, Error> {
        let Some(days) = policy.retention_days else {
            return Ok(0);
        };
        let cutoff = now - chrono::Duration::days(i64::from(days));
        let cutoff = cutoff.to_rfc3339();
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        // Only safe derived/ephemeral caches:
        // - project_discoveries is rebuildable advisory discovery cache;
        // - github_issue_page_etags is a rebuildable HTTP cache with no durable
        //   evidence semantics (purged when retention is enabled).
        let discoveries =
            sqlx::query::query("DELETE FROM project_discoveries WHERE scanned_at < ?1")
                .bind(&cutoff)
                .execute(&mut *transaction)
                .await?
                .rows_affected();
        let etags = sqlx::query::query("DELETE FROM github_issue_page_etags")
            .execute(&mut *transaction)
            .await?
            .rows_affected();
        transaction.commit().await?;
        Ok(discoveries + etags)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::runtime_config::StoragePolicy;

    async fn temp_db(label: &str) -> (Database, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "factory-runtime-settings-{label}-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        (db, path)
    }

    #[tokio::test]
    async fn runtime_settings_persist_storage_progress_and_platforms() {
        let (db, path) = temp_db("persist").await;
        let defaults = db.factory_settings().await.unwrap();
        assert_eq!(defaults.storage.retention_days, None);
        assert_eq!(defaults.storage.event_page_size, 200);
        assert_eq!(
            defaults.environment_builder.default_platform,
            "x86_64-linux"
        );

        let storage = StoragePolicy {
            event_page_size: 50,
            max_payload_bytes: 512,
            retention_days: Some(14),
            ..StoragePolicy::default()
        };
        let progress = ProgressPolicy {
            enabled: false,
            action: crate::execution_policy::ProgressAction::Pause,
            ..ProgressPolicy::default()
        };
        let environment_builder = EnvironmentBuilderSettings {
            image: String::new(),
            digest: String::new(),
            default_platform: "aarch64-linux".into(),
            platforms: vec!["aarch64-linux".into(), "x86_64-linux".into()],
            default_nixpkgs: String::new(),
        };
        let updated = db
            .update_factory_settings_with_config(
                true,
                Some(RuntimeConfigUpdate {
                    storage: Some(storage.clone()),
                    progress: Some(progress),
                    environment_builder: Some(environment_builder.clone()),
                }),
                "owner",
            )
            .await
            .unwrap();
        assert_eq!(updated.storage, storage);
        assert!(!updated.progress.enabled);
        assert_eq!(
            updated.environment_builder.default_platform,
            "aarch64-linux"
        );
        assert_eq!(db.runtime_config().await.unwrap().storage, storage);

        let invalid = db
            .update_factory_settings_with_config(
                true,
                Some(RuntimeConfigUpdate {
                    storage: Some(StoragePolicy {
                        event_page_size: 0,
                        ..StoragePolicy::default()
                    }),
                    ..RuntimeConfigUpdate::default()
                }),
                "owner",
            )
            .await;
        assert!(matches!(invalid, Err(Error::Validation(_))));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn events_page_bounds_payload_and_retention_only_prunes_ephemeral_caches() {
        let (db, path) = temp_db("events-retention").await;
        let _ = db
            .update_factory_settings_with_config(
                true,
                Some(RuntimeConfigUpdate {
                    storage: Some(StoragePolicy {
                        event_page_size: 2,
                        max_payload_bytes: 256,
                        ..StoragePolicy::default()
                    }),
                    ..RuntimeConfigUpdate::default()
                }),
                "owner",
            )
            .await
            .unwrap();
        for index in 0..5 {
            db.insert_event_for_test(
                "subject-page",
                "action.created",
                &format!("detail-{index}-{}", "x".repeat(2_000)),
            )
            .await
            .unwrap();
        }
        let page = db.events_page(0, 2).await.unwrap();
        assert_eq!(page.events.len(), 2);
        assert!(page.has_more);
        assert_eq!(page.next_cursor, Some(page.events[1].sequence));
        assert!(page.events.iter().all(|event| event.detail.len() <= 256));
        assert!(page.events[0].detail.contains("truncated sha256="));
        let rest = db.events_page(page.next_cursor.unwrap(), 2).await.unwrap();
        assert_eq!(rest.events.len(), 2);
        assert!(rest.events[0].sequence > page.events[1].sequence);

        let now = chrono::Utc::now();
        let old = (now - chrono::Duration::days(60)).to_rfc3339();
        let fresh = (now - chrono::Duration::days(1)).to_rfc3339();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES ('project-retention','/tmp/repo-retention',?1,?2,'')",
        )
        .bind("a".repeat(40))
        .bind(&fresh)
        .execute(&db.pool)
        .await
        .unwrap();
        for (commit, scanned) in [("old", &old), ("new", &fresh)] {
            sqlx::query::query(
                "INSERT INTO project_discoveries(project_id,base_commit,discovery_json,scanned_at)
                 VALUES ('project-retention',?1,'{}',?2)
                 ON CONFLICT(project_id) DO UPDATE SET base_commit=excluded.base_commit,
                   discovery_json=excluded.discovery_json, scanned_at=excluded.scanned_at",
            )
            .bind(commit)
            .bind(scanned)
            .execute(&db.pool)
            .await
            .unwrap();
        }
        sqlx::query::query(
            "INSERT INTO github_issue_page_etags(project_id,page,etag)
             VALUES ('project-retention',1,'etag')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let event_count_before = db.events().await.unwrap().len();

        let no_op = db
            .apply_storage_retention(&StoragePolicy::default(), now)
            .await
            .unwrap();
        assert_eq!(no_op, 0);

        let policy = StoragePolicy {
            retention_days: Some(30),
            ..StoragePolicy::default()
        };
        db.apply_storage_retention(&policy, now).await.unwrap();
        let remaining: (String,) = sqlx::query_as::query_as(
            "SELECT scanned_at FROM project_discoveries WHERE project_id='project-retention'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(remaining.0, fresh);
        let etags: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM github_issue_page_etags")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(etags.0, 0);
        assert_eq!(db.events().await.unwrap().len(), event_count_before);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
