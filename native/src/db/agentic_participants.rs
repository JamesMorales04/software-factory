//! Durable deterministic ParticipantPlan records.
//!
//! The plan is a Core compilation from route, assurance, WorkGraph and stack.
//! It is a projection of authority, not a grant: tools, paths and identities
//! remain constrained by the delegation, leases and frozen ActionSpec.

use super::*;
use chrono::Utc;
use sqlx::row::Row;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgenticParticipantPlanRecord {
    pub request_id: String,
    pub graph_sha256: Option<String>,
    pub route: String,
    pub assurance: String,
    pub work_units: u32,
    pub reviewer_count: u32,
    pub plan_json: String,
    pub plan_sha256: String,
    pub created_at: String,
    pub updated_at: String,
}

/// The persisted `work_units` column is `CHECK (work_units >= 1)`. A plan
/// without validated write-owning units (Implementer or Repairer) is never
/// persisted, and a zero count is a typed error instead of `unwrap_or(1)`.
fn participant_work_units(plan: &crate::agentic::ParticipantPlan) -> Result<u32, Error> {
    let work_units = plan
        .assignments
        .iter()
        .filter(|assignment| matches!(assignment.role.as_str(), "Implementer" | "Repairer"))
        .map(|assignment| assignment.count)
        .max()
        .ok_or(Error::Invalid(
            "participant plan requires validated work units",
        ))?;
    if work_units == 0 {
        return Err(Error::Invalid(
            "participant plan requires validated work units",
        ));
    }
    Ok(work_units)
}

fn from_row(row: &sqlx_sqlite::SqliteRow) -> Result<AgenticParticipantPlanRecord, Error> {
    Ok(AgenticParticipantPlanRecord {
        request_id: row.try_get("request_id")?,
        graph_sha256: row.try_get("graph_sha256")?,
        route: row.try_get("route")?,
        assurance: row.try_get("assurance")?,
        work_units: u32::try_from(row.try_get::<i64, _>("work_units")?)
            .map_err(|_| Error::Invalid("participant plan work units"))?,
        reviewer_count: u32::try_from(row.try_get::<i64, _>("reviewer_count")?)
            .map_err(|_| Error::Invalid("participant plan reviewer count"))?,
        plan_json: row.try_get("plan_json")?,
        plan_sha256: row.try_get("plan_sha256")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

impl Database {
    pub async fn save_agentic_participant_plan(
        &self,
        request_id: &str,
        graph_sha256: Option<&str>,
        plan: &crate::agentic::ParticipantPlan,
    ) -> Result<AgenticParticipantPlanRecord, Error> {
        let plan_json =
            serde_json::to_string(plan).map_err(|_| Error::Invalid("participant plan encoding"))?;
        let plan_sha256 = sha256_hex(plan_json.as_bytes());
        let work_units = participant_work_units(plan)?;
        if let Some(graph_sha256) = graph_sha256
            && (graph_sha256.len() != 64
                || !graph_sha256.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            return Err(Error::Invalid("participant plan graph digest"));
        }
        let _write = self.write_lock.lock().await;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO agentic_participant_plans
             (request_id,graph_sha256,route,assurance,work_units,reviewer_count,
              plan_json,plan_sha256,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)
             ON CONFLICT(request_id) DO UPDATE SET
               graph_sha256=excluded.graph_sha256,
               route=excluded.route,
               assurance=excluded.assurance,
               work_units=excluded.work_units,
               reviewer_count=excluded.reviewer_count,
               plan_json=excluded.plan_json,
               plan_sha256=excluded.plan_sha256,
               updated_at=excluded.updated_at",
        )
        .bind(request_id)
        .bind(graph_sha256)
        .bind(format!("{:?}", plan.route))
        .bind(format!("{:?}", plan.assurance))
        .bind(i64::from(work_units))
        .bind(i64::from(plan.reviewer_count))
        .bind(&plan_json)
        .bind(&plan_sha256)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        self.agentic_participant_plan(request_id).await
    }

    /// Test-support only: rewrite the stored plan route/count to prove the
    /// projections reject a decodable but inconsistent plan.
    #[cfg(feature = "test-support")]
    pub async fn mutate_participant_plan_for_test(
        &self,
        request_id: &str,
        route: &str,
    ) -> Result<(), Error> {
        let (plan_json,): (String,) = sqlx::query_as::query_as(
            "SELECT plan_json FROM agentic_participant_plans WHERE request_id=?1",
        )
        .bind(request_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        let mut plan: serde_json::Value = serde_json::from_str(&plan_json)
            .map_err(|_| Error::Invalid("participant plan JSON"))?;
        plan["route"] = serde_json::Value::String(route.into());
        let mutated = serde_json::to_string(&plan)
            .map_err(|_| Error::Invalid("participant plan encoding"))?;
        let _write = self.write_lock.lock().await;
        sqlx::query::query("UPDATE agentic_participant_plans SET plan_json=?1 WHERE request_id=?2")
            .bind(mutated)
            .bind(request_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Test-support only: make the stored participant plan undecodable so the
    /// intake and agentic projections prove they stay PLANNED_PENDING.
    #[cfg(feature = "test-support")]
    pub async fn corrupt_participant_plan_json_for_test(
        &self,
        request_id: &str,
    ) -> Result<(), Error> {
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "UPDATE agentic_participant_plans SET plan_json='not-json' WHERE request_id=?1",
        )
        .bind(request_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Test-support only: point a persisted participant plan at a different
    /// graph digest to prove the projection rejects stale plan/graph binding.
    #[cfg(feature = "test-support")]
    pub async fn set_participant_plan_graph_sha_for_test(
        &self,
        request_id: &str,
        graph_sha256: &str,
    ) -> Result<(), Error> {
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "UPDATE agentic_participant_plans SET graph_sha256=?1 WHERE request_id=?2",
        )
        .bind(graph_sha256)
        .bind(request_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn agentic_participant_plan(
        &self,
        request_id: &str,
    ) -> Result<AgenticParticipantPlanRecord, Error> {
        let row = sqlx::query::query(
            "SELECT request_id,graph_sha256,route,assurance,work_units,reviewer_count,
                    plan_json,plan_sha256,created_at,updated_at
             FROM agentic_participant_plans WHERE request_id=?1",
        )
        .bind(request_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        from_row(&row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agentic::{Assurance, ChangeRoute, StackProfile, participant_plan};

    #[test]
    fn a_plan_without_validated_units_is_rejected_and_never_persisted_as_zero() {
        let plan = participant_plan(
            ChangeRoute::NoAgent,
            Assurance::None,
            0,
            &StackProfile::default(),
        )
        .expect("non-change plan");
        let error = participant_work_units(&plan).unwrap_err();
        assert!(matches!(error, Error::Invalid(_)));
        assert!(error.to_string().contains("validated work units"));
    }

    #[test]
    fn validated_units_are_recorded_without_a_fallback() {
        let plan = participant_plan(
            ChangeRoute::Delegated,
            Assurance::None,
            3,
            &StackProfile::default(),
        )
        .expect("validated units");
        assert_eq!(participant_work_units(&plan).unwrap(), 3);
    }

    #[test]
    fn repair_plans_count_the_repairer_as_the_validated_unit() {
        let plan = participant_plan(
            ChangeRoute::Repair,
            Assurance::Standard,
            1,
            &StackProfile::default(),
        )
        .expect("repair plan");
        assert_eq!(participant_work_units(&plan).unwrap(), 1);
    }
}
