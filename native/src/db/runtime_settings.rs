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
        let row = sqlx::query!(
            "SELECT semantic_review_enabled,updated_at FROM factory_settings WHERE id=1"
        )
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        Ok(FactorySettings {
            semantic_review_enabled: row.semantic_review_enabled != 0,
            updated_at: row.updated_at,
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
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let now = Utc::now().to_rfc3339();
        sqlx::query!(
            "UPDATE factory_settings SET semantic_review_enabled=?1, updated_at=?2 WHERE id=1",
            semantic_review_enabled,
            &now
        )
        .execute(&mut *transaction)
        .await?;
        super::record_event(
            &mut transaction,
            "factory-settings",
            "settings.runtime_updated",
            &format!("semantic_review_enabled={semantic_review_enabled}"),
        )
        .await?;
        transaction.commit().await?;
        self.factory_settings().await
    }
}
