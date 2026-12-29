use super::*;

use crate::autonomy::{self, RepairDecision, RepairRequest};
use crate::execution_policy::AutonomyPolicy;

use chrono::Utc;
use sqlx::row::Row;
use sqlx_sqlite::{SqliteConnection, SqliteRow};
use std::collections::BTreeMap;
use std::path::Path;
use uuid::Uuid;

/// Legacy deterministic reviewer evidence lives in `quality_receipts` only for
/// pre-cutover candidates. Canonical review evidence lives in `role_verdicts`
/// (or a compiled reviewer session/review handoff), and `/quality/pending` must
/// never hand such a Campaign to the legacy reviewer process. The verifier
/// queue is unaffected.
const LEGACY_REVIEWER_CANONICAL_EXCLUSION: &str = "AND NOT EXISTS (
    SELECT 1 FROM candidates c2
    JOIN attempts a2 ON a2.id=c2.attempt_id
    JOIN runs r2 ON r2.id=a2.run_id
    WHERE c2.id=c.id
      AND (
        EXISTS (SELECT 1 FROM agent_sessions s
                WHERE s.campaign_id=r2.campaign_id AND s.role='reviewer')
        OR EXISTS (SELECT 1 FROM agent_handoffs h
                   WHERE h.campaign_id=r2.campaign_id
                     AND h.task='review'
                     AND h.expected_schema IN (
                       'factory.review_receipt.v1',
                       'factory.combined_review_receipt.v1'
                     ))
        OR EXISTS (SELECT 1 FROM agent_handoffs h
                   JOIN role_verdicts v ON v.handoff_id=h.handoff_id
                   WHERE h.campaign_id=r2.campaign_id
                     AND v.role='reviewer'
                     AND v.validation='VALID'
                     AND v.schema IN (
                       'factory.review_receipt.v1',
                       'factory.combined_review_receipt.v1'
                     ))
        OR EXISTS (SELECT 1 FROM campaign_review_requirements rr
                   WHERE rr.campaign_id=r2.campaign_id
                     AND rr.required_roles_json IS NOT NULL
                     AND trim(rr.required_roles_json) NOT IN ('', '[]'))
      )
  )";

