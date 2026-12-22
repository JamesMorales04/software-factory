use super::Error;
use chrono::Utc;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FactorySettings {
    pub semantic_review_enabled: bool,
    pub updated_at: String,
}

impl super::Database {
    pub async fn factory_settings(&self) -> Result<FactorySettings, Error> {
        let row: Option<(String,)> =
            sqlx::query_as::query_as("SELECT updated_at FROM factory_settings WHERE id=1")
                .fetch_optional(&self.pool)
                .await?;
        let (updated_at,) = row.ok_or(Error::NotFound)?;
        // Semantic review is always enabled. The legacy column is retained
        // only for migration compatibility.
        Ok(FactorySettings {
            semantic_review_enabled: true,
            updated_at,
        })
    }

    pub async fn update_factory_settings(
        &self,
        semantic_review_enabled: bool,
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
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "UPDATE factory_settings SET semantic_review_enabled=1, updated_at=?1 WHERE id=1",
        )
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        super::record_event(
            &mut transaction,
            "factory-settings",
            "settings.runtime_updated",
            "semantic_review_enabled=true (always on)",
        )
        .await?;
        transaction.commit().await?;
        self.factory_settings().await
    }
}