impl Database {
    pub async fn record_candidate(
        &self,
        input: &NewCandidate,
        now_ms: i64,
    ) -> Result<CandidateRecord, Error> {
        validate_candidate_input(input)?;
        let context = {
            let mut connection = self.pool.acquire().await?;
            candidate_context(&mut connection, &input.attempt_id).await?
        };
        require_live_lease(&context, &input.worker_id, input.generation, now_ms)?;
        if context.kind == "INTEGRATION" {
            return Err(Error::Forbidden(
                "integration attempts require the integrated-candidate endpoint".into(),
            ));
        }
        if context.spec_sha256 != input.action_spec_sha256 {
            return Err(Error::Forbidden(
                "candidate ActionSpec hash does not match the frozen spec".into(),
            ));
        }
        let repository = context.repository.clone();
        let base_commit = context.base_commit.clone();
        let commit_sha = input.commit_sha.clone();
        let tree_sha = input.tree_sha.clone();
        let verified = tokio::task::spawn_blocking(move || {
            verify_candidate_commit(Path::new(&repository), &base_commit, &commit_sha, &tree_sha)
        })
        .await
        .map_err(|error| {
            Error::Forbidden(format!("candidate lineage verification failed: {error}"))
        })?
        .map_err(|error| Error::Forbidden(format!("candidate lineage rejected: {error}")))?;
        let spec: ActionSpec = serde_json::from_str(&context.spec_json)
            .map_err(|_| Error::Invalid("stored ActionSpec encoding"))?;
        let repository = context.repository.clone();
        let base_commit = context.base_commit.clone();
        let commit_sha = verified.commit_sha.clone();
        let changed = tokio::task::spawn_blocking(move || {
            crate::workspace::changed_paths(Path::new(&repository), &base_commit, &commit_sha)
        })
        .await
        .map_err(|error| Error::Forbidden(format!("candidate path task failed: {error}")))?
        .map_err(|error| Error::Forbidden(format!("candidate path check failed: {error}")))?;
        if !spec.allowed_paths.is_empty()
            && let Some(path) = changed
                .iter()
                .find(|path| !crate::workspace::path_covered(path, &spec.candidate_scope_paths()))
        {
            return Err(Error::Forbidden(format!(
                "candidate path {path:?} is outside the frozen allowed paths"
            )));
        }
        let diff_stat = if input.final_source
            == crate::quality::CandidateFinalSource::StagnationSalvage
        {
            let repository = context.repository.clone();
            let base_commit = context.base_commit.clone();
            let commit_sha = verified.commit_sha.clone();
            Some(
                tokio::task::spawn_blocking(move || {
                    crate::workspace::diff_stat(Path::new(&repository), &base_commit, &commit_sha)
                })
                .await
                .map_err(|error| Error::Forbidden(format!("candidate diff task failed: {error}")))?
                .map_err(|error| {
                    Error::Forbidden(format!("candidate diff summary failed: {error}"))
                })?,
            )
        } else {
            None
        };

        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let current = candidate_context(&mut transaction, &input.attempt_id).await?;
        if current.spec_sha256 != input.action_spec_sha256
            || current.repository != context.repository
            || current.base_commit != context.base_commit
        {
            return Err(Error::Conflict(
                "attempt binding changed during candidate validation",
            ));
        }
        if let Some(existing) =
            load_candidate_for_attempt(&mut transaction, &input.attempt_id).await?
        {
            if existing.implementer_id == input.worker_id
                && existing.action_spec_sha256 == input.action_spec_sha256
                && existing
                    .commit_sha
                    .eq_ignore_ascii_case(&verified.commit_sha)
                && existing.tree_sha.eq_ignore_ascii_case(&verified.tree_sha)
                && existing.final_source == input.final_source
            {
                transaction.commit().await?;
                return Ok(existing);
            }
            return Err(Error::Conflict(
                "attempt already recorded a different candidate revision",
            ));
        }
        let salvage = derive_salvage_evidence(
            &mut transaction,
            input,
            &current,
            &spec,
            &verified.commit_sha,
            &verified.tree_sha,
            &changed,
            diff_stat.as_deref(),
        )
        .await?;
        require_live_lease(
            &current,
            &input.worker_id,
            input.generation,
            Utc::now().timestamp_millis(),
        )?;
        let active_revision: Option<(String, i64)> = sqlx::query_as::query_as(
            "SELECT current_revision_sha256,current_sequence FROM environment_heads
             WHERE scope_kind='CAMPAIGN' AND scope_id=?1",
        )
        .bind(&current.campaign_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let (environment_revision_sha256, environment_revision_seq) = active_revision
            .as_ref()
            .map(|(sha, seq)| (sha.clone(), u32::try_from(*seq).unwrap_or(0)))
            .unwrap_or_default();
        // A V3 Repairer Attempt is identified by its exact frozen base (the
        // rejected candidate SHA) plus the active repair packet. Core derives
        // the C+1 lineage and closes the packet result in the same transaction.
        let repair_context: Option<(String, String, String)> = sqlx::query_as::query_as(
            "SELECT rp.packet_id,rp.rejected_candidate_sha,parent.lineage_json
             FROM attempts a
             JOIN attempt_specs aps ON aps.attempt_id=a.id
             JOIN agent_repair_packets rp
               ON rp.campaign_id=?2
              AND rp.rejected_candidate_sha=aps.base_commit
              AND rp.state IN ('OPEN','BOUND')
              AND rp.result_candidate_id IS NULL
             JOIN candidates parent ON parent.id=rp.rejected_candidate_id
             WHERE a.id=?1
             ORDER BY rp.created_at DESC,rp.packet_id DESC
             LIMIT 1",
        )
        .bind(&input.attempt_id)
        .bind(&current.campaign_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let (lineage, repair_packet_id) = match repair_context {
            Some((packet_id, rejected_sha, parent_lineage_json)) => {
                let mut lineage: Vec<String> = serde_json::from_str(&parent_lineage_json)
                    .map_err(|_| Error::Invalid("rejected candidate lineage encoding"))?;
                lineage.push(rejected_sha);
                (lineage, Some(packet_id))
            }
            None => (Vec::new(), None),
        };
        let lineage_json = serde_json::to_string(&lineage)
            .map_err(|_| Error::Invalid("candidate lineage encoding"))?;
        let candidate = CandidateRecord {
            id: Uuid::new_v4().to_string(),
            attempt_id: input.attempt_id.clone(),
            action_spec_sha256: input.action_spec_sha256.clone(),
            commit_sha: verified.commit_sha.clone(),
            tree_sha: verified.tree_sha.clone(),
            implementer_id: input.worker_id.clone(),
            created_at: Utc::now().to_rfc3339(),
            integration: false,
            lineage,
            final_source: input.final_source,
            environment_revision_sha256: environment_revision_sha256.clone(),
            environment_revision_seq,
        };
        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,integration,lineage_json,final_source,environment_revision_sha256,environment_revision_seq)
             VALUES (?1,?2,?3,?4,?5,?6,?7,0,?8,?9,?10,?11)",
        )
            .bind(&candidate.id)
            .bind(&candidate.attempt_id)
            .bind(&candidate.action_spec_sha256)
            .bind(&candidate.commit_sha)
            .bind(&candidate.tree_sha)
            .bind(&candidate.implementer_id)
            .bind(&candidate.created_at)
            .bind(&lineage_json)
            .bind(candidate.final_source.as_str())
            .bind(&candidate.environment_revision_sha256)
            .bind(i64::from(candidate.environment_revision_seq))
            .execute(&mut *transaction)
            .await?;
        if let Some(packet_id) = repair_packet_id.as_deref() {
            let now_text = Utc::now().to_rfc3339();
            sqlx::query::query(
                "UPDATE agent_repair_packets
                 SET result_candidate_id=?1,result_candidate_sha=?2,updated_at=?3
                 WHERE packet_id=?4 AND result_candidate_id IS NULL
                   AND state IN ('OPEN','BOUND')",
            )
            .bind(&candidate.id)
            .bind(&candidate.commit_sha)
            .bind(&now_text)
            .bind(packet_id)
            .execute(&mut *transaction)
            .await?;
        }
        if !environment_revision_sha256.is_empty() {
            sqlx::query::query(
                "INSERT INTO candidate_environment_revisions
                 (candidate_id,revision_sha256,revision_seq,source,created_at)
                 VALUES (?1,?2,?3,'CANDIDATE',?4)",
            )
            .bind(&candidate.id)
            .bind(&environment_revision_sha256)
            .bind(i64::from(environment_revision_seq))
            .bind(Utc::now().to_rfc3339())
            .execute(&mut *transaction)
            .await?;
        }
        let changed = sqlx::query::query(
            "UPDATE attempts SET status='CANDIDATE_READY' WHERE id=?1 AND status='LEASED'",
        )
        .bind(&candidate.attempt_id)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(Error::Conflict("attempt is no longer leased"));
        }
        super::lead::advance_lead_task(
            &mut transaction,
            &candidate.attempt_id,
            &candidate.commit_sha,
        )
        .await?;
        record_event(
            &mut transaction,
            &candidate.id,
            "candidate.recorded",
            &format!(
                "attempt={} commit={} tree={} finalSource={}",
                candidate.attempt_id,
                candidate.commit_sha,
                candidate.tree_sha,
                candidate.final_source.as_str()
            ),
        )
        .await?;
        if let Some(evidence) = salvage.as_ref() {
            let mut detail = serde_json::to_value(evidence)
                .map_err(|_| Error::Invalid("stagnation salvage evidence encoding"))?;
            if let Some(object) = detail.as_object_mut() {
                object.insert("candidateId".into(), serde_json::json!(candidate.id));
                object.insert("commitSha".into(), serde_json::json!(candidate.commit_sha));
            }
            record_event(
                &mut transaction,
                &candidate.id,
                "worker.stagnation_finalized",
                &serde_json::to_string(&detail)
                    .map_err(|_| Error::Invalid("stagnation salvage evidence encoding"))?,
            )
            .await?;
        }
        transaction.commit().await?;
        Ok(candidate)
    }

    /// Record one deterministic legacy quality receipt. Reviewer receipts in
    /// this table are the pre-cutover deterministic pipeline; canonical review
    /// evidence is recorded as `role_verdicts` and, when present, makes the
    /// Gate ignore legacy reviewer rows on the same candidate.
    pub async fn record_quality_receipt(
        &self,
        candidate_id: &str,
        role: QualityRole,
        input: &QualityReceiptInput,
    ) -> Result<QualityIngestResult, Error> {
        validate_receipt_input(role, input)?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let candidate = validate_receipt_binding(&mut transaction, candidate_id, input).await?;
        validate_oracle_receipt_binding(&mut transaction, candidate_id, input).await?;
        if role == QualityRole::Reviewer {
            let requirement =
                reviewer_requirement_for_candidate(&mut transaction, candidate_id).await?;
            if !requirement.roles.is_empty() {
                let Some(reviewer_role) = input.reviewer_role else {
                    return Err(Error::Forbidden(
                        "reviewer role is required by the frozen reviewer plan".into(),
                    ));
                };
                if !requirement.roles.contains(&reviewer_role) {
                    return Err(Error::Forbidden(
                        "reviewer role is not required by the frozen reviewer plan".into(),
                    ));
                }
            }
        }
        if let Some(receipt) = replayed_receipt(&mut transaction, candidate_id, role, input).await?
        {
            let gate = load_gate(&mut transaction, candidate_id).await?;
            transaction.commit().await?;
            return Ok(QualityIngestResult { receipt, gate });
        }
        ensure_receipt_available(&mut transaction, candidate_id, role, input).await?;
        let receipt =
            insert_receipt(&mut transaction, candidate_id, role, input, &candidate).await?;
        let gate = decide_gate(&mut transaction, candidate_id, &candidate).await?;
        transaction.commit().await?;
        Ok(QualityIngestResult { receipt, gate })
    }

    /// Candidates awaiting one independent quality role. The reviewer queue is
    /// gated on an executed verifier PASS for the same immutable candidate.
    ///
    /// Legacy mode: for `role == "reviewer"` this endpoint feeds the legacy
    /// deterministic `quality_receipts` pipeline only. Candidates in a Campaign
    /// with canonical reviewer evidence are excluded so the two review
    /// pipelines never mix; the verifier queue remains authoritative for
    /// verifier receipts.
    pub async fn pending_quality_candidates(&self, role: &str) -> Result<Vec<String>, Error> {
        if !matches!(role, "verifier" | "reviewer") {
            return Err(Error::Invalid("pending quality role"));
        }
        let required_reviewers = "COALESCE(
               (SELECT rr.reviewer_count FROM candidates c2
                JOIN attempts a2 ON a2.id=c2.attempt_id
                JOIN runs r2 ON r2.id=a2.run_id
                LEFT JOIN campaign_review_requirements rr ON rr.campaign_id=r2.campaign_id
                WHERE c2.id=c.id),
               (SELECT pp.reviewer_count FROM candidates c2
                JOIN attempts a2 ON a2.id=c2.attempt_id
                JOIN runs r2 ON r2.id=a2.run_id
                JOIN intake_requests ir ON ir.campaign_id=r2.campaign_id
                JOIN agentic_participant_plans pp ON pp.request_id=ir.id
                WHERE c2.id=c.id),
               1)";
        let missing = match role {
            "verifier" => {
                "NOT EXISTS (SELECT 1 FROM quality_receipts r
                                       WHERE r.candidate_id=c.id AND r.role='verifier')"
            }
            "reviewer" => {
                "((SELECT COUNT(DISTINCT r.principal_id) FROM quality_receipts r
                             WHERE r.candidate_id=c.id AND r.role='reviewer') < required_reviewers)"
            }
            _ => unreachable!(),
        };
        let reviewer_gate = if role == "reviewer" {
            "AND EXISTS (SELECT 1 FROM quality_receipts vr
                         WHERE vr.candidate_id=c.id AND vr.role='verifier' AND vr.result='PASS')"
        } else {
            ""
        };
        let legacy_only = if role == "reviewer" {
            LEGACY_REVIEWER_CANONICAL_EXCLUSION
        } else {
            ""
        };
        let missing = missing.replace("required_reviewers", required_reviewers);
        let query = format!(
            "SELECT c.id FROM candidates c
             WHERE {missing}
               AND NOT EXISTS (SELECT 1 FROM gate_decisions g WHERE g.candidate_id=c.id)
               {reviewer_gate}
               {legacy_only}
             ORDER BY c.created_at ASC
             LIMIT 8"
        );
        let rows: Vec<(String,)> = sqlx::query_as::query_as(&query)
            .bind(role)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    /// Legacy deterministic reviewer queue by principal/specialization.
    ///
    /// The verifier must have passed, the Gate must be undecided, the
    /// candidate must still need this role, and neither this principal nor
    /// this role may already have a legacy receipt. Canonical reviewer fleets
    /// use `role_verdicts` and never consume this queue; candidates with
    /// canonical reviewer evidence are excluded.
    pub async fn pending_quality_candidates_for_reviewer(
        &self,
        principal_id: &str,
        reviewer_role: crate::planning::ReviewerRole,
    ) -> Result<Vec<String>, Error> {
        if principal_id.trim().is_empty() {
            return Err(Error::Invalid("reviewer principal"));
        }
        let query = format!(
            "SELECT c.id FROM candidates c
             WHERE NOT EXISTS (SELECT 1 FROM gate_decisions g WHERE g.candidate_id=c.id)
               AND EXISTS (SELECT 1 FROM quality_receipts vr
                           WHERE vr.candidate_id=c.id AND vr.role='verifier' AND vr.result='PASS')
               AND NOT EXISTS (SELECT 1 FROM quality_receipts r
                               WHERE r.candidate_id=c.id AND r.role='reviewer'
                                 AND (r.principal_id=?1 OR r.reviewer_role=?2))
               {LEGACY_REVIEWER_CANONICAL_EXCLUSION}
             ORDER BY c.created_at ASC
             LIMIT 32"
        );
        let rows: Vec<(String,)> = sqlx::query_as::query_as(&query)
            .bind(principal_id)
            .bind(reviewer_role.as_str())
            .fetch_all(&self.pool)
            .await?;
        let mut pending = Vec::new();
        for (candidate_id,) in rows {
            let requirement = {
                let mut connection = self.pool.acquire().await?;
                reviewer_requirement_for_candidate(&mut connection, &candidate_id).await?
            };
            if !requirement.roles.is_empty() && !requirement.roles.contains(&reviewer_role) {
                continue;
            }
            let receipts = self.quality_receipts(&candidate_id).await?;
            let covered = receipts.iter().any(|receipt| {
                receipt.role == QualityRole::Reviewer
                    && (receipt.principal_id == principal_id
                        || receipt.reviewer_role == Some(reviewer_role))
            });
            let independent = receipts
                .iter()
                .filter(|receipt| receipt.role == QualityRole::Reviewer)
                .map(|receipt| receipt.principal_id.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .len();
            let covered_roles = receipts
                .iter()
                .filter(|receipt| receipt.role == QualityRole::Reviewer)
                .filter_map(|receipt| receipt.reviewer_role)
                .filter(|role| requirement.roles.contains(role))
                .collect::<std::collections::BTreeSet<_>>();
            let role_missing =
                !requirement.roles.is_empty() && !covered_roles.contains(&reviewer_role);
            let count_missing = independent < requirement.count;
            if !covered && (role_missing || count_missing) {
                pending.push(candidate_id);
            }
        }
        pending.truncate(8);
        Ok(pending)
    }

    pub async fn candidate_inspection(&self, id: &str) -> Result<CandidateInspection, Error> {
        let candidate = self.candidate(id).await?;
        let mut connection = self.pool.acquire().await?;
        super::lead::validate_lead_attempt_lineage(&mut connection, &candidate.attempt_id).await?;
        let row = sqlx::query::query(
            "SELECT COALESCE(aps.action_id,c.action_id) AS action_id,c.id AS campaign_id,p.repository,
                    COALESCE(aps.base_commit,p.base_commit) AS base_commit,
                    COALESCE(aps.spec_json,s.spec_json) AS spec_json,
                    COALESCE(aps.spec_sha256,s.spec_sha256) AS spec_sha256
             FROM candidates cd
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             JOIN actions ac ON ac.id=c.action_id
             JOIN projects p ON p.id=ac.project_id
             JOIN action_specs s ON s.action_id=ac.id
             LEFT JOIN attempt_specs aps ON aps.attempt_id=a.id
             WHERE cd.id=?1",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await?;
        use sqlx::row::Row;
        let action_id: String = row.try_get("action_id")?;
        let campaign_id: String = row.try_get("campaign_id")?;
        let repository: String = row.try_get("repository")?;
        let base_commit: String = row.try_get("base_commit")?;
        let spec_json: String = row.try_get("spec_json")?;
        let spec_sha256: String = row.try_get("spec_sha256")?;
        if candidate.action_spec_sha256 != spec_sha256
            || sha256_hex(spec_json.as_bytes()) != spec_sha256
        {
            return Err(Error::Invalid("candidate ActionSpec binding mismatch"));
        }
        let action_spec: ActionSpec = serde_json::from_str(&spec_json)
            .map_err(|_| Error::Invalid("stored ActionSpec encoding"))?;
        let environment_execution = self
            .environment_execution_for_campaign(&campaign_id)
            .await?;
        let acceptance_oracle = self
            .acceptance_oracle_for_action(&action_id, &base_commit)
            .await?;
        #[cfg(not(all(feature = "test-support", not(test))))]
        if action_spec.environment_required && environment_execution.is_none() {
            return Err(Error::IntakeConflict {
                code: "ENVIRONMENT_PLAN_REQUIRED",
                message: "the candidate Campaign has no frozen environment execution binding"
                    .into(),
            });
        }
        let active_environment_revision = self
            .active_environment_revision_for_campaign(&campaign_id)
            .await
            .ok();
        let candidate_environment_revision_sha256 = candidate.environment_revision_sha256.clone();
        let candidate_environment_revision_seq = candidate.environment_revision_seq;
        let (candidate_environment_revision_sha256, candidate_environment_revision_seq) = {
            let mut connection = self.pool.acquire().await?;
            match super::environment_revisions::candidate_environment_revision_in_tx(
                &mut connection,
                id,
            )
            .await?
            {
                Some((sha, seq)) => (sha, seq),
                None => (
                    candidate_environment_revision_sha256,
                    candidate_environment_revision_seq,
                ),
            }
        };
        Ok(CandidateInspection {
            integration: candidate.integration,
            lineage: candidate.lineage.clone(),
            candidate,
            action_id,
            action_spec,
            action_spec_sha256: spec_sha256,
            repository,
            base_commit,
            acceptance_oracle,
            environment_execution,
            active_environment_revision,
            candidate_environment_revision_sha256,
            candidate_environment_revision_seq,
        })
    }

    /// Frozen acceptance oracle for the exact Action and base commit behind
    /// one candidate, when one exists.
    pub async fn candidate_acceptance_oracle(
        &self,
        candidate_id: &str,
    ) -> Result<Option<crate::acceptance_oracle::AcceptanceOracle>, Error> {
        let mut connection = self.pool.acquire().await?;
        acceptance_oracle_for_candidate_in_tx(&mut connection, candidate_id).await
    }

    pub async fn record_integrated_candidate(
        &self,
        input: &NewIntegratedCandidate,
        now_ms: i64,
    ) -> Result<CandidateRecord, Error> {
        if input.attempt_id.trim().is_empty()
            || input.worker_id.trim().is_empty()
            || input.generation <= 0
            || !is_sha256(&input.action_spec_sha256)
            || !is_git_oid(&input.commit_sha)
            || !is_git_oid(&input.tree_sha)
        {
            return Err(Error::Invalid("integrated candidate submission"));
        }
        let context = {
            let mut connection = self.pool.acquire().await?;
            candidate_context(&mut connection, &input.attempt_id).await?
        };
        require_live_lease(&context, &input.worker_id, input.generation, now_ms)?;
        if context.kind != "INTEGRATION" || context.integration_candidates.len() < 2 {
            return Err(Error::Forbidden(
                "attempt is not a multi-candidate integration".into(),
            ));
        }
        if context.spec_sha256 != input.action_spec_sha256 {
            return Err(Error::Forbidden(
                "integration ActionSpec hash does not match the frozen spec".into(),
            ));
        }
        let repository = context.repository.clone();
        let base_commit = context.base_commit.clone();
        let commit_sha = input.commit_sha.clone();
        let tree_sha = input.tree_sha.clone();
        let expected = context.integration_candidates.clone();
        let verified = tokio::task::spawn_blocking(move || {
            crate::workspace::verify_integrated_candidate(
                Path::new(&repository),
                &base_commit,
                &commit_sha,
                &tree_sha,
                &expected,
            )
        })
        .await
        .map_err(|error| {
            Error::Forbidden(format!("integration lineage verification failed: {error}"))
        })?
        .map_err(|error| Error::Forbidden(format!("integration lineage rejected: {error}")))?;
        let spec: ActionSpec = serde_json::from_str(&context.spec_json)
            .map_err(|_| Error::Invalid("stored ActionSpec encoding"))?;
        if !spec.allowed_paths.is_empty() {
            let repository = context.repository.clone();
            let base_commit = context.base_commit.clone();
            let commit_sha = verified.commit_sha.clone();
            let changed = tokio::task::spawn_blocking(move || {
                crate::workspace::changed_paths(Path::new(&repository), &base_commit, &commit_sha)
            })
            .await
            .map_err(|error| Error::Forbidden(format!("integration path task failed: {error}")))?
            .map_err(|error| Error::Forbidden(format!("integration path check failed: {error}")))?;
            let scope = spec.candidate_scope_paths();
            if let Some(path) = changed
                .iter()
                .find(|path| !crate::workspace::path_covered(path, &scope))
            {
                return Err(Error::Forbidden(format!(
                    "integrated path {path:?} is outside the frozen allowed paths"
                )));
            }
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let current = candidate_context(&mut transaction, &input.attempt_id).await?;
        if current.spec_sha256 != input.action_spec_sha256
            || current.repository != context.repository
            || current.base_commit != context.base_commit
            || current.integration_candidates != context.integration_candidates
        {
            return Err(Error::Conflict(
                "integration binding changed during candidate validation",
            ));
        }
        if let Some(existing) =
            load_candidate_for_attempt(&mut transaction, &input.attempt_id).await?
        {
            if existing.integration
                && existing.implementer_id == input.worker_id
                && existing.action_spec_sha256 == input.action_spec_sha256
                && existing
                    .commit_sha
                    .eq_ignore_ascii_case(&verified.commit_sha)
                && existing.tree_sha.eq_ignore_ascii_case(&verified.tree_sha)
            {
                transaction.commit().await?;
                return Ok(existing);
            }
            return Err(Error::Conflict(
                "integration attempt already recorded a different candidate",
            ));
        }
        require_live_lease(
            &current,
            &input.worker_id,
            input.generation,
            Utc::now().timestamp_millis(),
        )?;
        let lineage_json = serde_json::to_string(&verified.parent_shas)
            .map_err(|_| Error::Invalid("integration lineage encoding"))?;
        let active_revision: Option<(String, i64)> = sqlx::query_as::query_as(
            "SELECT current_revision_sha256,current_sequence FROM environment_heads
             WHERE scope_kind='CAMPAIGN' AND scope_id=?1",
        )
        .bind(&current.campaign_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let (environment_revision_sha256, environment_revision_seq) = active_revision
            .as_ref()
            .map(|(sha, seq)| (sha.clone(), u32::try_from(*seq).unwrap_or(0)))
            .unwrap_or_default();
        let candidate = CandidateRecord {
            id: Uuid::new_v4().to_string(),
            attempt_id: input.attempt_id.clone(),
            action_spec_sha256: input.action_spec_sha256.clone(),
            commit_sha: verified.commit_sha.clone(),
            tree_sha: verified.tree_sha.clone(),
            implementer_id: input.worker_id.clone(),
            created_at: Utc::now().to_rfc3339(),
            integration: true,
            lineage: verified.parent_shas.clone(),
            final_source: crate::quality::CandidateFinalSource::ModelFinal,
            environment_revision_sha256: environment_revision_sha256.clone(),
            environment_revision_seq,
        };
        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,integration,lineage_json,final_source,environment_revision_sha256,environment_revision_seq)
             VALUES (?1,?2,?3,?4,?5,?6,?7,1,?8,'MODEL_FINAL',?9,?10)",
        )
        .bind(&candidate.id)
        .bind(&candidate.attempt_id)
        .bind(&candidate.action_spec_sha256)
        .bind(&candidate.commit_sha)
        .bind(&candidate.tree_sha)
        .bind(&candidate.implementer_id)
        .bind(&candidate.created_at)
        .bind(lineage_json)
        .bind(&candidate.environment_revision_sha256)
        .bind(i64::from(candidate.environment_revision_seq))
        .execute(&mut *transaction)
        .await?;
        if !environment_revision_sha256.is_empty() {
            sqlx::query::query(
                "INSERT INTO candidate_environment_revisions
                 (candidate_id,revision_sha256,revision_seq,source,created_at)
                 VALUES (?1,?2,?3,'CANDIDATE',?4)",
            )
            .bind(&candidate.id)
            .bind(&environment_revision_sha256)
            .bind(i64::from(environment_revision_seq))
            .bind(Utc::now().to_rfc3339())
            .execute(&mut *transaction)
            .await?;
        }
        let changed = sqlx::query::query(
            "UPDATE attempts SET status='CANDIDATE_READY' WHERE id=?1 AND status='LEASED'",
        )
        .bind(&candidate.attempt_id)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(Error::Conflict("integration attempt is no longer leased"));
        }
        super::lead::advance_lead_task(
            &mut transaction,
            &candidate.attempt_id,
            &candidate.commit_sha,
        )
        .await?;
        record_event(
            &mut transaction,
            &candidate.id,
            "candidate.integrated",
            &format!(
                "attempt={} commit={} parents={}",
                candidate.attempt_id,
                candidate.commit_sha,
                candidate.lineage.len()
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(candidate)
    }

    pub async fn candidates(&self) -> Result<Vec<CandidateRecord>, Error> {
        let rows: Vec<CandidateColumns> = sqlx::query_as::query_as(
            "SELECT id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,
                    integration,lineage_json,final_source,environment_revision_sha256,
                    environment_revision_seq
             FROM candidates ORDER BY created_at,id",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(candidate_from_columns).collect()
    }

    /// Latest candidate produced by a Campaign. Repair always starts from the
    /// exact rejected candidate, never from the Project base commit.
    pub async fn latest_candidate_for_campaign(
        &self,
        campaign_id: &str,
    ) -> Result<CandidateRecord, Error> {
        let row: Option<CandidateColumns> = sqlx::query_as::query_as(
            "SELECT cd.id,cd.attempt_id,cd.action_spec_sha256,cd.commit_sha,cd.tree_sha,
                    cd.implementer_id,cd.created_at,cd.integration,cd.lineage_json,cd.final_source,
                    cd.environment_revision_sha256,cd.environment_revision_seq
             FROM candidates cd
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs r ON r.id=a.run_id
             WHERE r.campaign_id=?1
             ORDER BY cd.created_at DESC,cd.id DESC LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(candidate_from_columns)
            .transpose()?
            .ok_or(Error::NotFound)
    }

    /// Accepted repair candidates whose Project base has not necessarily been
    /// advanced yet. The Core watcher uses this to promote the accepted repair
    /// without a second operator action.
    pub async fn accepted_repair_candidates(&self) -> Result<Vec<(String, String)>, Error> {
        let rows: Vec<(String, String)> = sqlx::query_as::query_as(
            "SELECT ir.project_id, cd.commit_sha
             FROM repair_requests rr
             JOIN intake_requests ir ON ir.id=rr.request_id
             JOIN runs r ON r.campaign_id=ir.campaign_id
             JOIN attempts a ON a.run_id=r.id
             JOIN candidates cd ON cd.attempt_id=a.id
             JOIN gate_decisions_current gd ON gd.candidate_id=cd.id
             WHERE gd.outcome='ACCEPTED'
             ORDER BY cd.created_at DESC,cd.id DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// Count distinct rejected candidates of a Campaign that already link a
    /// repair request. Used by the optional charter repair-cycle budget.
    pub async fn repair_request_count_for_campaign(&self, campaign_id: &str) -> Result<u32, Error> {
        let count: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(DISTINCT rr.candidate_id)
             FROM repair_requests rr
             JOIN candidates cd ON cd.id=rr.candidate_id
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs r ON r.id=a.run_id
             WHERE r.campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_one(&self.pool)
        .await?;
        u32::try_from(count).map_err(|_| Error::Invalid("repair request count"))
    }

    pub async fn repair_request_for_candidate(
        &self,
        candidate_id: &str,
    ) -> Result<Option<String>, Error> {
        let row: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT request_id FROM repair_requests WHERE candidate_id=?1",
        )
        .bind(candidate_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(request_id,)| request_id))
    }

    pub async fn save_repair_request(
        &self,
        candidate_id: &str,
        repair_request_id: &str,
    ) -> Result<String, Error> {
        if candidate_id.trim().is_empty() || repair_request_id.trim().is_empty() {
            return Err(Error::Invalid("repair request link"));
        }
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO repair_requests(candidate_id,request_id,created_at)
             VALUES (?1,?2,?3)
             ON CONFLICT(candidate_id) DO NOTHING",
        )
        .bind(candidate_id)
        .bind(repair_request_id)
        .bind(Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await?;
        self.repair_request_for_candidate(candidate_id)
            .await?
            .ok_or(Error::NotFound)
    }

    /// Reviewer receipts aggregated into the immutable Gate decision.
    pub async fn gate_reviewer_ids(&self, candidate_id: &str) -> Result<Vec<String>, Error> {
        let rows: Vec<(String,)> = sqlx::query_as::query_as(
            "SELECT reviewer_receipt_id FROM gate_decision_reviewers
             WHERE candidate_id=?1 ORDER BY reviewer_receipt_id ASC",
        )
        .bind(candidate_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    /// Canonical reviewer role verdicts linked to the immutable Gate decision.
    pub async fn gate_role_verdict_ids(&self, candidate_id: &str) -> Result<Vec<String>, Error> {
        let rows: Vec<(String,)> = sqlx::query_as::query_as(
            "SELECT verdict_id FROM gate_decision_role_verdicts
             WHERE candidate_id=?1 ORDER BY verdict_id ASC",
        )
        .bind(candidate_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    /// Decode the current canonical reviewer role verdicts for one candidate
    /// into the read-only Office projection. Combined receipts expand to one
    /// entry per covered specialization while retaining one receipt identity.
    pub async fn canonical_reviewer_evidence_view(
        &self,
        campaign_id: &str,
        candidate_id: &str,
    ) -> Result<CanonicalReviewerEvidenceView, Error> {
        let mut connection = self.pool.acquire().await?;
        let candidate = load_candidate(&mut connection, candidate_id).await?;
        let Some(evidence) =
            load_canonical_review_evidence(&mut connection, campaign_id, &candidate).await?
        else {
            return Ok(CanonicalReviewerEvidenceView::default());
        };
        let mut receipts = Vec::new();
        for entry in evidence.receipts {
            receipts.push(CanonicalReviewerEvidenceReceipt {
                receipt_id: entry.verdict_id,
                principal_id: entry.receipt.reviewer_principal_id,
                role: Some(entry.receipt.reviewer_role.as_str().to_owned()),
                result: entry.receipt.result.as_str().to_owned(),
                evidence: entry.receipt.evidence.as_str().to_owned(),
            });
        }
        if let Some(combined) = evidence.combined {
            for role in combined.receipt.specializations {
                receipts.push(CanonicalReviewerEvidenceReceipt {
                    receipt_id: combined.verdict_id.clone(),
                    principal_id: combined.receipt.reviewer_principal_id.clone(),
                    role: Some(role.as_str().to_owned()),
                    result: combined.receipt.result.as_str().to_owned(),
                    evidence: combined.receipt.evidence.as_str().to_owned(),
                });
            }
        }
        let independent_reviewer_count = receipts
            .iter()
            .filter(|receipt| receipt.result == "PASS")
            .map(|receipt| receipt.principal_id.as_str())
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        Ok(CanonicalReviewerEvidenceView {
            receipts,
            independent_reviewer_count,
        })
    }

    pub async fn candidate(&self, id: &str) -> Result<CandidateRecord, Error> {
        let mut connection = self.pool.acquire().await?;
        load_candidate(&mut connection, id).await
    }

    pub async fn gate_for_candidate(
        &self,
        candidate_id: &str,
    ) -> Result<Option<GateRecord>, Error> {
        let mut connection = self.pool.acquire().await?;
        load_gate(&mut connection, candidate_id).await
    }

    pub async fn repair_authorization_for_candidate(
        &self,
        candidate_id: &str,
    ) -> Result<Option<AutonomyRepairRecord>, Error> {
        let row = sqlx::query::query(
            "SELECT repair_id,campaign_id,candidate_id,work_item_id,repair_trigger,risk_class,
                    total_points,critical_count,blocking_count,warning_count,info_count,
                    cycle_index,decision,reason_code,reason,policy_sha256,reviewer_receipt_id,
                    created_at
             FROM autonomy_repairs WHERE candidate_id=?1 ORDER BY created_at DESC LIMIT 1",
        )
        .bind(candidate_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(autonomy_repair_from_row).transpose()
    }

    /// AUTHORIZED autonomy repairs whose candidate has no linked repair
    /// request yet, oldest first. The Core consumer revalidates the latest
    /// candidate, Gate and policy before creating the linked request.
    pub async fn authorized_repairs_awaiting_request(
        &self,
        limit: u32,
    ) -> Result<Vec<AutonomyRepairRecord>, Error> {
        let limit = i64::from(limit.clamp(1, 64));
        let rows = sqlx::query::query(
            "SELECT ar.repair_id,ar.campaign_id,ar.candidate_id,ar.work_item_id,
                    ar.repair_trigger,ar.risk_class,ar.total_points,ar.critical_count,
                    ar.blocking_count,ar.warning_count,ar.info_count,ar.cycle_index,
                    ar.decision,ar.reason_code,ar.reason,ar.policy_sha256,
                    ar.reviewer_receipt_id,ar.created_at
             FROM autonomy_repairs ar
             WHERE ar.decision='AUTHORIZED'
               AND ar.repair_trigger='QUALITY_GATE'
               AND NOT EXISTS (
                   SELECT 1 FROM repair_requests rr WHERE rr.candidate_id=ar.candidate_id
               )
             ORDER BY ar.created_at, ar.repair_id
             LIMIT ?1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(autonomy_repair_from_row).collect()
    }

    /// Required reviewer roles frozen for this candidate. Empty for a legacy
    /// candidate with no participant-plan role requirement.
    pub async fn candidate_reviewer_roles(
        &self,
        candidate_id: &str,
    ) -> Result<Vec<crate::planning::ReviewerRole>, Error> {
        let mut connection = self.pool.acquire().await?;
        Ok(
            reviewer_requirement_for_candidate(&mut connection, candidate_id)
                .await?
                .roles,
        )
    }

    /// Frozen reviewer roles and their assigned principals for one candidate.
    pub async fn candidate_reviewer_requirement(
        &self,
        candidate_id: &str,
    ) -> Result<
        (
            Vec<crate::planning::ReviewerRole>,
            BTreeMap<crate::planning::ReviewerRole, String>,
        ),
        Error,
    > {
        let mut connection = self.pool.acquire().await?;
        let requirement = reviewer_requirement_for_candidate(&mut connection, candidate_id).await?;
        Ok((requirement.roles, requirement.assignments))
    }

    pub async fn candidate_campaign_id(&self, candidate_id: &str) -> Result<String, Error> {
        let row: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT r.campaign_id FROM candidates cd
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs r ON r.id=a.run_id
             WHERE cd.id=?1",
        )
        .bind(candidate_id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|(campaign_id,)| campaign_id).ok_or(Error::NotFound)
    }

    /// SQL predicate for Campaigns eligible for canonical review. The Campaign
    /// alias is `c`. Only an active `AUTHORIZED` Campaign is eligible: raw
    /// terminal/blocked states and terminal effective states (including an
    /// already accepted/completed Gate) are excluded, and a linked Lead request
    /// that is withdrawn or no longer `RUNNING` fails closed while the Campaign
    /// status still says `AUTHORIZED`.
    fn canonical_review_campaign_eligibility_sql() -> String {
        format!(
            "c.status = 'AUTHORIZED'
             AND ({}) NOT IN ('CANCELLED','FAILED','COMPLETED','ACCEPTED','REJECTED')
             AND NOT EXISTS (
                 SELECT 1 FROM lead_requests lr
                 WHERE lr.action_id = c.action_id
                   AND (
                       lr.state <> 'RUNNING'
                       OR EXISTS (
                           SELECT 1 FROM lead_withdrawals lw WHERE lw.request_id = lr.id
                       )
                   )
             )",
            super::lifecycle::CAMPAIGN_EFFECTIVE_STATUS_SQL
        )
    }

    /// Whether the candidate belongs to a Campaign that may still enter the
    /// canonical review queue. `None` means the candidate does not exist.
    pub async fn candidate_campaign_allows_canonical_review(
        &self,
        candidate_id: &str,
    ) -> Result<Option<bool>, Error> {
        let eligibility = Self::canonical_review_campaign_eligibility_sql();
        let sql = format!(
            "SELECT CASE WHEN ({eligibility}) THEN 1 ELSE 0 END
             FROM candidates cd
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             WHERE cd.id=?1"
        );
        let row: Option<(i64,)> = sqlx::query_as::query_as(&sql)
            .bind(candidate_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|(allowed,)| allowed == 1))
    }

    /// Candidates that have an executed verifier PASS, have not received a
    /// Gate decision, and belong to a Campaign with a frozen canonical reviewer
    /// plan. The Core review driver drives these through the canonical reviewer
    /// role sessions; legacy roleless reviewer candidates stay on the old path.
    /// Terminal/withdrawn Campaigns are never returned.
    pub async fn candidates_awaiting_canonical_review(
        &self,
        limit: u32,
    ) -> Result<Vec<String>, Error> {
        let limit = i64::from(limit.clamp(1, 32));
        let eligibility = Self::canonical_review_campaign_eligibility_sql();
        let sql = format!(
            "SELECT DISTINCT cd.id
             FROM candidates cd
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             JOIN quality_receipts vr ON vr.candidate_id=cd.id
                  AND vr.role='verifier' AND vr.result='PASS'
             JOIN campaign_review_requirements rr ON rr.campaign_id=r.campaign_id
             WHERE NOT EXISTS (SELECT 1 FROM gate_decisions g WHERE g.candidate_id=cd.id)
               AND {eligibility}
               AND rr.required_roles_json IS NOT NULL
               AND trim(rr.required_roles_json) NOT IN ('', '[]')
             ORDER BY cd.created_at ASC, cd.id ASC
             LIMIT ?1"
        );
        let rows: Vec<(String,)> = sqlx::query_as::query_as(&sql)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    pub async fn quality_receipts(
        &self,
        candidate_id: &str,
    ) -> Result<Vec<QualityReceiptRecord>, Error> {
        let rows = sqlx::query::query(
            "SELECT receipt_id,candidate_id,role,principal_id,reviewer_role,oracle_digest,
                    action_spec_sha256,commit_sha,tree_sha,result,evidence,findings_json,
                    mechanism,model_provider,model_name,model_reservation_id,
                    model_request_sha256,input_tokens,output_tokens,total_tokens,cost_micros,
                    usage_known,received_at,environment_revision_sha256,environment_revision_seq
             FROM quality_receipts WHERE candidate_id=?1 ORDER BY role",
        )
        .bind(candidate_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(receipt_from_row).collect()
    }

    /// Evaluate and persist the Gate once all canonical reviewer verdicts are
    /// available. This consumes only durable evidence already stored for the
    /// candidate; it never mints a verdict or receipt.
    pub async fn decide_gate_for_candidate(
        &self,
        candidate_id: &str,
    ) -> Result<Option<GateRecord>, Error> {
        if candidate_id.trim().is_empty() {
            return Err(Error::Invalid("candidate id"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let existing = load_gate(&mut transaction, candidate_id).await?;
        let gate = if existing.is_some() {
            reevaluate_gate_for_candidate_in_tx(&mut transaction, candidate_id).await?
        } else {
            let candidate = load_candidate(&mut transaction, candidate_id).await?;
            decide_gate(&mut transaction, candidate_id, &candidate).await?
        };
        transaction.commit().await?;
        Ok(gate)
    }

    /// Re-evaluate the Gate from the existing immutable receipts and the
    /// current finding dispositions. This accepts no new evidence and appends
    /// a revision only when the deterministic outcome or reasons changed.
    pub async fn reevaluate_gate_for_candidate(
        &self,
        candidate_id: &str,
    ) -> Result<Option<GateRecord>, Error> {
        if candidate_id.trim().is_empty() {
            return Err(Error::Invalid("candidate id"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let gate = reevaluate_gate_for_candidate_in_tx(&mut transaction, candidate_id).await?;
        transaction.commit().await?;
        Ok(gate)
    }
}

#[derive(Debug)]
struct CandidateContext {
    worker_id: String,
    generation: i64,
    expires_at_ms: i64,
    attempt_status: String,
    campaign_status: String,
    repository: String,
    base_commit: String,
    spec_sha256: String,
    spec_json: String,
    execution_mode: String,
    kind: String,
    integration_candidates: Vec<String>,
    campaign_id: String,
    work_item_id: String,
    authorization_id: String,
    policy_id: String,
}

type CandidateContextRow = (
    Option<String>,
    Option<i64>,
    Option<i64>,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
);

async fn candidate_context(
    connection: &mut SqliteConnection,
    attempt_id: &str,
) -> Result<CandidateContext, Error> {
    let row: Option<CandidateContextRow> = sqlx::query_as::query_as(
        "SELECT l.worker_id,l.generation,l.expires_at_ms,a.status,c.status,p.repository,
                COALESCE(aps.base_commit,p.base_commit),COALESCE(aps.spec_sha256,s.spec_sha256),
                COALESCE(aps.spec_json,s.spec_json),COALESCE(ca.execution_mode,'NONE'),
                COALESCE(aps.kind,'UNIT'),COALESCE(aps.integration_candidates_json,'[]'),c.id
         FROM attempts a
         JOIN runs r ON r.id=a.run_id
         JOIN campaigns c ON c.id=r.campaign_id
         JOIN actions ac ON ac.id=c.action_id
         JOIN projects p ON p.id=ac.project_id
         JOIN action_specs s ON s.action_id=ac.id
         LEFT JOIN attempt_specs aps ON aps.attempt_id=a.id
         LEFT JOIN campaign_authorizations ca ON ca.campaign_id=c.id
         LEFT JOIN worker_leases l ON l.attempt_id=a.id
         WHERE a.id=?1",
    )
    .bind(attempt_id)
    .fetch_optional(&mut *connection)
    .await?;
    let (
        worker_id,
        generation,
        expires_at_ms,
        attempt_status,
        campaign_status,
        repository,
        base_commit,
        spec_sha256,
        spec_json,
        execution_mode,
        kind,
        integration_candidates,
        campaign_id,
    ) = row.ok_or(Error::NotFound)?;
    let (work_item_id, authorization_id, policy_id): (String, String, String) =
        sqlx::query_as::query_as(
            "SELECT COALESCE(lt.unit_id,aw.unit_id,li.integration_id,c.id),
                COALESCE(ca.authorization_id,''),COALESCE(ca.policy_id,'')
         FROM attempts a
         JOIN runs r ON r.id=a.run_id
         JOIN campaigns c ON c.id=r.campaign_id
         LEFT JOIN campaign_authorizations ca ON ca.campaign_id=c.id
         LEFT JOIN agent_campaign_work_units aw ON aw.attempt_id=a.id
         LEFT JOIN lead_tasks lt ON lt.attempt_id=a.id
         LEFT JOIN lead_integrations li ON li.attempt_id=a.id
         WHERE a.id=?1",
        )
        .bind(attempt_id)
        .fetch_one(&mut *connection)
        .await?;
    Ok(CandidateContext {
        worker_id: worker_id.unwrap_or_default(),
        generation: generation.unwrap_or(0),
        expires_at_ms: expires_at_ms.unwrap_or(0),
        attempt_status,
        campaign_status,
        repository,
        base_commit,
        spec_sha256,
        spec_json,
        execution_mode,
        kind,
        integration_candidates: serde_json::from_str(&integration_candidates)
            .map_err(|_| Error::Invalid("stored integration candidates"))?,
        campaign_id,
        work_item_id,
        authorization_id,
        policy_id,
    })
}

fn require_live_lease(
    context: &CandidateContext,
    worker_id: &str,
    generation: i64,
    now_ms: i64,
) -> Result<(), Error> {
    if context.campaign_status != "AUTHORIZED"
        || !matches!(
            context.execution_mode.as_str(),
            "FIXTURE" | "TRUSTED_LOCAL_PROVIDER"
        )
    {
        return Err(Error::Forbidden(
            "campaign lacks an active execution authorization".into(),
        ));
    }
    if context.attempt_status != "LEASED"
        || context.worker_id != worker_id
        || context.generation != generation
        || context.expires_at_ms <= now_ms
    {
        return Err(Error::Forbidden(
            "candidate submission requires the current unexpired lease generation".into(),
        ));
    }
    Ok(())
}

fn validate_candidate_input(input: &NewCandidate) -> Result<(), Error> {
    if input.attempt_id.trim().is_empty()
        || input.attempt_id.len() > 128
        || input.worker_id.trim().is_empty()
        || input.worker_id.len() > 128
        || input.generation <= 0
        || !is_sha256(&input.action_spec_sha256)
        || !is_git_oid(&input.commit_sha)
        || !is_git_oid(&input.tree_sha)
    {
        return Err(Error::Invalid("candidate submission"));
    }
    validate_candidate_finalization(input)
}

fn validate_candidate_finalization(input: &NewCandidate) -> Result<(), Error> {
    match (input.final_source, input.salvage.as_ref()) {
        (crate::quality::CandidateFinalSource::ModelFinal, None) => Ok(()),
        (crate::quality::CandidateFinalSource::ModelFinal, Some(_)) => Err(Error::Invalid(
            "a model final cannot carry stagnation salvage evidence",
        )),
        (crate::quality::CandidateFinalSource::StagnationSalvage, None) => Err(Error::Invalid(
            "stagnation salvage requires a work-item claim",
        )),
        (crate::quality::CandidateFinalSource::StagnationSalvage, Some(claim)) => {
            if claim.work_item_id.trim().is_empty() || claim.work_item_id.len() > 128 {
                return Err(Error::Invalid("stagnation salvage work-item claim"));
            }
            Ok(())
        }
    }
}

/// Derive every salvage fact from immutable Core records. Worker-supplied
/// booleans, counts, diff text and receipt lists are not accepted: the only
/// Worker input is the work-item claim.
#[allow(clippy::too_many_arguments)]
async fn derive_salvage_evidence(
    connection: &mut SqliteConnection,
    input: &NewCandidate,
    context: &CandidateContext,
    spec: &ActionSpec,
    candidate_commit: &str,
    candidate_tree: &str,
    changed: &[String],
    diff_stat: Option<&str>,
) -> Result<Option<CandidateSalvageEvidence>, Error> {
    let Some(claim) = input.salvage.as_ref() else {
        return Ok(None);
    };
    if claim.work_item_id != context.work_item_id {
        return Err(Error::Forbidden(
            "stagnation salvage work item does not match the Attempt".into(),
        ));
    }
    if changed.is_empty() {
        return Err(Error::Forbidden(
            "stagnation salvage requires a non-empty exact candidate diff".into(),
        ));
    }
    if changed.len() > 200 {
        return Err(Error::Forbidden(
            "stagnation salvage diff exceeds the bounded evidence limit".into(),
        ));
    }
    let diff_stat = diff_stat
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            Error::Forbidden("stagnation salvage requires an exact diff summary".into())
        })?;
    if diff_stat.len() > 16_000 {
        return Err(Error::Forbidden(
            "stagnation salvage diff summary exceeds the bounded evidence limit".into(),
        ));
    }

    if spec.checks.is_empty() {
        return Err(Error::Forbidden(format!(
            "{}: stagnation salvage requires at least one frozen acceptance check",
            crate::quality::SALVAGE_EMPTY_FROZEN_CHECKS
        )));
    }
    let checkpoint: Option<(String, String, i64, i64)> = sqlx::query_as::query_as(
        "SELECT checkpoint_id,decision,stagnant_checkpoints,unsuccessful_replans
         FROM progress_checkpoints
         WHERE campaign_id=?1 AND work_item_id=?2 AND attempt_id=?3
         ORDER BY rowid DESC LIMIT 1",
    )
    .bind(&context.campaign_id)
    .bind(&context.work_item_id)
    .bind(&input.attempt_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((checkpoint_id, decision, stagnant_checkpoints, unsuccessful_replans)) = checkpoint
    else {
        return Err(Error::Forbidden(
            "stagnation salvage requires a durable progress diagnose for this Attempt".into(),
        ));
    };
    if decision != "DIAGNOSE" {
        return Err(Error::Forbidden(
            "the latest durable progress decision is not Diagnose".into(),
        ));
    }
    let policy_json: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT progress_policy_json FROM execution_policies WHERE policy_id=?1",
    )
    .bind(&context.policy_id)
    .fetch_optional(&mut *connection)
    .await?;
    let progress: crate::execution_policy::ProgressPolicy = policy_json
        .map(|(value,)| serde_json::from_str(&value))
        .transpose()
        .map_err(|_| Error::Invalid("stored progress policy encoding"))?
        .ok_or_else(|| {
            Error::Forbidden("stagnation salvage has no frozen progress policy".into())
        })?;
    let stagnant_checkpoints = u32::try_from(stagnant_checkpoints).unwrap_or(u32::MAX);
    let unsuccessful_replans = u32::try_from(unsuccessful_replans).unwrap_or(u32::MAX);
    let _ = unsuccessful_replans;
    if !progress.enabled
        || progress.action != crate::execution_policy::ProgressAction::Diagnose
        || stagnant_checkpoints < progress.no_delta_threshold.get()
    {
        return Err(Error::Forbidden(
            "durable progress counts do not meet the frozen Diagnose policy".into(),
        ));
    }

    let (final_nudges,): (i64,) = sqlx::query_as::query_as(
        "SELECT COUNT(*) FROM provider_tool_events e
         JOIN provider_sessions ps ON ps.session_record_id=e.session_record_id
         WHERE ps.attempt_id=?1 AND ps.generation=?2
           AND e.tool='final_nudge' AND e.decision='ERROR'",
    )
    .bind(&input.attempt_id)
    .bind(input.generation)
    .fetch_one(&mut *connection)
    .await?;
    let final_nudges = u64::try_from(final_nudges).unwrap_or(0);
    if final_nudges == 0 {
        return Err(Error::Forbidden(
            "stagnation salvage requires durable Core-recorded final-nudge evidence".into(),
        ));
    }
    let (model_turns,): (i64,) = sqlx::query_as::query_as(
        "SELECT COUNT(*) FROM provider_turn_reservations
         WHERE attempt_id=?1 AND generation=?2 AND state='SETTLED'",
    )
    .bind(&input.attempt_id)
    .bind(input.generation)
    .fetch_one(&mut *connection)
    .await?;
    let model_turns = u64::try_from(model_turns).unwrap_or(0);
    if model_turns == 0 {
        return Err(Error::Forbidden(
            "stagnation salvage requires a durable settled provider turn".into(),
        ));
    }

    let rows: Vec<(String, String, String, String, String)> = sqlx::query_as::query_as(
        "SELECT receipt_id,check_id,command_json,outcome,result_sha256
         FROM execution_check_receipts
         WHERE campaign_id=?1 AND attempt_id=?2 AND work_item_id=?3
           AND generation=?4 AND candidate_commit_sha=?5 AND candidate_tree_sha=?6
         ORDER BY rowid",
    )
    .bind(&context.campaign_id)
    .bind(&input.attempt_id)
    .bind(&context.work_item_id)
    .bind(input.generation)
    .bind(candidate_commit)
    .bind(candidate_tree)
    .fetch_all(&mut *connection)
    .await?;
    let mut receipts = Vec::with_capacity(spec.checks.len());
    let frozen_ids = spec
        .checks
        .iter()
        .map(|check| check.id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    for check in &spec.checks {
        let matches = rows
            .iter()
            .filter(|(_, check_id, _, _, _)| check_id == &check.id)
            .collect::<Vec<_>>();
        if matches.len() != 1 {
            return Err(Error::Forbidden(
                "stagnation salvage requires exactly one execution receipt per frozen check".into(),
            ));
        }
        let (receipt_id, check_id, command_json, outcome, result_sha256) = matches[0];
        let command: Vec<String> = serde_json::from_str(command_json).map_err(|_| {
            Error::Forbidden("stagnation salvage receipt command is invalid".into())
        })?;
        if outcome != "PASS" || command != check.command {
            return Err(Error::Forbidden(
                "stagnation salvage execution receipt is not a PASS for the frozen check".into(),
            ));
        }
        receipts.push(CandidateSalvageCheckReceipt {
            check_id: check_id.clone(),
            receipt_id: receipt_id.clone(),
            result_sha256: result_sha256.clone(),
        });
    }
    if rows.len() != spec.checks.len()
        || rows
            .iter()
            .any(|(_, check_id, _, _, _)| !frozen_ids.contains(check_id.as_str()))
    {
        return Err(Error::Forbidden(
            "stagnation salvage contains extra or mismatched execution receipts".into(),
        ));
    }

    let prior: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT cd.id FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         LEFT JOIN agent_campaign_work_units aw ON aw.attempt_id=a.id
         LEFT JOIN lead_tasks lt ON lt.attempt_id=a.id
         LEFT JOIN lead_integrations li ON li.attempt_id=a.id
         WHERE r.campaign_id=?1
           AND COALESCE(lt.unit_id,aw.unit_id,li.integration_id,r.campaign_id)=?2
           AND cd.final_source='STAGNATION_SALVAGE'
         LIMIT 1",
    )
    .bind(&context.campaign_id)
    .bind(&context.work_item_id)
    .fetch_optional(&mut *connection)
    .await?;
    if prior.is_some() {
        return Err(Error::Conflict(
            "work item already used its one stagnation salvage",
        ));
    }

    Ok(Some(CandidateSalvageEvidence {
        campaign_id: context.campaign_id.clone(),
        work_item_id: context.work_item_id.clone(),
        attempt_id: input.attempt_id.clone(),
        model_turns,
        final_nudges,
        frozen_checks: u64::try_from(spec.checks.len()).unwrap_or(u64::MAX),
        passed_checks: u64::try_from(spec.checks.len()).unwrap_or(u64::MAX),
        written: true,
        decision: "DIAGNOSE".into(),
        reason: "DIAGNOSE_WITH_WRITE_AND_ALL_FROZEN_CHECKS_PASS".into(),
        policy_id: context.policy_id.clone(),
        authorization_id: context.authorization_id.clone(),
        diagnose_checkpoint_id: checkpoint_id,
        stagnant_checkpoints,
        unsuccessful_replans,
        diff: CandidateSalvageDiff {
            changed_files: u64::try_from(changed.len()).unwrap_or(u64::MAX),
            changed_paths: changed.to_vec(),
            diff_stat: diff_stat.to_owned(),
        },
        check_receipts: receipts,
    }))
}

fn validate_receipt_input(role: QualityRole, input: &QualityReceiptInput) -> Result<(), Error> {
    if input.receipt_id.trim().is_empty()
        || input.receipt_id.len() > 128
        || input.principal_id.trim().is_empty()
        || input.principal_id.len() > 128
        || !is_sha256(&input.action_spec_sha256)
        || !is_git_oid(&input.commit_sha)
        || !is_git_oid(&input.tree_sha)
    {
        return Err(Error::Invalid("quality receipt"));
    }
    if input.mechanism != ReviewMechanism::Deterministic {
        return Err(Error::QualityReceipt {
            code: "REVIEW_RECEIPT_INVALID".into(),
            message: "model-backed quality receipts are retired; canonical reviewer evidence is a Core-validated role verdict".into(),
        });
    }
    if !input.oracle_digest.is_empty() && !is_sha256(&input.oracle_digest) {
        return Err(Error::Invalid("quality receipt oracle digest"));
    }
    if role == QualityRole::Verifier && input.reviewer_role.is_some() {
        return Err(Error::Invalid(
            "a verifier receipt cannot claim a reviewer role",
        ));
    }
    crate::review_roles::validate_findings(&input.findings)
        .map_err(|_| Error::Invalid("quality receipt findings"))?;
    if input.result == ReceiptResult::Pass
        && input.findings.iter().any(|finding| {
            matches!(
                finding.severity,
                crate::review::FindingSeverity::Blocking | crate::review::FindingSeverity::Critical
            )
        })
    {
        return Err(Error::Invalid(
            "a passing review cannot carry blocking or critical findings",
        ));
    }
    for value in [
        input.model_provider.as_str(),
        input.model_name.as_str(),
        input.model_reservation_id.as_str(),
        input.model_request_sha256.as_str(),
    ] {
        if !value.is_empty() {
            return Err(Error::QualityReceipt {
                code: "REVIEW_RECEIPT_INVALID".into(),
                message: "deterministic quality receipts cannot carry model provenance".into(),
            });
        }
    }
    if input.input_tokens != 0
        || input.output_tokens != 0
        || input.total_tokens != 0
        || input.cost_micros != 0
        || input.usage_known
    {
        return Err(Error::Invalid(
            "deterministic receipt cannot claim model usage",
        ));
    }
    Ok(())
}

fn is_git_oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

async fn acceptance_oracle_for_candidate_in_tx(
    connection: &mut SqliteConnection,
    candidate_id: &str,
) -> Result<Option<crate::acceptance_oracle::AcceptanceOracle>, Error> {
    let row: Option<(String, String)> = sqlx::query_as::query_as(
        "SELECT COALESCE(aps.action_id,ac.id),COALESCE(aps.base_commit,p.base_commit)
         FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         JOIN campaigns c ON c.id=r.campaign_id
         JOIN actions ac ON ac.id=c.action_id
         JOIN projects p ON p.id=ac.project_id
         LEFT JOIN attempt_specs aps ON aps.attempt_id=a.id
         WHERE cd.id=?1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((action_id, base_commit)) = row else {
        return Err(Error::NotFound);
    };
    super::acceptance_oracle::load_acceptance_oracle(connection, &action_id, &base_commit).await
}

async fn validate_oracle_receipt_binding(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    input: &QualityReceiptInput,
) -> Result<(), Error> {
    let oracle = acceptance_oracle_for_candidate_in_tx(connection, candidate_id).await?;
    match oracle {
        Some(oracle) => {
            oracle.validate().map_err(|error| {
                Error::Validation(format!("acceptance oracle is invalid: {error}"))
            })?;
            if input.oracle_digest.is_empty() {
                return Err(Error::Validation(
                    "acceptance oracle digest is required for this receipt".into(),
                ));
            }
            oracle.verify_digest(&input.oracle_digest).map_err(|_| {
                Error::Validation(
                    "acceptance oracle digest does not match the frozen oracle".into(),
                )
            })?;
        }
        None => {
            if !input.oracle_digest.is_empty() {
                return Err(Error::Validation(
                    "acceptance oracle digest supplied for an Action without a frozen oracle"
                        .into(),
                ));
            }
        }
    }
    Ok(())
}

async fn validate_receipt_binding(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    input: &QualityReceiptInput,
) -> Result<CandidateRecord, Error> {
    let candidate = load_candidate(connection, candidate_id).await?;
    if input.action_spec_sha256 != candidate.action_spec_sha256
        || !input.commit_sha.eq_ignore_ascii_case(&candidate.commit_sha)
        || !input.tree_sha.eq_ignore_ascii_case(&candidate.tree_sha)
    {
        return Err(Error::Forbidden(
            "receipt is not bound to the exact candidate and ActionSpec".into(),
        ));
    }
    if input.principal_id == candidate.implementer_id {
        return Err(Error::Forbidden(
            "implementer cannot provide independent quality evidence".into(),
        ));
    }
    let campaign_id: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT r.campaign_id FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         WHERE cd.id=?1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    if let Some((campaign_id,)) = campaign_id {
        let active: Option<(String, i64)> = sqlx::query_as::query_as(
            "SELECT current_revision_sha256,current_sequence FROM environment_heads
             WHERE scope_kind='CAMPAIGN' AND scope_id=?1",
        )
        .bind(&campaign_id)
        .fetch_optional(&mut *connection)
        .await?;
        if let Some((active_sha, active_seq)) = active.as_ref()
            && (input.environment_revision_sha256 != *active_sha
                || i64::from(input.environment_revision_seq) != *active_seq)
        {
            return Err(Error::Forbidden(format!(
                "ENVIRONMENT_REVISION_STALE: receipt revision {} seq {} does not match the active head {} seq {}",
                input.environment_revision_sha256,
                input.environment_revision_seq,
                active_sha,
                active_seq
            )));
        }
        if active.is_none()
            && (!input.environment_revision_sha256.is_empty()
                || input.environment_revision_seq != 0)
        {
            return Err(Error::Forbidden(
                "ENVIRONMENT_REVISION_STALE: receipt claims a revision for an environment without a head"
                    .into(),
            ));
        }
    }
    Ok(candidate)
}

async fn replayed_receipt(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    role: QualityRole,
    input: &QualityReceiptInput,
) -> Result<Option<QualityReceiptRecord>, Error> {
    let Some(existing) = load_receipt_by_id(connection, &input.receipt_id).await? else {
        return Ok(None);
    };
    if existing.candidate_id == candidate_id
        && existing.role == role
        && receipt_matches(&existing, input)
    {
        return Ok(Some(existing));
    }
    Err(Error::Conflict("receipt id reused with different evidence"))
}

async fn ensure_receipt_available(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    role: QualityRole,
    input: &QualityReceiptInput,
) -> Result<(), Error> {
    let existing = load_receipts_by_role(connection, candidate_id, role).await?;
    match role {
        QualityRole::Verifier
            if !existing.is_empty()
                && !existing.iter().all(|receipt| {
                    receipt.environment_revision_sha256 != input.environment_revision_sha256
                        || receipt.environment_revision_seq != input.environment_revision_seq
                }) =>
        {
            return Err(Error::Conflict(
                "candidate already has a verifier receipt for this environment revision",
            ));
        }
        QualityRole::Reviewer
            if existing
                .iter()
                .any(|receipt| receipt.principal_id == input.principal_id) =>
        {
            return Err(Error::Conflict(
                "candidate already has this reviewer's independent receipt",
            ));
        }
        QualityRole::Reviewer
            if input.reviewer_role.is_some()
                && existing
                    .iter()
                    .any(|receipt| receipt.reviewer_role == input.reviewer_role) =>
        {
            return Err(Error::Conflict(
                "candidate already has a receipt for this reviewer role",
            ));
        }
        _ => {}
    }
    let other_role = match role {
        QualityRole::Verifier => QualityRole::Reviewer,
        QualityRole::Reviewer => QualityRole::Verifier,
    };
    if let Some(other) = load_receipt_by_role(connection, candidate_id, other_role).await?
        && other.principal_id == input.principal_id
    {
        return Err(Error::Forbidden(
            "verifier and reviewer must be independent principals".into(),
        ));
    }
    Ok(())
}

/// Create the durable OPEN disposition for every reviewer finding. A finding
/// without a disposition can never be treated as closed.
async fn ensure_finding_dispositions(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    findings: &[crate::review::ReviewFinding],
    reviewer_principal: &str,
) -> Result<(), Error> {
    if findings.is_empty() {
        return Ok(());
    }
    let request: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT ir.id
         FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         JOIN intake_requests ir ON ir.campaign_id=r.campaign_id
         WHERE cd.id=?1
         LIMIT 1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((request_id,)) = request else {
        return Ok(());
    };
    let now = Utc::now().to_rfc3339();
    for finding in findings {
        let disposition = crate::planning::findings::open_disposition(
            finding,
            &request_id,
            candidate_id,
            reviewer_principal,
        );
        let evidence_refs_json = serde_json::to_string(&disposition.evidence_refs)
            .map_err(|_| Error::Invalid("finding evidence encoding"))?;
        sqlx::query::query(
            "INSERT OR IGNORE INTO finding_dispositions
             (id,request_id,candidate_id,finding_id,route,status,reviewer_principal,
              resolved_by,evidence_refs_json,owner_decision,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,'OPEN',?6,'',?7,NULL,?8,?8)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(&disposition.request_id)
        .bind(candidate_id)
        .bind(&disposition.finding_id)
        .bind(crate::planning::findings::route_code(disposition.route))
        .bind(reviewer_principal)
        .bind(evidence_refs_json)
        .bind(&now)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

async fn insert_receipt(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    role: QualityRole,
    input: &QualityReceiptInput,
    candidate: &CandidateRecord,
) -> Result<QualityReceiptRecord, Error> {
    let findings_json = serde_json::to_string(&input.findings)
        .map_err(|_| Error::Invalid("quality receipt findings"))?;
    let receipt = QualityReceiptRecord {
        receipt_id: input.receipt_id.clone(),
        candidate_id: candidate_id.to_owned(),
        role,
        principal_id: input.principal_id.clone(),
        reviewer_role: input.reviewer_role,
        oracle_digest: input.oracle_digest.clone(),
        environment_revision_sha256: input.environment_revision_sha256.clone(),
        environment_revision_seq: input.environment_revision_seq,
        action_spec_sha256: input.action_spec_sha256.clone(),
        commit_sha: candidate.commit_sha.clone(),
        tree_sha: candidate.tree_sha.clone(),
        result: input.result,
        evidence: input.evidence,
        findings: input.findings.clone(),
        mechanism: input.mechanism,
        model_provider: input.model_provider.clone(),
        model_name: input.model_name.clone(),
        model_reservation_id: input.model_reservation_id.clone(),
        model_request_sha256: input.model_request_sha256.clone(),
        input_tokens: input.input_tokens,
        output_tokens: input.output_tokens,
        total_tokens: input.total_tokens,
        cost_micros: input.cost_micros,
        usage_known: input.usage_known,
        received_at: Utc::now().to_rfc3339(),
    };
    sqlx::query::query(
        "INSERT INTO quality_receipts
         (receipt_id,candidate_id,role,principal_id,reviewer_role,oracle_digest,
          action_spec_sha256,commit_sha,
          tree_sha,result,evidence,findings_json,mechanism,model_provider,model_name,
          model_reservation_id,model_request_sha256,input_tokens,output_tokens,total_tokens,
          cost_micros,usage_known,received_at,environment_revision_sha256,
          environment_revision_seq)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25)",
    )
    .bind(&receipt.receipt_id)
    .bind(&receipt.candidate_id)
    .bind(role.as_str())
    .bind(&receipt.principal_id)
    .bind(
        receipt
            .reviewer_role
            .map(|role| role.as_str())
            .unwrap_or(""),
    )
    .bind(&receipt.oracle_digest)
    .bind(&receipt.action_spec_sha256)
    .bind(&receipt.commit_sha)
    .bind(&receipt.tree_sha)
    .bind(receipt_result_str(receipt.result))
    .bind(evidence_kind_str(receipt.evidence))
    .bind(findings_json)
    .bind(receipt.mechanism.as_str())
    .bind(&receipt.model_provider)
    .bind(&receipt.model_name)
    .bind(&receipt.model_reservation_id)
    .bind(&receipt.model_request_sha256)
    .bind(i64::try_from(receipt.input_tokens).map_err(|_| Error::Invalid("quality receipt usage"))?)
    .bind(
        i64::try_from(receipt.output_tokens)
            .map_err(|_| Error::Invalid("quality receipt usage"))?,
    )
    .bind(i64::try_from(receipt.total_tokens).map_err(|_| Error::Invalid("quality receipt usage"))?)
    .bind(i64::try_from(receipt.cost_micros).map_err(|_| Error::Invalid("quality receipt usage"))?)
    .bind(i64::from(receipt.usage_known))
    .bind(&receipt.received_at)
    .bind(&receipt.environment_revision_sha256)
    .bind(i64::from(receipt.environment_revision_seq))
    .execute(&mut *connection)
    .await?;
    if role == QualityRole::Verifier && !receipt.environment_revision_sha256.is_empty() {
        let revision = super::environment_revisions::environment_revision_by_sha_in_tx(
            connection,
            &receipt.environment_revision_sha256,
        )
        .await?;
        super::environment_revisions::record_candidate_environment_revision_in_tx(
            connection,
            candidate_id,
            &revision,
            "VERIFIER",
            &receipt.received_at,
        )
        .await?;
    }
    if role == QualityRole::Reviewer {
        ensure_finding_dispositions(
            connection,
            candidate_id,
            &receipt.findings,
            &receipt.principal_id,
        )
        .await?;
    }
    record_event(
        connection,
        candidate_id,
        "quality.receipt_recorded",
        &format!(
            "role={} receipt={} principal={} result={:?} evidence={:?}",
            role.as_str(),
            receipt.receipt_id,
            receipt.principal_id,
            receipt.result,
            receipt.evidence
        ),
    )
    .await?;
    Ok(receipt)
}

#[derive(Debug, Clone, Default)]
struct ReviewerRequirement {
    count: usize,
    roles: Vec<crate::planning::ReviewerRole>,
    assignments: BTreeMap<crate::planning::ReviewerRole, String>,
}

type ReviewerRequirementRow = (i64, Option<String>, Option<String>, Option<String>);

impl ReviewerRequirement {
    /// A multi-role Gate may only count receipts when the frozen plan binds
    /// exactly the required role set to principals. An empty assignment set is
    /// valid only for a legacy plan with no required roles.
    fn assignments_match_roles(&self) -> bool {
        if self.roles.is_empty() {
            return self.assignments.is_empty();
        }
        self.assignments.len() == self.roles.len()
            && self
                .roles
                .iter()
                .all(|role| self.assignments.contains_key(role))
    }
}

fn unique_roles(
    roles: impl IntoIterator<Item = crate::planning::ReviewerRole>,
) -> Vec<crate::planning::ReviewerRole> {
    let mut seen = std::collections::BTreeSet::new();
    roles
        .into_iter()
        .filter(|role| seen.insert(*role))
        .collect()
}

async fn reviewer_requirement_for_candidate(
    connection: &mut SqliteConnection,
    candidate_id: &str,
) -> Result<ReviewerRequirement, Error> {
    let row: Option<ReviewerRequirementRow> = sqlx::query_as::query_as(
        "SELECT COALESCE(
               (SELECT rr.reviewer_count FROM campaign_review_requirements rr
                WHERE rr.campaign_id=c.id),
               (SELECT pp.reviewer_count FROM intake_requests ir
                JOIN agentic_participant_plans pp ON pp.request_id=ir.id
                WHERE ir.campaign_id=c.id),
               1),
               (SELECT rr.required_roles_json FROM campaign_review_requirements rr
                WHERE rr.campaign_id=c.id),
               (SELECT rr.required_assignments_json FROM campaign_review_requirements rr
                WHERE rr.campaign_id=c.id),
               (SELECT pp.plan_json FROM intake_requests ir
                JOIN agentic_participant_plans pp ON pp.request_id=ir.id
                WHERE ir.campaign_id=c.id)
             FROM candidates cd
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             WHERE cd.id=?1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    let (stored_count, roles_json, assignments_json, plan_json) = row.ok_or(Error::NotFound)?;
    let mut requirement = ReviewerRequirement {
        count: usize::try_from(stored_count).unwrap_or(1).max(1),
        ..ReviewerRequirement::default()
    };
    if let Some(roles_json) = roles_json {
        let values: Vec<String> = serde_json::from_str(&roles_json).map_err(|_| {
            Error::Validation("frozen reviewer required roles JSON is invalid".into())
        })?;
        let mut roles = Vec::with_capacity(values.len());
        for value in &values {
            let role = crate::planning::ReviewerRole::parse(value).ok_or_else(|| {
                Error::Validation(format!("frozen reviewer role {value:?} is not canonical"))
            })?;
            roles.push(role);
        }
        requirement.roles = unique_roles(roles);
    }
    if let Some(assignments_json) = assignments_json {
        let assignments: Vec<crate::review_roles::ReviewerIdentityAssignment> =
            serde_json::from_str(&assignments_json).map_err(|_| {
                Error::Validation("frozen reviewer assignments JSON is invalid".into())
            })?;
        for assignment in assignments {
            if requirement
                .assignments
                .insert(assignment.role, assignment.principal_id)
                .is_some()
            {
                return Err(Error::Validation(
                    "frozen reviewer assignments repeat a role".into(),
                ));
            }
        }
    }
    if let Some(plan_json) = plan_json {
        let plan: crate::agentic::ParticipantPlan = serde_json::from_str(&plan_json)
            .map_err(|_| Error::Validation("participant plan JSON is invalid".into()))?;
        if requirement.roles.is_empty() {
            requirement.roles = unique_roles(plan.reviewer_roles);
        }
        if requirement.assignments.is_empty() {
            let mut assignments = BTreeMap::new();
            for assignment in plan.reviewer_assignments {
                if assignments
                    .insert(assignment.role, assignment.principal_id)
                    .is_some()
                {
                    return Err(Error::Validation(
                        "participant plan repeats a reviewer role assignment".into(),
                    ));
                }
            }
            requirement.assignments = assignments;
        }
    }
    requirement.count = requirement.count.max(requirement.roles.len());
    Ok(requirement)
}

/// Informational findings on a passing, executed review are observations.
/// They remain durable in the receipt and disposition ledger, but they never
/// block acceptance; warning and higher severities keep their existing rules.
fn informational_observation(
    reviewer: &QualityReceiptRecord,
    finding: &crate::review::ReviewFinding,
) -> bool {
    reviewer.result == ReceiptResult::Pass
        && reviewer.evidence == EvidenceKind::Executed
        && finding.severity == crate::review::FindingSeverity::Info
}

/// Repair authorization consumes actionable findings only. The observation
/// exception is deliberately receipt-aware: Info remains actionable on a
/// non-PASS or non-EXECUTED receipt, exactly as before the observation rule.
fn is_actionable_finding(
    reviewer: &QualityReceiptRecord,
    finding: &crate::review::ReviewFinding,
) -> bool {
    !informational_observation(reviewer, finding)
}

fn actionable_findings(reviewer: &QualityReceiptRecord) -> Vec<crate::review::ReviewFinding> {
    reviewer
        .findings
        .iter()
        .filter(|finding| is_actionable_finding(reviewer, finding))
        .cloned()
        .collect()
}

async fn active_environment_head_for_candidate_in_tx(
    connection: &mut SqliteConnection,
    candidate_id: &str,
) -> Result<Option<(String, i64)>, Error> {
    let row: Option<(String, i64)> = sqlx::query_as::query_as(
        "SELECT h.current_revision_sha256,h.current_sequence
         FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         JOIN environment_heads h ON h.scope_kind='CAMPAIGN' AND h.scope_id=r.campaign_id
         WHERE cd.id=?1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row)
}

async fn evaluate_environment_revision_gate(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    candidate: &CandidateRecord,
    decision: crate::quality::GateDecision,
) -> Result<crate::quality::GateDecision, Error> {
    let row: Option<(String, String)> = sqlx::query_as::query_as(
        "SELECT r.campaign_id,COALESCE(aps.spec_json,s.spec_json)
         FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         JOIN campaigns c ON c.id=r.campaign_id
         JOIN action_specs s ON s.action_id=c.action_id
         LEFT JOIN attempt_specs aps ON aps.attempt_id=a.id
         WHERE cd.id=?1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((campaign_id, spec_json)) = row else {
        return Ok(decision);
    };
    let action_spec: ActionSpec = serde_json::from_str(&spec_json)
        .map_err(|_| Error::Invalid("stored ActionSpec encoding"))?;
    let active: Option<(String, i64)> = sqlx::query_as::query_as(
        "SELECT current_revision_sha256,current_sequence FROM environment_heads
         WHERE scope_kind='CAMPAIGN' AND scope_id=?1",
    )
    .bind(&campaign_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((active_sha, active_seq)) = active else {
        if action_spec.environment_required {
            #[cfg(any(test, feature = "test-support"))]
            {
                // Deterministic unit/component fixtures bind a placeholder
                // environment identity without a real frozen spec row. Only a
                // real persisted frozen spec requires a mutable head.
                let real_spec: Option<(i64,)> =
                    if let Some(spec_sha) = action_spec.environment_spec_sha256.as_deref() {
                        sqlx::query_as::query_as(
                        "SELECT 1 FROM environment_specs WHERE spec_sha256=?1 AND status='FROZEN'",
                    )
                    .bind(spec_sha)
                    .fetch_optional(&mut *connection)
                    .await?
                    } else {
                        None
                    };
                if real_spec.is_none() {
                    return Ok(decision);
                }
            }
            return Ok(crate::quality::GateDecision {
                outcome: GateOutcome::Blocked,
                reasons: vec![
                    "ENVIRONMENT_PLAN_REQUIRED: the candidate requires a frozen environment head revision"
                        .into(),
                ],
            });
        }
        return Ok(decision);
    };
    let active_seq = u32::try_from(active_seq).unwrap_or(0);
    let binding = super::environment_revisions::candidate_environment_revision_in_tx(
        connection,
        candidate_id,
    )
    .await?;
    if binding.as_ref() != Some(&(active_sha.clone(), active_seq)) {
        return Ok(crate::quality::GateDecision {
            outcome: GateOutcome::Blocked,
            reasons: vec![format!(
                "ENVIRONMENT_REVISION_STALE: candidate environment revision {} seq {} is stale; current active revision is {} seq {}",
                binding.as_ref().map(|(sha, _)| sha.as_str()).unwrap_or(""),
                binding.as_ref().map(|(_, seq)| *seq).unwrap_or(0),
                active_sha,
                active_seq
            )],
        });
    }
    let verifier_records =
        load_receipts_by_role(connection, candidate_id, QualityRole::Verifier).await?;
    let active_verifier = verifier_records.iter().rev().find(|receipt| {
        receipt.environment_revision_sha256 == active_sha
            && receipt.environment_revision_seq == active_seq
    });
    let Some(active_verifier) = active_verifier else {
        return Ok(crate::quality::GateDecision {
            outcome: GateOutcome::Blocked,
            reasons: vec![format!(
                "ENVIRONMENT_REVISION_STALE: no verifier receipt is bound to the active environment revision {} seq {}",
                active_sha, active_seq
            )],
        });
    };
    if active_verifier.result != ReceiptResult::Pass
        || active_verifier.evidence != EvidenceKind::Executed
    {
        return Ok(crate::quality::GateDecision {
            outcome: GateOutcome::Blocked,
            reasons: vec![format!(
                "ENVIRONMENT_REVISION_STALE: verifier receipt for active revision {} seq {} is not an executed PASS",
                active_sha, active_seq
            )],
        });
    }
    if !action_spec.checks.is_empty() {
        let rows: Vec<(String, String)> = sqlx::query_as::query_as(
            "SELECT check_id,outcome FROM execution_check_receipts
             WHERE attempt_id=?1 AND environment_revision_sha256=?2
               AND environment_revision_seq=?3
             ORDER BY rowid ASC",
        )
        .bind(&candidate.attempt_id)
        .bind(&active_sha)
        .bind(i64::from(active_seq))
        .fetch_all(&mut *connection)
        .await?;
        let mut latest = std::collections::BTreeMap::<String, String>::new();
        for (check_id, outcome) in rows {
            latest.insert(check_id, outcome);
        }
        for check in &action_spec.checks {
            if let Some(outcome) = latest.get(&check.id).map(String::as_str)
                && outcome != "PASS"
            {
                return Ok(crate::quality::GateDecision {
                    outcome: GateOutcome::Blocked,
                    reasons: vec![format!(
                        "ENVIRONMENT_REVISION_STALE: check {} is {outcome} on active revision {} seq {}",
                        check.id, active_sha, active_seq
                    )],
                });
            }
        }
    }
    let _ = candidate;
    Ok(decision)
}

struct EvaluatedGate {
    decision: crate::quality::GateDecision,
    verifier: QualityReceiptRecord,
    /// Legacy deterministic quality receipts linked through
    /// `gate_decision_reviewers`. Canonical role verdicts are linked through
    /// `gate_decision_role_verdicts` instead.
    reviewers: Vec<QualityReceiptRecord>,
    canonical_verdict_ids: Vec<String>,
    repair_reviewer: Option<QualityReceiptRecord>,
}

struct CanonicalReviewReceipt {
    verdict_id: String,
    receipt: crate::agent_runtime::review_fleet::ReviewReceipt,
}

struct CombinedCanonicalReviewReceipt {
    verdict_id: String,
    receipt: crate::output_contracts::CombinedReviewReceipt,
}

#[derive(Default)]
struct CanonicalReviewEvidence {
    receipts: Vec<CanonicalReviewReceipt>,
    combined: Option<CombinedCanonicalReviewReceipt>,
}

impl CanonicalReviewEvidence {
    fn verdict_ids(&self) -> Vec<String> {
        let mut ids = self
            .receipts
            .iter()
            .map(|receipt| receipt.verdict_id.clone())
            .collect::<Vec<_>>();
        if let Some(combined) = &self.combined {
            ids.push(combined.verdict_id.clone());
        }
        ids
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalReviewerEvidenceReceipt {
    pub receipt_id: String,
    pub principal_id: String,
    pub role: Option<String>,
    pub result: String,
    pub evidence: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CanonicalReviewerEvidenceView {
    pub receipts: Vec<CanonicalReviewerEvidenceReceipt>,
    pub independent_reviewer_count: usize,
}

fn canonical_receipt_error(detail: impl Into<String>) -> Error {
    Error::QualityReceipt {
        code: "REVIEW_RECEIPT_INVALID".into(),
        message: detail.into(),
    }
}

fn review_fleet_gate_error(error: crate::agent_runtime::review_fleet::ReviewFleetError) -> Error {
    Error::QualityReceipt {
        code: error.code().to_owned(),
        message: error.to_string(),
    }
}

fn canonical_route_matches_session(
    route: &crate::output_contracts::ReviewRouteEvidence,
    session_provider: &str,
    session_model: &str,
    session_route_revision: i64,
    session_role: &str,
    session_campaign: &str,
    campaign_id: &str,
) -> bool {
    session_role == "reviewer"
        && session_campaign == campaign_id
        && route.provider == session_provider
        && route.model == session_model
        && i64::from(route.route_revision) == session_route_revision
        && route.route_revision > 0
}

/// Canonical reviewer evidence is persisted only as `role_verdicts` rows bound
/// to a `factory.handoff.v1` review handoff and a reviewer `agent_sessions`
/// row. The Gate reads them back fresh and revalidates shape, digest, session,
/// principal, candidate and route binding before calling
/// `validate_review_gate_receipts`. No model-backed `quality_receipts` row can
/// enter this path.
async fn load_canonical_review_evidence(
    connection: &mut SqliteConnection,
    campaign_id: &str,
    candidate: &CandidateRecord,
) -> Result<Option<CanonicalReviewEvidence>, Error> {
    type VerdictRow = (
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        i64,
        String,
        String,
    );
    let rows: Vec<VerdictRow> = sqlx::query_as::query_as(
        "SELECT v.verdict_id,v.handoff_id,v.schema,v.output_json,v.output_sha256,
                v.validation,h.envelope_json,s.session_id,s.role,s.campaign_id,
                s.principal_id,s.provider,s.model,s.route_revision,v.created_at,s.state
         FROM role_verdicts v
         JOIN agent_handoffs h ON h.handoff_id=v.handoff_id
         JOIN agent_sessions s ON s.session_id=v.session_id
         WHERE h.campaign_id=?1
           AND v.role='reviewer'
           AND v.validation='VALID'
           AND v.schema IN (?2,?3)
         ORDER BY v.created_at DESC,v.verdict_id DESC",
    )
    .bind(campaign_id)
    .bind(crate::agent_runtime::review_fleet::REVIEW_RECEIPT_SCHEMA)
    .bind(crate::agent_runtime::review_fleet::REVIEW_COMBINED_RECEIPT_SCHEMA)
    .fetch_all(&mut *connection)
    .await?;
    // One current verdict per required reviewer specialization. A newer
    // active-session receipt supersedes an older duplicate; exact retries or
    // historical duplicate receipts from the same specialization are selected
    // deterministically instead of making the Gate fail with
    // REVIEW_RECEIPT_INVALID. The unselected rows remain durable evidence but
    // are not linked into the Gate decision.
    type Rank = (bool, String, String);
    let mut selected_receipts: BTreeMap<
        crate::planning::ReviewerRole,
        (Rank, CanonicalReviewReceipt),
    > = BTreeMap::new();
    let mut selected_combined: Option<(Rank, CombinedCanonicalReviewReceipt)> = None;
    for (
        verdict_id,
        _handoff_id,
        schema,
        output_json,
        output_sha256,
        validation,
        envelope_json,
        session_id,
        session_role,
        session_campaign,
        session_principal,
        session_provider,
        session_model,
        session_route_revision,
        created_at,
        session_state,
    ) in rows
    {
        if validation != "VALID" {
            continue;
        }
        let envelope: crate::agent_handoff::HandoffEnvelope = serde_json::from_str(&envelope_json)
            .map_err(|_| canonical_receipt_error("stored review handoff envelope is invalid"))?;
        if envelope.campaign_id != campaign_id {
            return Err(canonical_receipt_error(
                "stored review handoff belongs to another Campaign",
            ));
        }
        if envelope.constraints.candidate_sha.as_deref() != Some(candidate.commit_sha.as_str()) {
            // Historical verdicts for another candidate in the same Campaign
            // are never evidence for this candidate.
            continue;
        }
        if sha256_hex(output_json.as_bytes()) != output_sha256 {
            return Err(canonical_receipt_error(
                "stored review verdict output digest does not match its payload",
            ));
        }
        if envelope.task != crate::agent_handoff::HandoffTask::Review
            || envelope.to_role != "reviewer"
            || envelope.to_session_id.as_deref() != Some(session_id.as_str())
            || envelope.expected_schema != schema
        {
            return Err(canonical_receipt_error(
                "stored review verdict does not match its frozen review handoff",
            ));
        }
        let rank: Rank = (session_state == "ACTIVE", created_at, verdict_id.clone());
        if schema == crate::agent_runtime::review_fleet::REVIEW_RECEIPT_SCHEMA {
            let receipt =
                crate::agent_runtime::review_fleet::decode_review_receipt(output_json.as_bytes())
                    .map_err(review_fleet_gate_error)?;
            if receipt.campaign_id != campaign_id
                || receipt.operation_id != envelope.operation_id
                || receipt.candidate_sha != candidate.commit_sha
                || receipt.reviewer_session_id != session_id
                || receipt.reviewer_principal_id != session_principal
                || receipt.reviewer_mode != crate::execution_profile::ReviewMode::Independent
                || !canonical_route_matches_session(
                    &receipt.route,
                    &session_provider,
                    &session_model,
                    session_route_revision,
                    &session_role,
                    &session_campaign,
                    campaign_id,
                )
            {
                return Err(canonical_receipt_error(
                    "stored independent review receipt does not match its frozen session, principal or candidate",
                ));
            }
            if let Some(role) = envelope.constraints.reviewer_role.as_deref() {
                let parsed = crate::planning::ReviewerRole::parse(role).ok_or_else(|| {
                    canonical_receipt_error("stored review handoff role is not canonical")
                })?;
                if receipt.reviewer_role != parsed {
                    return Err(canonical_receipt_error(
                        "stored independent review receipt role does not match its handoff",
                    ));
                }
            }
            let role = receipt.reviewer_role;
            let replace = selected_receipts
                .get(&role)
                .is_none_or(|(current_rank, _)| rank > *current_rank);
            if replace {
                selected_receipts.insert(
                    role,
                    (
                        rank,
                        CanonicalReviewReceipt {
                            verdict_id,
                            receipt,
                        },
                    ),
                );
            }
        } else if schema == crate::agent_runtime::review_fleet::REVIEW_COMBINED_RECEIPT_SCHEMA {
            let receipt: crate::output_contracts::CombinedReviewReceipt =
                crate::output_contracts::decode_typed(
                    "reviewer",
                    "combined-review",
                    output_json.as_bytes(),
                )
                .map_err(|error| canonical_receipt_error(error.to_string()))?;
            if receipt.schema != crate::output_contracts::SCHEMA_COMBINED_REVIEW_RECEIPT
                || receipt.campaign_id != campaign_id
                || receipt.operation_id != envelope.operation_id
                || receipt.candidate_sha != candidate.commit_sha
                || receipt.reviewer_session_id != session_id
                || receipt.reviewer_principal_id != session_principal
                || receipt.reviewer_mode != crate::execution_profile::ReviewMode::Combined
                || !canonical_route_matches_session(
                    &receipt.route,
                    &session_provider,
                    &session_model,
                    session_route_revision,
                    &session_role,
                    &session_campaign,
                    campaign_id,
                )
            {
                return Err(canonical_receipt_error(
                    "stored combined review receipt does not match its frozen session, principal or candidate",
                ));
            }
            let replace = selected_combined
                .as_ref()
                .is_none_or(|(current_rank, _)| rank > *current_rank);
            if replace {
                selected_combined = Some((
                    rank,
                    CombinedCanonicalReviewReceipt {
                        verdict_id,
                        receipt,
                    },
                ));
            }
        } else {
            return Err(canonical_receipt_error(
                "stored reviewer verdict has an unsupported schema",
            ));
        }
    }
    let mut evidence = CanonicalReviewEvidence {
        receipts: selected_receipts
            .into_values()
            .map(|(_, receipt)| receipt)
            .collect(),
        combined: selected_combined.map(|(_, receipt)| receipt),
    };
    if evidence.receipts.is_empty() && evidence.combined.is_none() {
        Ok(None)
    } else {
        evidence.receipts.sort_by(|left, right| {
            left.receipt
                .reviewer_role
                .cmp(&right.receipt.reviewer_role)
                .then_with(|| left.verdict_id.cmp(&right.verdict_id))
        });
        Ok(Some(evidence))
    }
}

async fn review_floor_for_candidate_in_tx(
    connection: &mut SqliteConnection,
    candidate_id: &str,
) -> Result<crate::execution_profile::ReviewPolicy, Error> {
    use crate::agentic::{Assurance, ParticipantPlan};
    use crate::execution_profile::ExecutionProfileContent;
    use crate::planning::PlanningLane;
    use crate::planning::route::ReviewFloorInput;

    let row: Option<(String, String)> = sqlx::query_as::query_as(
        "SELECT r.campaign_id,COALESCE(ca.risk_class,'R0')
         FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         LEFT JOIN campaign_authorizations ca ON ca.campaign_id=r.campaign_id
         WHERE cd.id=?1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    let (campaign_id, risk_class) = row.ok_or(Error::NotFound)?;
    let risk = match risk_class.as_str() {
        "R1" => crate::lead::RiskClass::R1,
        "R2" => crate::lead::RiskClass::R2,
        "R3" => crate::lead::RiskClass::R3,
        _ => crate::lead::RiskClass::R0,
    };
    let participant_row: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT pp.plan_json
         FROM intake_requests ir
         JOIN agentic_participant_plans pp ON pp.request_id=ir.id
         WHERE ir.campaign_id=?1
         ORDER BY pp.updated_at DESC, pp.request_id DESC LIMIT 1",
    )
    .bind(&campaign_id)
    .fetch_optional(&mut *connection)
    .await?;
    let participant = match participant_row {
        Some((raw,)) => Some(
            serde_json::from_str::<ParticipantPlan>(&raw)
                .map_err(|_| Error::Validation("participant plan JSON is invalid".into()))?,
        ),
        None => None,
    };
    let (lane, assurance) = participant
        .as_ref()
        .map(|plan| {
            (
                crate::agentic::lane_for_route(plan.route).unwrap_or(PlanningLane::Direct),
                plan.assurance,
            )
        })
        .unwrap_or((PlanningLane::Direct, Assurance::Standard));
    let profile_row: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT epr.content_json
         FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         JOIN campaigns c ON c.id=r.campaign_id
         LEFT JOIN campaign_execution_profile_bindings b ON b.campaign_id=c.id
         LEFT JOIN lead_start_evidence e ON e.campaign_id=c.id
         JOIN execution_profile_revisions epr
           ON epr.revision_id = COALESCE(b.profile_revision_id,e.profile_revision_id)
         WHERE cd.id=?1
         LIMIT 1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    let project_policy = profile_row
        .and_then(|(raw,)| serde_json::from_str::<ExecutionProfileContent>(&raw).ok())
        .map(|content| content.review_policy)
        .unwrap_or_default();
    let mut input = ReviewFloorInput::new(lane, assurance, risk);
    input.project_policy = project_policy;
    Ok(crate::planning::route::deterministic_review_floor(&input))
}

fn canonical_receipt_result(
    result: crate::agent_runtime::review_fleet::ReviewResult,
) -> ReceiptResult {
    use crate::agent_runtime::review_fleet::ReviewResult;
    match result {
        ReviewResult::Pass => ReceiptResult::Pass,
        ReviewResult::ChangesRequested => ReceiptResult::ChangesRequested,
        ReviewResult::NotTested => ReceiptResult::NotTested,
    }
}

fn canonical_receipt_evidence(
    evidence: crate::agent_runtime::review_fleet::ReviewEvidence,
) -> EvidenceKind {
    use crate::agent_runtime::review_fleet::ReviewEvidence;
    match evidence {
        ReviewEvidence::Executed => EvidenceKind::Executed,
        ReviewEvidence::Mocked => EvidenceKind::Mocked,
        ReviewEvidence::Unknown => EvidenceKind::Unknown,
    }
}

fn canonical_finding_severity(
    severity: crate::agent_runtime::review_fleet::ReviewSeverity,
) -> crate::review::FindingSeverity {
    use crate::agent_runtime::review_fleet::ReviewSeverity;
    match severity {
        ReviewSeverity::Critical => crate::review::FindingSeverity::Critical,
        ReviewSeverity::Blocking => crate::review::FindingSeverity::Blocking,
        ReviewSeverity::Warning => crate::review::FindingSeverity::Warning,
        ReviewSeverity::Info => crate::review::FindingSeverity::Info,
    }
}

fn canonical_repair_findings(
    receipt_id: &str,
    findings: &[crate::agent_runtime::review_fleet::ReviewFinding],
) -> Vec<crate::review::ReviewFinding> {
    findings
        .iter()
        .filter(|finding| finding.status != crate::planning::FindingStatus::Refuted)
        .map(|finding| {
            let severity = canonical_finding_severity(finding.severity);
            crate::review::ReviewFinding {
                id: format!("{receipt_id}:{}", finding.id),
                severity,
                category: crate::review::FindingCategory::Functional,
                message: finding.message.clone(),
                points: severity.canonical_points(),
                rationale: "canonical reviewer finding from a Core role verdict".into(),
                evidence_refs: finding
                    .evidence_refs
                    .iter()
                    .map(|reference| reference.reference.clone())
                    .collect(),
            }
        })
        .collect()
}

fn synthetic_canonical_reviewer_record(
    candidate: &CandidateRecord,
    receipt_id: &str,
    principal_id: &str,
    result: ReceiptResult,
    evidence: EvidenceKind,
    findings: Vec<crate::review::ReviewFinding>,
) -> QualityReceiptRecord {
    QualityReceiptRecord {
        receipt_id: receipt_id.to_owned(),
        candidate_id: candidate.id.clone(),
        role: QualityRole::Reviewer,
        principal_id: principal_id.to_owned(),
        reviewer_role: None,
        oracle_digest: String::new(),
        action_spec_sha256: candidate.action_spec_sha256.clone(),
        commit_sha: candidate.commit_sha.clone(),
        tree_sha: candidate.tree_sha.clone(),
        result,
        evidence,
        findings,
        mechanism: ReviewMechanism::Deterministic,
        model_provider: String::new(),
        model_name: String::new(),
        model_reservation_id: String::new(),
        model_request_sha256: String::new(),
        input_tokens: 0,
        output_tokens: 0,
        total_tokens: 0,
        cost_micros: 0,
        usage_known: false,
        received_at: Utc::now().to_rfc3339(),
        environment_revision_sha256: String::new(),
        environment_revision_seq: 0,
    }
}

#[allow(clippy::too_many_arguments)]
async fn evaluate_canonical_review_gate(
    connection: &mut SqliteConnection,
    candidate: &CandidateRecord,
    verifier: &QualityReceiptRecord,
    evidence: &CanonicalReviewEvidence,
    requirement: &ReviewerRequirement,
    policy: GatePolicy,
) -> Result<(crate::quality::GateDecision, Option<QualityReceiptRecord>), Error> {
    let floor = review_floor_for_candidate_in_tx(connection, &candidate.id).await?;
    let mut required_roles = if requirement.roles.is_empty() {
        floor
            .required_specializations
            .iter()
            .map(|specialization| crate::planning::ReviewerRole::from(*specialization))
            .collect::<Vec<_>>()
    } else {
        requirement.roles.clone()
    };
    required_roles.sort();
    required_roles.dedup();
    let plan = crate::planning::ReviewerPlan {
        roles: required_roles.clone(),
        required: required_roles,
        independent_principals: true,
    };
    // A plan with required roles is valid only when every required role has
    // exactly one frozen principal assignment. Empty or partial assignments
    // fail closed before any receipt can satisfy the Gate.
    if !requirement.assignments_match_roles() {
        return Ok((
            crate::quality::GateDecision {
                outcome: GateOutcome::Blocked,
                reasons: vec![
                    "reviewer plan does not bind every required role to an authenticated principal"
                        .into(),
                ],
            },
            None,
        ));
    }
    let receipts = evidence
        .receipts
        .iter()
        .map(|entry| entry.receipt.clone())
        .collect::<Vec<_>>();
    let combined = evidence.combined.as_ref().map(|entry| &entry.receipt);
    if let Err(error) = crate::agent_runtime::review_fleet::validate_review_gate_receipts(
        &floor,
        &plan,
        &receipts,
        combined,
        &candidate.implementer_id,
    ) {
        return Ok((
            crate::quality::GateDecision {
                outcome: GateOutcome::Blocked,
                reasons: vec![format!("{}: {error}", error.code())],
            },
            None,
        ));
    }
    // Frozen principal assignments, when present, still bind exact identities.
    let assignment_mismatch = if let Some(combined) = combined {
        combined.specializations.iter().any(|role| {
            requirement
                .assignments
                .get(role)
                .is_some_and(|expected| expected != &combined.reviewer_principal_id)
        })
    } else {
        receipts.iter().any(|receipt| {
            requirement
                .assignments
                .get(&receipt.reviewer_role)
                .is_some_and(|expected| expected != &receipt.reviewer_principal_id)
        })
    };
    if assignment_mismatch {
        return Ok((
            crate::quality::GateDecision {
                outcome: GateOutcome::Blocked,
                reasons: vec![
                    "reviewer principal does not match the frozen role assignment".into(),
                ],
            },
            None,
        ));
    }

    let mut gate_reviewers = Vec::new();
    let mut repair_reviewer = None;
    let mut critical_finding = false;
    let mut blocking_on_pass = false;
    for entry in &evidence.receipts {
        let receipt = &entry.receipt;
        let result = canonical_receipt_result(receipt.result);
        let evidence_kind = canonical_receipt_evidence(receipt.evidence);
        gate_reviewers.push(crate::quality::ReviewerReceipt {
            receipt_id: receipt.receipt_id.clone(),
            principal_id: receipt.reviewer_principal_id.clone(),
            action_spec_hash: candidate.action_spec_sha256.clone(),
            candidate_commit_sha: candidate.commit_sha.clone(),
            candidate_tree_sha: candidate.tree_sha.clone(),
            result,
            evidence: evidence_kind,
        });
        critical_finding |= receipt.findings.iter().any(|finding| {
            finding.severity == crate::agent_runtime::review_fleet::ReviewSeverity::Critical
                && finding.status != crate::planning::FindingStatus::Refuted
        });
        blocking_on_pass |= receipt.result
            == crate::agent_runtime::review_fleet::ReviewResult::Pass
            && receipt.findings.iter().any(|finding| {
                matches!(
                    finding.severity,
                    crate::agent_runtime::review_fleet::ReviewSeverity::Blocking
                        | crate::agent_runtime::review_fleet::ReviewSeverity::Critical
                ) && finding.status != crate::planning::FindingStatus::Refuted
            });
        let findings = canonical_repair_findings(&receipt.receipt_id, &receipt.findings);
        if !findings.is_empty() && repair_reviewer.is_none() {
            repair_reviewer = Some(synthetic_canonical_reviewer_record(
                candidate,
                &receipt.receipt_id,
                &receipt.reviewer_principal_id,
                result,
                evidence_kind,
                findings,
            ));
        }
    }
    if let Some(entry) = &evidence.combined {
        let receipt = &entry.receipt;
        let result = canonical_receipt_result(receipt.result);
        let evidence_kind = canonical_receipt_evidence(receipt.evidence);
        gate_reviewers.push(crate::quality::ReviewerReceipt {
            receipt_id: receipt.receipt_id.clone(),
            principal_id: receipt.reviewer_principal_id.clone(),
            action_spec_hash: candidate.action_spec_sha256.clone(),
            candidate_commit_sha: candidate.commit_sha.clone(),
            candidate_tree_sha: candidate.tree_sha.clone(),
            result,
            evidence: evidence_kind,
        });
        critical_finding |= receipt.findings.iter().any(|finding| {
            finding.severity == crate::agent_runtime::review_fleet::ReviewSeverity::Critical
                && finding.status != crate::planning::FindingStatus::Refuted
        });
        blocking_on_pass |= receipt.result
            == crate::agent_runtime::review_fleet::ReviewResult::Pass
            && receipt.findings.iter().any(|finding| {
                matches!(
                    finding.severity,
                    crate::agent_runtime::review_fleet::ReviewSeverity::Blocking
                        | crate::agent_runtime::review_fleet::ReviewSeverity::Critical
                ) && finding.status != crate::planning::FindingStatus::Refuted
            });
        let findings = canonical_repair_findings(&receipt.receipt_id, &receipt.findings);
        if !findings.is_empty() && repair_reviewer.is_none() {
            repair_reviewer = Some(synthetic_canonical_reviewer_record(
                candidate,
                &receipt.receipt_id,
                &receipt.reviewer_principal_id,
                result,
                evidence_kind,
                findings,
            ));
        }
    }
    let reviewer_refs = gate_reviewers.iter().collect::<Vec<_>>();
    let mut decision = crate::quality::evaluate_quality_gate_with_reviewers(
        &FrozenActionSpec {
            hash: candidate.action_spec_sha256.clone(),
        },
        &crate::quality::CandidateRevision {
            commit_sha: candidate.commit_sha.clone(),
            tree_sha: candidate.tree_sha.clone(),
            action_spec_hash: candidate.action_spec_sha256.clone(),
        },
        &candidate.implementer_id,
        Some(&to_verifier_receipt(verifier)),
        &reviewer_refs,
        policy,
    );
    if critical_finding
        && matches!(
            decision.outcome,
            GateOutcome::Accepted | GateOutcome::RepairRequired
        )
    {
        decision = crate::quality::GateDecision {
            outcome: GateOutcome::HumanRequired,
            reasons: vec!["critical review finding requires human review".into()],
        };
    }
    if blocking_on_pass && decision.outcome == GateOutcome::Accepted {
        decision = crate::quality::GateDecision {
            outcome: GateOutcome::RepairRequired,
            reasons: vec!["reviewer approval contradicts a blocking finding".into()],
        };
    }
    Ok((decision, repair_reviewer))
}

async fn evaluate_legacy_gate_decision(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    candidate: &CandidateRecord,
    verifier: &QualityReceiptRecord,
    reviewer_records: &[QualityReceiptRecord],
    requirement: &ReviewerRequirement,
    policy: GatePolicy,
) -> Result<Option<(crate::quality::GateDecision, Option<QualityReceiptRecord>)>, Error> {
    if reviewer_records
        .iter()
        .any(|receipt| receipt.mechanism.is_model_backed())
    {
        return Ok(Some((
            crate::quality::GateDecision {
                outcome: GateOutcome::Blocked,
                reasons: vec![
                    "REVIEW_RECEIPT_INVALID: legacy model-backed reviewer receipts are not accepted; canonical reviewer evidence is a role verdict".into(),
                ],
            },
            None,
        )));
    }
    let reviewer_failed = reviewer_records.iter().any(|receipt| {
        matches!(
            receipt.result,
            ReceiptResult::Fail | ReceiptResult::ChangesRequested
        )
    });
    let assignment_set_invalid = !requirement.assignments_match_roles();
    let mut principals = std::collections::BTreeSet::new();
    let mut covered_roles = std::collections::BTreeSet::new();
    let mut assignment_mismatch = false;
    let mut unrequired_role = false;
    let mut roleless_receipt = false;
    for receipt in reviewer_records {
        principals.insert(receipt.principal_id.as_str());
        let Some(role) = receipt.reviewer_role else {
            if !requirement.roles.is_empty() {
                roleless_receipt = true;
            }
            continue;
        };
        if !requirement.roles.is_empty() && !requirement.roles.contains(&role) {
            unrequired_role = true;
            continue;
        }
        if let Some(expected) = requirement.assignments.get(&role)
            && expected != &receipt.principal_id
        {
            assignment_mismatch = true;
        }
        covered_roles.insert(role);
    }
    let coverage_ok = !assignment_set_invalid
        && !assignment_mismatch
        && principals.len() >= requirement.count
        && covered_roles.len() >= requirement.roles.len();
    let reviewer_values = reviewer_records
        .iter()
        .map(to_reviewer_receipt)
        .collect::<Vec<_>>();
    let reviewer_refs = reviewer_values.iter().collect::<Vec<_>>();
    let mut decision = crate::quality::evaluate_quality_gate_with_reviewers(
        &FrozenActionSpec {
            hash: candidate.action_spec_sha256.clone(),
        },
        &crate::quality::CandidateRevision {
            commit_sha: candidate.commit_sha.clone(),
            tree_sha: candidate.tree_sha.clone(),
            action_spec_hash: candidate.action_spec_sha256.clone(),
        },
        &candidate.implementer_id,
        Some(&to_verifier_receipt(verifier)),
        &reviewer_refs,
        policy,
    );
    if !reviewer_records.is_empty() && assignment_set_invalid {
        decision = crate::quality::GateDecision {
            outcome: GateOutcome::Blocked,
            reasons: vec![
                "reviewer plan does not bind every required role to an authenticated principal"
                    .into(),
            ],
        };
    } else if !reviewer_records.is_empty() && unrequired_role {
        decision = crate::quality::GateDecision {
            outcome: GateOutcome::Blocked,
            reasons: vec!["reviewer receipt role is not required by the frozen plan".into()],
        };
    } else if !reviewer_records.is_empty() && roleless_receipt {
        decision = crate::quality::GateDecision {
            outcome: GateOutcome::Blocked,
            reasons: vec![
                "reviewer receipt has no role while the frozen plan requires role coverage".into(),
            ],
        };
    } else if !reviewer_records.is_empty() && assignment_mismatch {
        decision = crate::quality::GateDecision {
            outcome: GateOutcome::Blocked,
            reasons: vec!["reviewer principal does not match the frozen role assignment".into()],
        };
    }
    if !coverage_ok && !reviewer_failed {
        let only_missing_reviewer = decision.outcome == GateOutcome::NotTested
            && decision
                .reasons
                .iter()
                .any(|reason| reason == "independent reviewer receipt is missing");
        if decision.outcome == GateOutcome::Accepted || only_missing_reviewer {
            return Ok(None);
        }
    }
    for reviewer in reviewer_records {
        if reviewer
            .findings
            .iter()
            .any(|finding| finding.severity == crate::review::FindingSeverity::Critical)
            && matches!(
                decision.outcome,
                GateOutcome::Accepted | GateOutcome::RepairRequired
            )
        {
            decision = crate::quality::GateDecision {
                outcome: GateOutcome::HumanRequired,
                reasons: vec!["critical review finding requires human review".into()],
            };
        } else if reviewer.result == ReceiptResult::Pass
            && reviewer
                .findings
                .iter()
                .any(|finding| finding.severity == crate::review::FindingSeverity::Blocking)
            && decision.outcome == GateOutcome::Accepted
        {
            decision = crate::quality::GateDecision {
                outcome: GateOutcome::RepairRequired,
                reasons: vec!["reviewer approval contradicts a blocking finding".into()],
            };
        }
    }
    let mut open_findings = 0usize;
    let mut observations = 0usize;
    for reviewer in reviewer_records {
        for finding in &reviewer.findings {
            if informational_observation(reviewer, finding) {
                observations += 1;
                continue;
            }
            let status: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT status FROM finding_dispositions
                 WHERE candidate_id=?1 AND finding_id=?2",
            )
            .bind(candidate_id)
            .bind(&finding.id)
            .fetch_optional(&mut *connection)
            .await?;
            let closed = matches!(
                status.as_ref().map(|(status,)| status.as_str()),
                Some("RESOLVED") | Some("REFUTED")
            );
            if !closed {
                open_findings += 1;
            }
        }
    }
    if open_findings > 0 && decision.outcome == GateOutcome::Accepted {
        decision = crate::quality::GateDecision {
            outcome: GateOutcome::RepairRequired,
            reasons: vec![format!("{open_findings} reviewer finding(s) remain open")],
        };
    }
    if observations > 0 && decision.outcome == GateOutcome::Accepted {
        decision.reasons.push(format!(
            "{observations} informational reviewer finding(s) recorded as observations"
        ));
    }
    if reviewer_records.is_empty()
        && decision
            .reasons
            .iter()
            .any(|reason| reason == "independent reviewer receipt is missing")
    {
        return Ok(None);
    }
    let repair_reviewer = reviewer_records
        .iter()
        .find(|reviewer| {
            reviewer
                .findings
                .iter()
                .any(|finding| is_actionable_finding(reviewer, finding))
        })
        .cloned();
    Ok(Some((decision, repair_reviewer)))
}

async fn evaluate_gate_decision(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    candidate: &CandidateRecord,
) -> Result<Option<EvaluatedGate>, Error> {
    let verifier = load_receipt_by_role(connection, candidate_id, QualityRole::Verifier).await?;
    let Some(verifier) = verifier.as_ref() else {
        return Ok(None);
    };
    let reviewer_records =
        load_receipts_by_role(connection, candidate_id, QualityRole::Reviewer).await?;
    let (policy, risk_class) = load_gate_policy(connection, candidate_id).await?;
    let requirement = match reviewer_requirement_for_candidate(connection, candidate_id).await {
        Ok(requirement) => requirement,
        Err(Error::Validation(message)) => {
            let decision = crate::quality::GateDecision {
                outcome: GateOutcome::Blocked,
                reasons: vec![format!("REVIEW_PLAN_INVALID: {message}")],
            };
            let decision = crate::quality::apply_salvage_review_policy(
                decision,
                candidate.final_source,
                risk_class.as_deref(),
            );
            return Ok(Some(EvaluatedGate {
                decision,
                verifier: verifier.clone(),
                reviewers: Vec::new(),
                canonical_verdict_ids: Vec::new(),
                repair_reviewer: None,
            }));
        }
        Err(error) => return Err(error),
    };
    let campaign_id: (String,) = sqlx::query_as::query_as(
        "SELECT r.campaign_id FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         WHERE cd.id=?1",
    )
    .bind(candidate_id)
    .fetch_one(&mut *connection)
    .await?;
    let canonical =
        match load_canonical_review_evidence(connection, &campaign_id.0, candidate).await {
            Ok(canonical) => canonical,
            Err(Error::QualityReceipt { code, message }) => {
                let decision = crate::quality::GateDecision {
                    outcome: GateOutcome::Blocked,
                    reasons: vec![format!("{code}: {message}")],
                };
                let decision = crate::quality::apply_salvage_review_policy(
                    decision,
                    candidate.final_source,
                    risk_class.as_deref(),
                );
                return Ok(Some(EvaluatedGate {
                    decision,
                    verifier: verifier.clone(),
                    reviewers: Vec::new(),
                    canonical_verdict_ids: Vec::new(),
                    repair_reviewer: None,
                }));
            }
            Err(error) => return Err(error),
        };
    // Canonical role-verdict evidence is the single review source for a
    // Campaign once present. Historical deterministic or model-backed legacy
    // `quality_receipts` reviewer rows are ignored on this path: they can
    // neither satisfy nor block a canonical Gate. Legacy-only candidates keep
    // using `evaluate_legacy_gate_decision` so pre-cutover evidence stays
    // readable and deterministic receipts continue to work.
    let (mut decision, legacy_linked, canonical_verdict_ids, repair_reviewer) =
        if let Some(canonical) = canonical.as_ref() {
            let (decision, repair_reviewer) = evaluate_canonical_review_gate(
                connection,
                candidate,
                verifier,
                canonical,
                &requirement,
                policy,
            )
            .await?;
            (
                decision,
                Vec::new(),
                canonical.verdict_ids(),
                repair_reviewer,
            )
        } else {
            let Some((decision, repair_reviewer)) = evaluate_legacy_gate_decision(
                connection,
                candidate_id,
                candidate,
                verifier,
                &reviewer_records,
                &requirement,
                policy,
            )
            .await?
            else {
                return Ok(None);
            };
            (
                decision,
                reviewer_records.clone(),
                Vec::new(),
                repair_reviewer,
            )
        };
    if let Some(oracle) = acceptance_oracle_for_candidate_in_tx(connection, candidate_id).await? {
        if let Err(error) = oracle.validate() {
            decision = crate::quality::GateDecision {
                outcome: GateOutcome::Blocked,
                reasons: vec![format!("acceptance oracle is invalid: {error}")],
            };
        } else if let Err(error) = oracle.verify_digest(&verifier.oracle_digest) {
            decision = crate::quality::GateDecision {
                outcome: GateOutcome::NotTested,
                reasons: vec![format!(
                    "verifier receipt acceptance oracle digest is missing or mismatched: {error}"
                )],
            };
        }
    }
    decision = crate::quality::apply_salvage_review_policy(
        decision,
        candidate.final_source,
        risk_class.as_deref(),
    );
    if decision.outcome == GateOutcome::Accepted {
        decision =
            evaluate_environment_revision_gate(connection, candidate_id, candidate, decision)
                .await?;
    } else {
        // A stale environment revision is an explicit blocker even when other
        // evidence already blocked the candidate.
        let env = evaluate_environment_revision_gate(
            connection,
            candidate_id,
            candidate,
            decision.clone(),
        )
        .await?;
        if env
            .reasons
            .iter()
            .any(|reason| reason.starts_with("ENVIRONMENT_REVISION_STALE"))
        {
            decision = env;
        }
    }
    Ok(Some(EvaluatedGate {
        decision,
        verifier: verifier.clone(),
        reviewers: legacy_linked,
        canonical_verdict_ids,
        repair_reviewer,
    }))
}

async fn decide_gate(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    candidate: &CandidateRecord,
) -> Result<Option<GateRecord>, Error> {
    let Some(evaluated) = evaluate_gate_decision(connection, candidate_id, candidate).await? else {
        return Ok(None);
    };
    let gate = GateRecord {
        candidate_id: candidate_id.to_owned(),
        outcome: evaluated.decision.outcome,
        reasons: evaluated.decision.reasons,
        decided_at: Utc::now().to_rfc3339(),
    };
    let reasons_json = serde_json::to_string(&gate.reasons).expect("gate reasons are serializable");
    let existing_gate: Option<(i64,)> =
        sqlx::query_as::query_as("SELECT 1 FROM gate_decisions WHERE candidate_id=?1 LIMIT 1")
            .bind(&gate.candidate_id)
            .fetch_optional(&mut *connection)
            .await?;
    if existing_gate.is_some() {
        // A recorded Gate decision is terminal for its revision. Only a new
        // active environment revision may trigger revision-scoped check and
        // receipt revalidation; late evidence on the decided revision is a
        // conflict, never a second decision.
        let stale_revision =
            match active_environment_head_for_candidate_in_tx(connection, candidate_id).await? {
                Some((active_sha, active_seq)) => {
                    candidate.environment_revision_sha256 != active_sha
                        || i64::from(candidate.environment_revision_seq) != active_seq
                }
                None => false,
            };
        if !stale_revision {
            return Err(Error::Conflict("candidate already has a gate decision"));
        }
    }
    let has_revision: Option<(i64,)> = sqlx::query_as::query_as(
        "SELECT 1 FROM gate_decision_revisions WHERE candidate_id=?1 LIMIT 1",
    )
    .bind(&gate.candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    if has_revision.is_some() || existing_gate.is_some() {
        sqlx::query::query(
            "INSERT INTO gate_decision_revisions (candidate_id,outcome,reasons_json,decided_at)
             VALUES (?1,?2,?3,?4)",
        )
        .bind(&gate.candidate_id)
        .bind(gate_outcome_str(gate.outcome))
        .bind(reasons_json)
        .bind(&gate.decided_at)
        .execute(&mut *connection)
        .await?;
    } else {
        sqlx::query::query("INSERT INTO gate_decisions VALUES (?1,?2,?3,?4)")
            .bind(&gate.candidate_id)
            .bind(gate_outcome_str(gate.outcome))
            .bind(reasons_json)
            .bind(&gate.decided_at)
            .execute(&mut *connection)
            .await?;
    }
    for reviewer in &evaluated.reviewers {
        sqlx::query::query(
            "INSERT OR IGNORE INTO gate_decision_reviewers (candidate_id,reviewer_receipt_id)
             VALUES (?1,?2)",
        )
        .bind(&gate.candidate_id)
        .bind(&reviewer.receipt_id)
        .execute(&mut *connection)
        .await?;
    }
    for verdict_id in &evaluated.canonical_verdict_ids {
        sqlx::query::query(
            "INSERT OR IGNORE INTO gate_decision_role_verdicts (candidate_id,verdict_id)
             VALUES (?1,?2)",
        )
        .bind(&gate.candidate_id)
        .bind(verdict_id)
        .execute(&mut *connection)
        .await?;
    }
    record_event(
        connection,
        candidate_id,
        "quality.gate_decided",
        &format!("outcome={:?}", gate.outcome),
    )
    .await?;
    project_gate_to_run(connection, candidate_id, &gate).await?;
    if let Some(reviewer) = evaluated.repair_reviewer.as_ref() {
        record_gate_repair_authorization(
            connection,
            &gate,
            candidate,
            reviewer,
            &evaluated.verifier,
        )
        .await?;
    }
    super::agent_workgraph::apply_gate_outcome_tx(
        connection,
        candidate_id,
        gate_outcome_str(gate.outcome),
    )
    .await?;
    Ok(Some(gate))
}

async fn reevaluate_gate_for_candidate_in_tx(
    connection: &mut SqliteConnection,
    candidate_id: &str,
) -> Result<Option<GateRecord>, Error> {
    let candidate = load_candidate(connection, candidate_id).await?;
    let Some(current) = load_gate(connection, candidate_id).await? else {
        return Ok(None);
    };
    let Some(evaluated) = evaluate_gate_decision(connection, candidate_id, &candidate).await?
    else {
        super::agent_workgraph::apply_gate_outcome_tx(
            connection,
            candidate_id,
            gate_outcome_str(current.outcome),
        )
        .await?;
        return Ok(Some(current));
    };
    if current.outcome == evaluated.decision.outcome
        && current.reasons == evaluated.decision.reasons
    {
        for reviewer in &evaluated.reviewers {
            sqlx::query::query(
                "INSERT OR IGNORE INTO gate_decision_reviewers (candidate_id,reviewer_receipt_id)
                 VALUES (?1,?2)",
            )
            .bind(candidate_id)
            .bind(&reviewer.receipt_id)
            .execute(&mut *connection)
            .await?;
        }
        for verdict_id in &evaluated.canonical_verdict_ids {
            sqlx::query::query(
                "INSERT OR IGNORE INTO gate_decision_role_verdicts (candidate_id,verdict_id)
                 VALUES (?1,?2)",
            )
            .bind(candidate_id)
            .bind(verdict_id)
            .execute(&mut *connection)
            .await?;
        }
        super::agent_workgraph::apply_gate_outcome_tx(
            connection,
            candidate_id,
            gate_outcome_str(current.outcome),
        )
        .await?;
        return Ok(Some(current));
    }
    let gate = GateRecord {
        candidate_id: candidate_id.to_owned(),
        outcome: evaluated.decision.outcome,
        reasons: evaluated.decision.reasons,
        decided_at: Utc::now().to_rfc3339(),
    };
    let reasons_json = serde_json::to_string(&gate.reasons).expect("gate reasons are serializable");
    sqlx::query::query(
        "INSERT INTO gate_decision_revisions (candidate_id,outcome,reasons_json,decided_at)
         VALUES (?1,?2,?3,?4)",
    )
    .bind(&gate.candidate_id)
    .bind(gate_outcome_str(gate.outcome))
    .bind(reasons_json)
    .bind(&gate.decided_at)
    .execute(&mut *connection)
    .await?;
    for reviewer in &evaluated.reviewers {
        sqlx::query::query(
            "INSERT OR IGNORE INTO gate_decision_reviewers (candidate_id,reviewer_receipt_id)
             VALUES (?1,?2)",
        )
        .bind(candidate_id)
        .bind(&reviewer.receipt_id)
        .execute(&mut *connection)
        .await?;
    }
    for verdict_id in &evaluated.canonical_verdict_ids {
        sqlx::query::query(
            "INSERT OR IGNORE INTO gate_decision_role_verdicts (candidate_id,verdict_id)
             VALUES (?1,?2)",
        )
        .bind(candidate_id)
        .bind(verdict_id)
        .execute(&mut *connection)
        .await?;
    }
    record_event(
        connection,
        candidate_id,
        "quality.gate_reevaluated",
        &format!("outcome={:?}", gate.outcome),
    )
    .await?;
    project_gate_to_run(connection, candidate_id, &gate).await?;
    super::agent_workgraph::apply_gate_outcome_tx(
        connection,
        candidate_id,
        gate_outcome_str(gate.outcome),
    )
    .await?;
    Ok(Some(gate))
}

async fn project_gate_to_run(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    gate: &GateRecord,
) -> Result<(), Error> {
    let run: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT r.id FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         WHERE cd.id=?1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    let (run_id,) = run.ok_or(Error::NotFound)?;
    let run_status = run_status_for_gate(gate.outcome);
    let run_changed = sqlx::query::query(
        "UPDATE runs SET status=?1 WHERE id=?2 AND status IN ('QUEUED','RUNNING','REPAIR_REQUIRED')",
    )
    .bind(run_status)
    .bind(&run_id)
    .execute(&mut *connection)
    .await?
    .rows_affected();
    if run_changed == 1 {
        record_event(
            connection,
            &run_id,
            "run.status_changed",
            &format!(
                "status={run_status} outcome={}",
                gate_outcome_str(gate.outcome)
            ),
        )
        .await?;
    }
    Ok(())
}

struct RepairContext {
    campaign_id: String,
    work_item_id: String,
    risk_class: String,
    autonomy: AutonomyPolicy,
    prior_authorized_cycles: u32,
}

async fn repair_context(
    connection: &mut SqliteConnection,
    candidate_id: &str,
) -> Result<RepairContext, Error> {
    let row: Option<(String, String, String)> = sqlx::query_as::query_as(
        "SELECT r.campaign_id,
                COALESCE(lt.unit_id, aw.unit_id, li.integration_id, a.id),
                COALESCE(ca.risk_class, '')
         FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         LEFT JOIN agent_campaign_work_units aw ON aw.attempt_id=a.id
         LEFT JOIN lead_tasks lt ON lt.attempt_id=a.id
         LEFT JOIN lead_integrations li ON li.attempt_id=a.id
         LEFT JOIN campaign_authorizations ca ON ca.campaign_id=r.campaign_id
         WHERE cd.id=?1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    let (campaign_id, work_item_id, risk_class) = row.ok_or(Error::NotFound)?;
    let profile: Option<(Option<String>,)> = sqlx::query_as::query_as(
        "SELECT epr.content_json
         FROM lead_start_evidence e
         LEFT JOIN execution_profile_revisions epr
           ON epr.revision_id = e.profile_revision_id
         WHERE e.campaign_id = ?1",
    )
    .bind(&campaign_id)
    .fetch_optional(&mut *connection)
    .await?;
    let autonomy = profile
        .and_then(|(raw,)| raw)
        .and_then(|raw| {
            serde_json::from_str::<crate::execution_profile::ExecutionProfileContent>(&raw)
                .ok()
                .map(|content| content.progress.autonomy)
        })
        .unwrap_or_default();
    let prior: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM autonomy_repairs
         WHERE campaign_id=?1 AND work_item_id=?2 AND decision='AUTHORIZED'",
    )
    .bind(&campaign_id)
    .bind(&work_item_id)
    .fetch_one(&mut *connection)
    .await?;
    Ok(RepairContext {
        campaign_id,
        work_item_id,
        risk_class,
        autonomy,
        prior_authorized_cycles: u32::try_from(prior).unwrap_or(u32::MAX),
    })
}

async fn record_gate_repair_authorization(
    connection: &mut SqliteConnection,
    gate: &GateRecord,
    candidate: &CandidateRecord,
    reviewer: &QualityReceiptRecord,
    verifier: &QualityReceiptRecord,
) -> Result<(), Error> {
    let findings = actionable_findings(reviewer);
    if !matches!(
        gate.outcome,
        GateOutcome::RepairRequired | GateOutcome::HumanRequired
    ) || findings.is_empty()
    {
        return Ok(());
    }
    let score = match autonomy::score_findings(&findings) {
        Ok(score) => score,
        Err(_) => return Ok(()),
    };
    let context = repair_context(connection, &gate.candidate_id).await?;
    let decision = autonomy::authorize_repair(&RepairRequest {
        risk_class: &context.risk_class,
        policy: &context.autonomy,
        findings: &findings,
        reviewer_result: reviewer.result,
        reviewer_evidence_executed: reviewer.evidence == EvidenceKind::Executed,
        reviewer_principal: &reviewer.principal_id,
        implementer_principal: &candidate.implementer_id,
        verifier_principal: &verifier.principal_id,
        prior_repair_cycles: context.prior_authorized_cycles,
    })
    .map_err(|_| Error::Invalid("autonomy repair authorization"))?;
    let (decision, reason_code, reason, cycle_index) = match decision {
        RepairDecision::Authorize { cycle, .. } => (
            "AUTHORIZED",
            "authorized".to_string(),
            "bounded repair authorized".to_string(),
            cycle,
        ),
        RepairDecision::Deny {
            reason_code,
            reason,
        } => (
            "DENIED",
            reason_code,
            reason,
            context.prior_authorized_cycles,
        ),
        RepairDecision::HumanRequired {
            reason_code,
            reason,
        } => (
            "HUMAN_REQUIRED",
            reason_code,
            reason,
            context.prior_authorized_cycles,
        ),
    };
    let policy_sha256 = sha256_hex(
        serde_json::to_vec(&context.autonomy)
            .map_err(|_| Error::Invalid("autonomy policy encoding"))?
            .as_slice(),
    );
    sqlx::query::query(
        "INSERT OR IGNORE INTO autonomy_repairs
         (repair_id,campaign_id,candidate_id,work_item_id,repair_trigger,risk_class,
          total_points,critical_count,blocking_count,warning_count,info_count,cycle_index,
          decision,reason_code,reason,policy_sha256,reviewer_receipt_id,created_at)
         VALUES (?1,?2,?3,?4,'QUALITY_GATE',?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(&context.campaign_id)
    .bind(&gate.candidate_id)
    .bind(&context.work_item_id)
    .bind(&context.risk_class)
    .bind(score.total_points)
    .bind(score.critical_count)
    .bind(score.blocking_count)
    .bind(score.warning_count)
    .bind(score.info_count)
    .bind(cycle_index)
    .bind(decision)
    .bind(reason_code)
    .bind(reason)
    .bind(policy_sha256)
    .bind(&reviewer.receipt_id)
    .bind(&gate.decided_at)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

type CandidateColumns = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    i64,
    String,
    String,
    String,
    i64,
);

fn candidate_from_columns(columns: CandidateColumns) -> Result<CandidateRecord, Error> {
    let (
        id,
        attempt_id,
        action_spec_sha256,
        commit_sha,
        tree_sha,
        implementer_id,
        created_at,
        integration,
        lineage,
        final_source,
        environment_revision_sha256,
        environment_revision_seq,
    ) = columns;
    Ok(CandidateRecord {
        id,
        attempt_id,
        action_spec_sha256,
        commit_sha,
        tree_sha,
        implementer_id,
        created_at,
        integration: integration == 1,
        lineage: serde_json::from_str(&lineage).unwrap_or_default(),
        final_source: crate::quality::CandidateFinalSource::parse(&final_source)
            .ok_or(Error::Invalid("stored candidate final source"))?,
        environment_revision_sha256,
        environment_revision_seq: u32::try_from(environment_revision_seq).unwrap_or(0),
    })
}

async fn load_candidate(
    connection: &mut SqliteConnection,
    id: &str,
) -> Result<CandidateRecord, Error> {
    let row: Option<CandidateColumns> = sqlx::query_as::query_as(
        "SELECT id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,
                integration,lineage_json,final_source,environment_revision_sha256,
                environment_revision_seq
         FROM candidates WHERE id=?1",
    )
    .bind(id)
    .fetch_optional(connection)
    .await?;
    row.map(candidate_from_columns)
        .transpose()?
        .ok_or(Error::NotFound)
}

async fn load_candidate_for_attempt(
    connection: &mut SqliteConnection,
    attempt_id: &str,
) -> Result<Option<CandidateRecord>, Error> {
    let row: Option<CandidateColumns> = sqlx::query_as::query_as(
        "SELECT id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,
                integration,lineage_json,final_source,environment_revision_sha256,
                environment_revision_seq
         FROM candidates WHERE attempt_id=?1",
    )
    .bind(attempt_id)
    .fetch_optional(connection)
    .await?;
    row.map(candidate_from_columns).transpose()
}

fn autonomy_repair_from_row(row: &SqliteRow) -> Result<AutonomyRepairRecord, Error> {
    Ok(AutonomyRepairRecord {
        repair_id: row.try_get("repair_id")?,
        campaign_id: row.try_get("campaign_id")?,
        candidate_id: row.try_get("candidate_id")?,
        work_item_id: row.try_get("work_item_id")?,
        repair_trigger: row.try_get("repair_trigger")?,
        risk_class: row.try_get("risk_class")?,
        total_points: row.try_get::<i64, _>("total_points")? as u16,
        critical_count: row.try_get::<i64, _>("critical_count")? as u32,
        blocking_count: row.try_get::<i64, _>("blocking_count")? as u32,
        warning_count: row.try_get::<i64, _>("warning_count")? as u32,
        info_count: row.try_get::<i64, _>("info_count")? as u32,
        cycle_index: row.try_get::<i64, _>("cycle_index")? as u32,
        decision: row.try_get("decision")?,
        reason_code: row.try_get("reason_code")?,
        reason: row.try_get("reason")?,
        policy_sha256: row.try_get("policy_sha256")?,
        reviewer_receipt_id: row.try_get("reviewer_receipt_id")?,
        created_at: row.try_get("created_at")?,
    })
}

fn receipt_from_row(row: &SqliteRow) -> Result<QualityReceiptRecord, Error> {
    let role: String = row.try_get("role")?;
    let reviewer_role: String = row.try_get("reviewer_role")?;
    let result: String = row.try_get("result")?;
    let evidence: String = row.try_get("evidence")?;
    let findings: String = row.try_get("findings_json")?;
    let mechanism: String = row.try_get("mechanism")?;
    let input_tokens: i64 = row.try_get("input_tokens")?;
    let output_tokens: i64 = row.try_get("output_tokens")?;
    let total_tokens: i64 = row.try_get("total_tokens")?;
    let cost_micros: i64 = row.try_get("cost_micros")?;
    let usage_known: i64 = row.try_get("usage_known")?;
    Ok(QualityReceiptRecord {
        receipt_id: row.try_get("receipt_id")?,
        candidate_id: row.try_get("candidate_id")?,
        role: parse_role(&role)
            .map_err(|()| Error::Invalid("stored quality receipt role is invalid"))?,
        principal_id: row.try_get("principal_id")?,
        reviewer_role: if reviewer_role.is_empty() {
            None
        } else {
            Some(
                crate::planning::ReviewerRole::parse(&reviewer_role)
                    .ok_or(Error::Invalid("stored reviewer role is invalid"))?,
            )
        },
        oracle_digest: row.try_get("oracle_digest")?,
        environment_revision_sha256: row
            .try_get::<String, _>("environment_revision_sha256")
            .unwrap_or_default(),
        environment_revision_seq: row
            .try_get::<i64, _>("environment_revision_seq")
            .unwrap_or(0)
            .try_into()
            .unwrap_or(0),
        action_spec_sha256: row.try_get("action_spec_sha256")?,
        commit_sha: row.try_get("commit_sha")?,
        tree_sha: row.try_get("tree_sha")?,
        result: parse_receipt_result(&result)
            .ok_or(Error::Invalid("stored quality receipt result is invalid"))?,
        evidence: parse_evidence_kind(&evidence)
            .ok_or(Error::Invalid("stored quality receipt evidence is invalid"))?,
        findings: serde_json::from_str(&findings)
            .map_err(|_| Error::Invalid("stored quality receipt findings are invalid"))?,
        mechanism: ReviewMechanism::parse(&mechanism).ok_or(Error::Invalid(
            "stored quality receipt mechanism is invalid",
        ))?,
        model_provider: row.try_get("model_provider")?,
        model_name: row.try_get("model_name")?,
        model_reservation_id: row.try_get("model_reservation_id")?,
        model_request_sha256: row.try_get("model_request_sha256")?,
        input_tokens: u64::try_from(input_tokens)
            .map_err(|_| Error::Invalid("stored quality receipt usage is invalid"))?,
        output_tokens: u64::try_from(output_tokens)
            .map_err(|_| Error::Invalid("stored quality receipt usage is invalid"))?,
        total_tokens: u64::try_from(total_tokens)
            .map_err(|_| Error::Invalid("stored quality receipt usage is invalid"))?,
        cost_micros: u64::try_from(cost_micros)
            .map_err(|_| Error::Invalid("stored quality receipt usage is invalid"))?,
        usage_known: usage_known != 0,
        received_at: row.try_get("received_at")?,
    })
}

async fn load_receipt_by_id(
    connection: &mut SqliteConnection,
    receipt_id: &str,
) -> Result<Option<QualityReceiptRecord>, Error> {
    let row = sqlx::query::query(
        "SELECT receipt_id,candidate_id,role,principal_id,reviewer_role,oracle_digest,
                action_spec_sha256,commit_sha,tree_sha,result,evidence,findings_json,
                mechanism,model_provider,model_name,model_reservation_id,
                model_request_sha256,input_tokens,output_tokens,total_tokens,cost_micros,
                usage_known,received_at,environment_revision_sha256,environment_revision_seq
         FROM quality_receipts WHERE receipt_id=?1",
    )
    .bind(receipt_id)
    .fetch_optional(connection)
    .await?;
    row.as_ref().map(receipt_from_row).transpose()
}

async fn load_receipts_by_role(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    role: QualityRole,
) -> Result<Vec<QualityReceiptRecord>, Error> {
    let rows = sqlx::query::query(
        "SELECT receipt_id,candidate_id,role,principal_id,reviewer_role,oracle_digest,
                action_spec_sha256,commit_sha,tree_sha,result,evidence,findings_json,
                mechanism,model_provider,model_name,model_reservation_id,
                model_request_sha256,input_tokens,output_tokens,total_tokens,cost_micros,
                usage_known,received_at,environment_revision_sha256,environment_revision_seq
         FROM quality_receipts WHERE candidate_id=?1 AND role=?2
         ORDER BY received_at ASC,receipt_id ASC",
    )
    .bind(candidate_id)
    .bind(role.as_str())
    .fetch_all(connection)
    .await?;
    rows.iter().map(receipt_from_row).collect()
}

async fn load_receipt_by_role(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    role: QualityRole,
) -> Result<Option<QualityReceiptRecord>, Error> {
    Ok(load_receipts_by_role(connection, candidate_id, role)
        .await?
        .into_iter()
        .next())
}

fn receipt_matches(existing: &QualityReceiptRecord, input: &QualityReceiptInput) -> bool {
    existing.principal_id == input.principal_id
        && existing.reviewer_role == input.reviewer_role
        && existing
            .oracle_digest
            .eq_ignore_ascii_case(&input.oracle_digest)
        && existing.environment_revision_sha256 == input.environment_revision_sha256
        && existing.environment_revision_seq == input.environment_revision_seq
        && existing.action_spec_sha256 == input.action_spec_sha256
        && existing.commit_sha.eq_ignore_ascii_case(&input.commit_sha)
        && existing.tree_sha.eq_ignore_ascii_case(&input.tree_sha)
        && existing.result == input.result
        && existing.evidence == input.evidence
        && existing.findings == input.findings
        && existing.mechanism == input.mechanism
        && existing.model_provider == input.model_provider
        && existing.model_name == input.model_name
        && existing.model_reservation_id == input.model_reservation_id
        && existing.model_request_sha256 == input.model_request_sha256
        && existing.input_tokens == input.input_tokens
        && existing.output_tokens == input.output_tokens
        && existing.total_tokens == input.total_tokens
        && existing.cost_micros == input.cost_micros
        && existing.usage_known == input.usage_known
}

async fn load_gate(
    connection: &mut SqliteConnection,
    candidate_id: &str,
) -> Result<Option<GateRecord>, Error> {
    let row: Option<(String, String, String)> = sqlx::query_as::query_as(
        "SELECT outcome,reasons_json,decided_at FROM gate_decisions_current WHERE candidate_id=?1",
    )
    .bind(candidate_id)
    .fetch_optional(connection)
    .await?;
    row.map(|(outcome, reasons, decided_at)| {
        Ok(GateRecord {
            candidate_id: candidate_id.to_owned(),
            outcome: parse_gate_outcome(&outcome)
                .ok_or(Error::Invalid("stored gate outcome is invalid"))?,
            reasons: serde_json::from_str(&reasons)
                .map_err(|_| Error::Invalid("stored gate reasons are invalid"))?,
            decided_at,
        })
    })
    .transpose()
}

async fn load_gate_policy(
    connection: &mut SqliteConnection,
    candidate_id: &str,
) -> Result<(GatePolicy, Option<String>), Error> {
    let row: Option<(String, Option<String>, Option<String>)> = sqlx::query_as::query_as(
        "SELECT c.status,ca.risk_class,ca.execution_mode FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         JOIN campaigns c ON c.id=r.campaign_id
         LEFT JOIN campaign_authorizations ca ON ca.campaign_id=c.id
         WHERE cd.id=?1",
    )
    .bind(candidate_id)
    .fetch_optional(connection)
    .await?;
    let (campaign_status, risk, execution_mode) = row.ok_or(Error::NotFound)?;
    let authorization = match (campaign_status.as_str(), execution_mode.as_deref()) {
        ("AUTHORIZED", Some("FIXTURE" | "TRUSTED_LOCAL_PROVIDER")) => {
            AuthorizationStatus::Authorized
        }
        ("BLOCKED_AUTHORIZATION", _) => AuthorizationStatus::HumanApprovalRequired,
        _ => AuthorizationStatus::Denied,
    };
    let risk_status = match risk.as_deref() {
        Some("R0") => RiskStatus::WithinPolicy,
        Some("R1") => RiskStatus::HumanApprovalRequired,
        Some("R2" | "R3") => RiskStatus::ExceedsPolicy,
        _ => RiskStatus::Unknown,
    };
    Ok((
        GatePolicy {
            authorization,
            risk: risk_status,
        },
        risk,
    ))
}

fn to_verifier_receipt(record: &QualityReceiptRecord) -> VerifierReceipt {
    VerifierReceipt {
        receipt_id: record.receipt_id.clone(),
        principal_id: record.principal_id.clone(),
        action_spec_hash: record.action_spec_sha256.clone(),
        candidate_commit_sha: record.commit_sha.clone(),
        candidate_tree_sha: record.tree_sha.clone(),
        result: record.result,
        evidence: record.evidence,
    }
}

fn to_reviewer_receipt(record: &QualityReceiptRecord) -> ReviewerReceipt {
    ReviewerReceipt {
        receipt_id: record.receipt_id.clone(),
        principal_id: record.principal_id.clone(),
        action_spec_hash: record.action_spec_sha256.clone(),
        candidate_commit_sha: record.commit_sha.clone(),
        candidate_tree_sha: record.tree_sha.clone(),
        result: record.result,
        evidence: record.evidence,
    }
}

fn parse_role(value: &str) -> Result<QualityRole, ()> {
    match value {
        "verifier" => Ok(QualityRole::Verifier),
        "reviewer" => Ok(QualityRole::Reviewer),
        _ => Err(()),
    }
}

fn receipt_result_str(value: ReceiptResult) -> &'static str {
    match value {
        ReceiptResult::Pass => "PASS",
        ReceiptResult::Fail => "FAIL",
        ReceiptResult::ChangesRequested => "CHANGES_REQUESTED",
        ReceiptResult::NotTested => "NOT_TESTED",
    }
}

fn parse_receipt_result(value: &str) -> Option<ReceiptResult> {
    match value {
        "PASS" => Some(ReceiptResult::Pass),
        "FAIL" => Some(ReceiptResult::Fail),
        "CHANGES_REQUESTED" => Some(ReceiptResult::ChangesRequested),
        "NOT_TESTED" => Some(ReceiptResult::NotTested),
        _ => None,
    }
}

fn evidence_kind_str(value: EvidenceKind) -> &'static str {
    match value {
        EvidenceKind::Executed => "EXECUTED",
        EvidenceKind::Mocked => "MOCKED",
        EvidenceKind::Unknown => "UNKNOWN",
    }
}

fn parse_evidence_kind(value: &str) -> Option<EvidenceKind> {
    match value {
        "EXECUTED" => Some(EvidenceKind::Executed),
        "MOCKED" => Some(EvidenceKind::Mocked),
        "UNKNOWN" => Some(EvidenceKind::Unknown),
        _ => None,
    }
}

fn run_status_for_gate(value: GateOutcome) -> &'static str {
    match value {
        GateOutcome::Accepted => "ACCEPTED",
        GateOutcome::RepairRequired => "REPAIR_REQUIRED",
        GateOutcome::Blocked | GateOutcome::HumanRequired | GateOutcome::NotTested => "REJECTED",
    }
}

fn gate_outcome_str(value: GateOutcome) -> &'static str {
    match value {
        GateOutcome::Accepted => "ACCEPTED",
        GateOutcome::RepairRequired => "REPAIR_REQUIRED",
        GateOutcome::Blocked => "BLOCKED",
        GateOutcome::HumanRequired => "HUMAN_REQUIRED",
        GateOutcome::NotTested => "NOT_TESTED",
    }
}

fn parse_gate_outcome(value: &str) -> Option<GateOutcome> {
    match value {
        "ACCEPTED" => Some(GateOutcome::Accepted),
        "REPAIR_REQUIRED" => Some(GateOutcome::RepairRequired),
        "BLOCKED" => Some(GateOutcome::Blocked),
        "HUMAN_REQUIRED" => Some(GateOutcome::HumanRequired),
        "NOT_TESTED" => Some(GateOutcome::NotTested),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_handoff::{
        ContextManifest, EvidenceRef, HANDOFF_SCHEMA, HandoffBudget, HandoffConstraints,
        HandoffEnvelope, HandoffTask,
    };
    use crate::agent_runtime::review_fleet::{
        REVIEW_RECEIPT_SCHEMA, ReviewEvidence, ReviewEvidenceRef, ReviewReceipt, ReviewResult,
    };
    use crate::agentic::Assurance;
    use crate::db::{NewAgentSession, QualityReceiptInput, QualityRole, ReviewMechanism};
    use crate::execution_profile::ReviewMode;
    use crate::lead::RiskClass;
    use crate::output_contracts::ReviewRouteEvidence;
    use crate::planning::ReviewerRole;
    use serde_json::json;
    use std::path::PathBuf;
    use uuid::Uuid;

    struct QualityFixture {
        path: PathBuf,
        db: Database,
        candidate_id: String,
        action_spec_sha256: String,
        commit_sha: String,
        tree_sha: String,
    }

    impl Drop for QualityFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    async fn fixture(prefix: &str) -> QualityFixture {
        let path = std::env::temp_dir().join(format!("{prefix}-{}.sqlite", Uuid::new_v4()));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        db.seed_agent_role_route_fixture("reviewer", "fake-reviewer", "reviewer-model")
            .await
            .unwrap();
        let now = Utc::now().to_rfc3339();
        let action_spec_sha256 = "a".repeat(64);
        let commit_sha = "b".repeat(40);
        let tree_sha = "c".repeat(40);
        let run_id = format!("run-{}", Uuid::new_v4());
        let attempt_id = format!("attempt-{}", Uuid::new_v4());
        let candidate_id = format!("candidate-{}", Uuid::new_v4());
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES (?1,'campaign-1','RUNNING',?2)",
        )
        .bind(&run_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at,sandbox_ready)
             VALUES (?1,?2,'COMPLETED',?3,1)",
        )
        .bind(&attempt_id)
        .bind(&run_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,
              integration,lineage_json)
             VALUES (?1,?2,?3,?4,?5,'implementer-quality',?6,0,'[]')",
        )
        .bind(&candidate_id)
        .bind(&attempt_id)
        .bind(&action_spec_sha256)
        .bind(&commit_sha)
        .bind(&tree_sha)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        QualityFixture {
            path,
            db,
            candidate_id,
            action_spec_sha256,
            commit_sha,
            tree_sha,
        }
    }

    fn verifier_receipt(
        fixture: &QualityFixture,
        receipt_id: &str,
        principal: &str,
    ) -> QualityReceiptInput {
        QualityReceiptInput {
            receipt_id: receipt_id.into(),
            principal_id: principal.into(),
            reviewer_role: None,
            oracle_digest: String::new(),
            action_spec_sha256: fixture.action_spec_sha256.clone(),
            commit_sha: fixture.commit_sha.clone(),
            tree_sha: fixture.tree_sha.clone(),
            result: ReceiptResult::Pass,
            evidence: EvidenceKind::Executed,
            findings: Vec::new(),
            mechanism: ReviewMechanism::Deterministic,
            model_provider: String::new(),
            model_name: String::new(),
            model_reservation_id: String::new(),
            model_request_sha256: String::new(),
            input_tokens: 0,
            output_tokens: 0,
            total_tokens: 0,
            cost_micros: 0,
            usage_known: false,
            environment_revision_sha256: String::new(),
            environment_revision_seq: 0,
        }
    }

    async fn reviewer_session(
        db: &Database,
        suffix: &str,
    ) -> (String, String, ReviewRouteEvidence) {
        let identity = format!("identity-reviewer-{suffix}");
        let principal = format!("principal-reviewer-{suffix}");
        db.provision_agent_principal("reviewer", &identity, &principal, "owner")
            .await
            .unwrap();
        let view = db.agent_role_view("reviewer").await.unwrap();
        let session = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "reviewer",
                identity_id: &identity,
                principal_id: &principal,
                role_definition_revision: 1,
                route_revision: view.revision,
                tool_pack: view.effective_route.tool_pack.as_str(),
                provider: &view.effective_route.provider,
                model: &view.effective_route.model,
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let route = ReviewRouteEvidence {
            provider: view.effective_route.provider.clone(),
            model: view.effective_route.model.clone(),
            route_revision: view.revision,
        };
        (session.session_id, principal, route)
    }

    async fn insert_canonical_verdict(
        fixture: &QualityFixture,
        campaign_id: &str,
        suffix: &str,
        role: ReviewerRole,
        created_at: &str,
    ) -> (String, String) {
        let (session_id, principal, route) = reviewer_session(&fixture.db, suffix).await;
        let contract = crate::output_contracts::contract("reviewer", "review").unwrap();
        let receipt_id = format!("receipt-{suffix}");
        let receipt = ReviewReceipt {
            schema: REVIEW_RECEIPT_SCHEMA.into(),
            receipt_id: receipt_id.clone(),
            campaign_id: campaign_id.into(),
            operation_id: "operation-1".into(),
            reviewer_mode: ReviewMode::Independent,
            reviewer_role: role,
            reviewer_session_id: session_id.clone(),
            reviewer_principal_id: principal.clone(),
            candidate_sha: fixture.commit_sha.clone(),
            spec_revision: 1,
            work_graph_revision: 1,
            route,
            bundle_sha256: "b".repeat(64),
            schema_sha256: contract.schema_sha256.clone(),
            result: ReviewResult::Pass,
            evidence: ReviewEvidence::Executed,
            evidence_refs: vec![ReviewEvidenceRef {
                reference: "diff:1".into(),
                sha256: "c".repeat(64),
            }],
            findings: Vec::new(),
        };
        let output_json = serde_json::to_string(&receipt).unwrap();
        let handoff_id = format!("review-handoff-{suffix}-{}", Uuid::new_v4());
        let now = Utc::now().to_rfc3339();
        let expires_at = (Utc::now() + chrono::Duration::minutes(15)).to_rfc3339();
        let envelope = HandoffEnvelope {
            schema: HANDOFF_SCHEMA.into(),
            handoff_id: handoff_id.clone(),
            campaign_id: campaign_id.into(),
            operation_id: "operation-1".into(),
            parent_handoff_id: None,
            correlation_id: format!("correlation-{handoff_id}"),
            idempotency_key: format!("key-{handoff_id}"),
            from_role: "lead".into(),
            from_session_id: "lead-session".into(),
            from_principal_id: "lead-principal".into(),
            to_role: "reviewer".into(),
            to_session_id: Some(session_id.clone()),
            task: HandoffTask::Review,
            expected_schema: REVIEW_RECEIPT_SCHEMA.into(),
            inputs: json!({
                "reviewerRole": role.as_str(),
                "candidateSha": fixture.commit_sha,
                "specRevision": 1,
                "workGraphRevision": 1,
                "reviewBundleSha256": "b".repeat(64),
                "reviewExecutedEvidenceRefs": [{"ref":"diff:1","sha256":"c".repeat(64)}]
            }),
            constraints: HandoffConstraints {
                allowed_paths: vec!["seed.txt".into()],
                forbidden_paths: Vec::new(),
                risk: RiskClass::R0,
                assurance: Assurance::Standard,
                tool_pack_revision: "review-pack".into(),
                read_only: true,
                work_unit_id: None,
                candidate_sha: Some(fixture.commit_sha.clone()),
                repair_packet_id: None,
                spec_revision: Some(1),
                work_graph_revision: Some(1),
                reviewer_role: Some(role.as_str().into()),
                acceptance_criteria: Vec::new(),
                max_output_bytes: 65_536,
            },
            evidence_refs: vec![EvidenceRef {
                r#ref: "diff:1".into(),
                sha256: "c".repeat(64),
            }],
            lease_id: None,
            lease_generation: None,
            budget: HandoffBudget::default(),
            context_manifest: ContextManifest {
                artifact_refs: Vec::new(),
                compaction_count: 0,
                summary_sha256: None,
            },
            created_at: now.clone(),
            expires_at: expires_at.clone(),
            revision: 1,
        };
        let envelope_json = serde_json::to_string(&envelope).unwrap();
        sqlx::query::query(
            "INSERT INTO agent_handoffs
             (handoff_id,schema,campaign_id,operation_id,parent_handoff_id,correlation_id,
              idempotency_key,request_digest,from_role,from_session_id,from_principal_id,
              to_role,to_session_id,task,expected_schema,risk,assurance,lease_id,
              lease_generation,state,envelope_json,revision,expires_at,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,
                     'RUNNING',?20,?21,?22,?23,?23)",
        )
        .bind(&handoff_id)
        .bind(HANDOFF_SCHEMA)
        .bind(campaign_id)
        .bind("operation-1")
        .bind(Option::<String>::None)
        .bind(&envelope.correlation_id)
        .bind(&envelope.idempotency_key)
        .bind(sha256_hex(envelope_json.as_bytes()))
        .bind("lead")
        .bind("lead-session")
        .bind("lead-principal")
        .bind("reviewer")
        .bind(&session_id)
        .bind("review")
        .bind(REVIEW_RECEIPT_SCHEMA)
        .bind("R0")
        .bind("STANDARD")
        .bind(Option::<String>::None)
        .bind(Option::<i64>::None)
        .bind(&envelope_json)
        .bind(1_i64)
        .bind(&expires_at)
        .bind(&now)
        .execute(&fixture.db.pool)
        .await
        .unwrap();
        let verdict_id = format!("verdict-{suffix}-{}", Uuid::new_v4());
        sqlx::query::query(
            "INSERT INTO role_verdicts
             (verdict_id,handoff_id,role,session_id,schema,output_json,output_sha256,
              validation,detail,created_at)
             VALUES (?1,?2,'reviewer',?3,?4,?5,?6,'VALID','',?7)",
        )
        .bind(&verdict_id)
        .bind(&handoff_id)
        .bind(&session_id)
        .bind(REVIEW_RECEIPT_SCHEMA)
        .bind(&output_json)
        .bind(sha256_hex(output_json.as_bytes()))
        .bind(created_at)
        .execute(&fixture.db.pool)
        .await
        .unwrap();
        (verdict_id, session_id)
    }

    async fn set_reviewer_requirement(
        fixture: &QualityFixture,
        roles_json: &str,
        assignments_json: &str,
    ) {
        sqlx::query::query(
            "INSERT INTO campaign_review_requirements
             (campaign_id,reviewer_count,required_roles_json,required_assignments_json,created_at)
             VALUES ('campaign-1',2,?1,?2,?3)",
        )
        .bind(roles_json)
        .bind(assignments_json)
        .bind(Utc::now().to_rfc3339())
        .execute(&fixture.db.pool)
        .await
        .unwrap();
    }

    async fn insert_invalid_participant_plan(fixture: &QualityFixture) {
        let suffix = Uuid::new_v4();
        let profile_id = format!("quality-profile-{suffix}");
        let revision_id = format!("quality-profile-revision-{suffix}");
        let delegation_id = format!("quality-delegation-{suffix}");
        let lead_id = format!("quality-lead-{suffix}");
        let request_id = format!("quality-request-{suffix}");
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO execution_profiles(id,current_revision,content_hash,created_at,updated_at)
             VALUES (?1,1,'hash',?2,?2)",
        )
        .bind(&profile_id)
        .bind(&now)
        .execute(&fixture.db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO execution_profile_revisions
             (revision_id,profile_id,revision,content_json,content_hash,actor,created_at,schema_version)
             VALUES (?1,?2,1,'{}','hash','owner',?3,3)",
        )
        .bind(&revision_id)
        .bind(&profile_id)
        .bind(&now)
        .execute(&fixture.db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO standing_delegations
             (id,principal_id,audit_id,project_id,revision,content_hash,content_json,created_at)
             VALUES (?1,'owner','audit','project-1',1,'hash','{}',?2)",
        )
        .bind(&delegation_id)
        .bind(&now)
        .execute(&fixture.db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO lead_requests
             (id,project_id,action_id,delegation_id,objective,request_hash,
              project_config_hash,state,created_at,updated_at)
             VALUES (?1,'project-1','action-1',?2,'objective','hash','hash','FROZEN',?3,?3)",
        )
        .bind(&lead_id)
        .bind(&delegation_id)
        .bind(&now)
        .execute(&fixture.db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO intake_requests
             (id,project_id,objective,mode,profile_id,profile_revision_id,profile_revision,
              profile_hash,profile_name,action_id,delegation_id,lead_request_id,campaign_id,
              submission_json,submission_hash,idempotency_key,created_at,updated_at)
             VALUES (?1,'project-1','objective','REVIEW_PLAN',?2,?3,1,'hash','profile',
                     'action-1',?4,?5,'campaign-1','{}','hash',?6,?7,?7)",
        )
        .bind(&request_id)
        .bind(&profile_id)
        .bind(&revision_id)
        .bind(&delegation_id)
        .bind(&lead_id)
        .bind(format!("intake-{suffix}"))
        .bind(&now)
        .execute(&fixture.db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO agentic_participant_plans
             (request_id,graph_sha256,route,assurance,work_units,reviewer_count,
              plan_json,plan_sha256,created_at,updated_at)
             VALUES (?1,NULL,'DIRECT','STANDARD',1,1,'not-json',?2,?3,?3)",
        )
        .bind(&request_id)
        .bind("a".repeat(64))
        .bind(&now)
        .execute(&fixture.db.pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn canonical_gate_blocks_empty_or_corrupt_assignments_and_invalid_plan_json() {
        // Required roles with an empty assignment set fail closed.
        let empty = fixture("factory-quality-empty-assignments").await;
        set_reviewer_requirement(&empty, r#"["FUNCTIONAL","CODE_QUALITY"]"#, "[]").await;
        insert_canonical_verdict(
            &empty,
            "campaign-1",
            "empty-functional",
            ReviewerRole::Functional,
            &Utc::now().to_rfc3339(),
        )
        .await;
        insert_canonical_verdict(
            &empty,
            "campaign-1",
            "empty-code-quality",
            ReviewerRole::CodeQuality,
            &Utc::now().to_rfc3339(),
        )
        .await;
        let ingested = empty
            .db
            .record_quality_receipt(
                &empty.candidate_id,
                QualityRole::Verifier,
                &verifier_receipt(&empty, "verifier-empty-assignments", "verifier-1"),
            )
            .await
            .unwrap();
        let gate = ingested
            .gate
            .expect("empty assignments must decide the Gate");
        assert_eq!(gate.outcome, GateOutcome::Blocked);
        assert!(
            gate.reasons
                .iter()
                .any(|reason| reason.contains("does not bind every required role")),
            "{:?}",
            gate.reasons
        );
        empty.db.close().await;

        // Corrupt assignment JSON propagates as a blocked Gate, never as an
        // empty accepted requirement.
        let corrupt = fixture("factory-quality-corrupt-assignments").await;
        set_reviewer_requirement(&corrupt, r#"["FUNCTIONAL","CODE_QUALITY"]"#, "not-json").await;
        insert_canonical_verdict(
            &corrupt,
            "campaign-1",
            "corrupt-functional",
            ReviewerRole::Functional,
            &Utc::now().to_rfc3339(),
        )
        .await;
        insert_canonical_verdict(
            &corrupt,
            "campaign-1",
            "corrupt-code-quality",
            ReviewerRole::CodeQuality,
            &Utc::now().to_rfc3339(),
        )
        .await;
        let ingested = corrupt
            .db
            .record_quality_receipt(
                &corrupt.candidate_id,
                QualityRole::Verifier,
                &verifier_receipt(&corrupt, "verifier-corrupt-assignments", "verifier-1"),
            )
            .await
            .unwrap();
        let gate = ingested
            .gate
            .expect("corrupt assignments must decide the Gate");
        assert_eq!(gate.outcome, GateOutcome::Blocked);
        assert!(
            gate.reasons
                .iter()
                .any(|reason| reason.contains("REVIEW_PLAN_INVALID")),
            "{:?}",
            gate.reasons
        );
        corrupt.db.close().await;

        // Invalid participant plan JSON is propagated rather than silently
        // becoming an empty reviewer requirement.
        let invalid_plan = fixture("factory-quality-invalid-plan-json").await;
        insert_invalid_participant_plan(&invalid_plan).await;
        let helper_error = invalid_plan
            .db
            .candidate_reviewer_roles(&invalid_plan.candidate_id)
            .await
            .unwrap_err();
        assert!(
            matches!(helper_error, Error::Validation(ref detail) if detail.contains("plan")),
            "{helper_error}"
        );
        let ingested = invalid_plan
            .db
            .record_quality_receipt(
                &invalid_plan.candidate_id,
                QualityRole::Verifier,
                &verifier_receipt(&invalid_plan, "verifier-invalid-plan", "verifier-1"),
            )
            .await
            .unwrap();
        let gate = ingested.gate.expect("invalid plan must decide the Gate");
        assert_eq!(gate.outcome, GateOutcome::Blocked);
        assert!(
            gate.reasons
                .iter()
                .any(|reason| reason.contains("REVIEW_PLAN_INVALID")),
            "{:?}",
            gate.reasons
        );
        invalid_plan.db.close().await;
    }

    #[tokio::test]
    async fn mixed_legacy_and_canonical_gate_uses_only_canonical_evidence() {
        let fixture = fixture("factory-quality-mixed-gate").await;
        let functional = insert_canonical_verdict(
            &fixture,
            "campaign-1",
            "mixed-functional",
            ReviewerRole::Functional,
            &Utc::now().to_rfc3339(),
        )
        .await;
        let code_quality = insert_canonical_verdict(
            &fixture,
            "campaign-1",
            "mixed-code-quality",
            ReviewerRole::CodeQuality,
            &Utc::now().to_rfc3339(),
        )
        .await;
        // Legacy deterministic receipt and historical model-backed receipt on
        // the same candidate are ignored once canonical evidence exists.
        let mut legacy = verifier_receipt(&fixture, "legacy-reviewer", "legacy-reviewer");
        legacy.reviewer_role = Some(ReviewerRole::Functional);
        fixture
            .db
            .record_quality_receipt(&fixture.candidate_id, QualityRole::Reviewer, &legacy)
            .await
            .unwrap();
        sqlx::query::query(
            "INSERT INTO quality_receipts
             (receipt_id,candidate_id,role,principal_id,reviewer_role,action_spec_sha256,
              commit_sha,tree_sha,result,evidence,findings_json,mechanism,model_provider,
              model_name,model_reservation_id,model_request_sha256,input_tokens,output_tokens,
              total_tokens,cost_micros,usage_known,received_at)
             VALUES ('historical-model-review',?1,'reviewer','legacy-model-reviewer','FUNCTIONAL',
                     ?2,?3,?4,'PASS','EXECUTED','[]','MODEL','opencode','deepseek-v4.1-flash',
                     'reservation-historical',?5,10,20,30,25,1,?6)",
        )
        .bind(&fixture.candidate_id)
        .bind(&fixture.action_spec_sha256)
        .bind(&fixture.commit_sha)
        .bind(&fixture.tree_sha)
        .bind("e".repeat(64))
        .bind(Utc::now().to_rfc3339())
        .execute(&fixture.db.pool)
        .await
        .unwrap();
        let ingested = fixture
            .db
            .record_quality_receipt(
                &fixture.candidate_id,
                QualityRole::Verifier,
                &verifier_receipt(&fixture, "verifier-mixed", "verifier-1"),
            )
            .await
            .unwrap();
        let gate = ingested.gate.expect("mixed Gate must be decided");
        assert_eq!(gate.outcome, GateOutcome::Accepted, "{:?}", gate.reasons);
        let linked = fixture
            .db
            .gate_role_verdict_ids(&fixture.candidate_id)
            .await
            .unwrap();
        assert!(linked.contains(&functional.0));
        assert!(linked.contains(&code_quality.0));
        fixture.db.close().await;
    }

    #[tokio::test]
    async fn canonical_gate_selects_one_current_verdict_per_specialization() {
        let fixture = fixture("factory-quality-duplicate-specialization").await;
        let code_quality = insert_canonical_verdict(
            &fixture,
            "campaign-1",
            "duplicate-code-quality",
            ReviewerRole::CodeQuality,
            "2026-01-01T00:00:00Z",
        )
        .await;
        let older = insert_canonical_verdict(
            &fixture,
            "campaign-1",
            "duplicate-functional-old",
            ReviewerRole::Functional,
            "2026-01-01T00:00:00Z",
        )
        .await;
        let newer = insert_canonical_verdict(
            &fixture,
            "campaign-1",
            "duplicate-functional-new",
            ReviewerRole::Functional,
            "2026-01-01T00:00:01Z",
        )
        .await;
        let ingested = fixture
            .db
            .record_quality_receipt(
                &fixture.candidate_id,
                QualityRole::Verifier,
                &verifier_receipt(&fixture, "verifier-duplicate-role", "verifier-1"),
            )
            .await
            .unwrap();
        let gate = ingested.gate.expect("duplicate specialization must decide");
        assert_eq!(gate.outcome, GateOutcome::Accepted, "{:?}", gate.reasons);
        let linked = fixture
            .db
            .gate_role_verdict_ids(&fixture.candidate_id)
            .await
            .unwrap();
        assert!(linked.contains(&code_quality.0));
        assert!(linked.contains(&newer.0));
        assert!(!linked.contains(&older.0));
        fixture.db.close().await;
    }

    #[tokio::test]
    async fn legacy_pending_queue_excludes_canonical_review_campaigns() {
        let fixture = fixture("factory-quality-legacy-pending").await;
        fixture
            .db
            .record_quality_receipt(
                &fixture.candidate_id,
                QualityRole::Verifier,
                &verifier_receipt(&fixture, "verifier-pending", "verifier-1"),
            )
            .await
            .unwrap();
        let pending = fixture
            .db
            .pending_quality_candidates("reviewer")
            .await
            .unwrap();
        assert!(pending.contains(&fixture.candidate_id));
        insert_canonical_verdict(
            &fixture,
            "campaign-1",
            "pending-canonical",
            ReviewerRole::Functional,
            &Utc::now().to_rfc3339(),
        )
        .await;
        let pending = fixture
            .db
            .pending_quality_candidates("reviewer")
            .await
            .unwrap();
        assert!(!pending.contains(&fixture.candidate_id));
        let pending = fixture
            .db
            .pending_quality_candidates_for_reviewer("reviewer-legacy", ReviewerRole::Functional)
            .await
            .unwrap();
        assert!(!pending.contains(&fixture.candidate_id));
        fixture.db.close().await;
    }

    #[tokio::test]
    async fn canonical_review_queue_excludes_terminal_and_withdrawn_campaigns() {
        let fixture = fixture("factory-quality-canonical-terminal").await;
        set_reviewer_requirement(
            &fixture,
            r#"["FUNCTIONAL"]"#,
            r#"[{"role":"FUNCTIONAL","principalId":"reviewer-process:FUNCTIONAL","provider":"fake-provider","model":"reviewer-model"}]"#,
        )
        .await;
        let ingested = fixture
            .db
            .record_quality_receipt(
                &fixture.candidate_id,
                QualityRole::Verifier,
                &verifier_receipt(&fixture, "verifier-canonical-terminal", "verifier-1"),
            )
            .await
            .unwrap();
        assert!(
            ingested.gate.is_none(),
            "an active canonical campaign without reviewer evidence must stay undecided"
        );
        let candidate_id = fixture.candidate_id.clone();
        assert_eq!(
            fixture
                .db
                .candidate_campaign_allows_canonical_review(&candidate_id)
                .await
                .unwrap(),
            Some(true)
        );
        assert_eq!(
            fixture
                .db
                .candidates_awaiting_canonical_review(8)
                .await
                .unwrap(),
            vec![candidate_id.clone()]
        );

        // Eligibility is durable across a Core restart.
        fixture.db.close().await;
        let reopened = Database::open(&fixture.path).await.unwrap();
        assert_eq!(
            reopened
                .candidates_awaiting_canonical_review(8)
                .await
                .unwrap(),
            vec![candidate_id.clone()]
        );

        for status in [
            "CANCELLED",
            "FAILED",
            "COMPLETED",
            "BLOCKED_AUTHORIZATION",
            "ACCEPTED",
            "REJECTED",
        ] {
            sqlx::query::query("UPDATE campaigns SET status=?1 WHERE id='campaign-1'")
                .bind(status)
                .execute(&reopened.pool)
                .await
                .unwrap();
            assert_eq!(
                reopened
                    .candidate_campaign_allows_canonical_review(&candidate_id)
                    .await
                    .unwrap(),
                Some(false),
                "Campaign status {status} must be ineligible"
            );
            assert!(
                reopened
                    .candidates_awaiting_canonical_review(8)
                    .await
                    .unwrap()
                    .is_empty(),
                "Campaign status {status} must not enter the canonical review queue"
            );
        }

        sqlx::query::query("UPDATE campaigns SET status='AUTHORIZED' WHERE id='campaign-1'")
            .execute(&reopened.pool)
            .await
            .unwrap();
        assert_eq!(
            reopened
                .candidates_awaiting_canonical_review(8)
                .await
                .unwrap(),
            vec![candidate_id.clone()]
        );

        // A withdrawn or non-running Lead request fails closed even while the
        // raw Campaign status is still AUTHORIZED.
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO standing_delegations
             (id,principal_id,audit_id,project_id,revision,content_hash,content_json,created_at)
             VALUES ('canonical-queue-delegation','owner','audit','project-1',1,'hash','{}',?1)",
        )
        .bind(&now)
        .execute(&reopened.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO lead_requests
             (id,project_id,action_id,delegation_id,objective,request_hash,
              project_config_hash,state,created_at,updated_at)
             VALUES ('canonical-queue-lead','project-1','action-1','canonical-queue-delegation',
                     'objective','hash','hash','RUNNING',?1,?1)",
        )
        .bind(&now)
        .execute(&reopened.pool)
        .await
        .unwrap();
        assert_eq!(
            reopened
                .candidate_campaign_allows_canonical_review(&candidate_id)
                .await
                .unwrap(),
            Some(true)
        );
        sqlx::query::query(
            "UPDATE lead_requests SET state='BLOCKED' WHERE id='canonical-queue-lead'",
        )
        .execute(&reopened.pool)
        .await
        .unwrap();
        assert_eq!(
            reopened
                .candidate_campaign_allows_canonical_review(&candidate_id)
                .await
                .unwrap(),
            Some(false)
        );
        assert!(
            reopened
                .candidates_awaiting_canonical_review(8)
                .await
                .unwrap()
                .is_empty()
        );
        sqlx::query::query(
            "UPDATE lead_requests SET state='RUNNING' WHERE id='canonical-queue-lead'",
        )
        .execute(&reopened.pool)
        .await
        .unwrap();
        assert_eq!(
            reopened
                .candidate_campaign_allows_canonical_review(&candidate_id)
                .await
                .unwrap(),
            Some(true)
        );
        sqlx::query::query(
            "INSERT INTO lead_withdrawals
             (request_id,principal_id,principal_label,reason,created_at)
             VALUES ('canonical-queue-lead','owner','Owner','withdrawn',?1)",
        )
        .bind(&now)
        .execute(&reopened.pool)
        .await
        .unwrap();
        assert_eq!(
            reopened
                .candidate_campaign_allows_canonical_review(&candidate_id)
                .await
                .unwrap(),
            Some(false)
        );
        assert!(
            reopened
                .candidates_awaiting_canonical_review(8)
                .await
                .unwrap()
                .is_empty()
        );
        reopened.close().await;
    }
}
