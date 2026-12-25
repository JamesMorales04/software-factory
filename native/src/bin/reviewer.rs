//! Legacy independent deterministic final-diff reviewer process.
//!
//! This binary is the pre-cutover legacy mode only: Core's canonical reviewer
//! path executes `reviewer` role sessions/handoffs with frozen code-owned
//! prompt bundles and persists canonical `role_verdicts`. This process never
//! authors a system/user prompt, never calls `/model/calls`, never selects a
//! provider/model and never edits the candidate or executes candidate code. It
//! fetches the exact candidate inspection from Core under a dedicated reviewer
//! credential, re-verifies Git identity and scope deterministically and submits
//! a candidate-bound deterministic receipt to the legacy `quality_receipts`
//! endpoint. `/quality/pending` excludes Campaigns with canonical reviewer
//! evidence, and the canonical Gate ignores legacy receipts when canonical
//! role verdicts exist.

use std::{env, path::Path, time::Duration};

use factory_native::{
    db::CandidateInspection,
    quality::{EvidenceKind, ReceiptResult},
    review::{ReviewEvidence, ReviewRequest, ReviewVerdict},
};
use serde_json::json;
use uuid::Uuid;

macro_rules! log_line {
    ($($arg:tt)*) => {
        eprintln!("{}", factory_native::telemetry::redact(&format!($($arg)*)));
    };
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run())
}

struct ReviewerConfig {
    core: reqwest::Url,
    token: String,
    principal: String,
    client: reqwest::Client,
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let core = env::var("FACTORY_CORE_URL").unwrap_or_else(|_| "http://127.0.0.1:8765".into());
    let token = factory_native::secrets::required("FACTORY_REVIEWER_TOKEN")?;
    factory_native::telemetry::register_secret(&token);
    if token.len() < 32 {
        return Err("FACTORY_REVIEWER_TOKEN must be at least 32 bytes".into());
    }
    let principal =
        env::var("FACTORY_REVIEWER_PRINCIPAL").unwrap_or_else(|_| "reviewer-process".into());
    if principal.trim().is_empty() || principal.len() > 128 {
        return Err("FACTORY_REVIEWER_PRINCIPAL is invalid".into());
    }
    let config = ReviewerConfig {
        core: validated_core_url(&core)?,
        token,
        principal,
        client: reqwest::Client::builder()
            .timeout(Duration::from_secs(360))
            .build()?,
    };
    if env::var("FACTORY_REVIEWER_WATCH").as_deref() == Ok("1") {
        return watch(&config).await;
    }
    let candidate_id =
        env::var("FACTORY_CANDIDATE_ID").map_err(|_| "FACTORY_CANDIDATE_ID required")?;
    run_candidate(&config, &candidate_id).await
}

async fn watch(config: &ReviewerConfig) -> Result<(), Box<dyn std::error::Error>> {
    log_line!(
        "reviewer watch mode (legacy deterministic): polling Core for pre-cutover review work"
    );
    loop {
        let response = config
            .client
            .get(config.core.join("quality/pending")?)
            .bearer_auth(&config.token)
            .query(&[("role", "reviewer")])
            .send()
            .await;
        let candidates = match response {
            Ok(response) if response.status().is_success() => {
                match response.json::<serde_json::Value>().await {
                    Ok(body) => body
                        .get("candidates")
                        .and_then(serde_json::Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(serde_json::Value::as_str)
                                .map(str::to_owned)
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
                    Err(error) => {
                        log_line!("reviewer watch: unreadable pending response: {error}");
                        Vec::new()
                    }
                }
            }
            Ok(response) => {
                log_line!(
                    "reviewer watch: Core pending query returned {}",
                    response.status()
                );
                Vec::new()
            }
            Err(error) => {
                log_line!("reviewer watch: Core is unavailable: {error}");
                Vec::new()
            }
        };
        if candidates.is_empty() {
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        }
        for candidate_id in candidates {
            match run_candidate(config, &candidate_id).await {
                Ok(()) => {}
                Err(error) => {
                    log_line!("reviewer watch: candidate {candidate_id} failed: {error}");
                    tokio::time::sleep(Duration::from_secs(10)).await;
                }
            }
        }
    }
}

struct CompletedOutcome {
    commit_sha: String,
    tree_sha: String,
    result: ReceiptResult,
    evidence: EvidenceKind,
    findings: Vec<factory_native::review::ReviewFinding>,
}

async fn run_candidate(
    config: &ReviewerConfig,
    candidate_id: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let inspection: CandidateInspection = config
        .client
        .get(
            config
                .core
                .join(&format!("quality/candidates/{candidate_id}/inspection"))?,
        )
        .bearer_auth(&config.token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let action_spec_sha256 = inspection.action_spec_sha256.clone();
    let oracle_digest = match inspection.acceptance_oracle.as_ref() {
        Some(oracle) => {
            if oracle.digest.trim().is_empty() {
                return Err("acceptance oracle is missing its digest; refusing receipt".into());
            }
            oracle
                .validate()
                .map_err(|error| format!("acceptance oracle is invalid: {error}"))?;
            if oracle.action_id != inspection.action_id
                || !oracle
                    .base_commit
                    .eq_ignore_ascii_case(&inspection.base_commit)
                || oracle.project_id != inspection.action_spec.project_id
            {
                return Err(
                    "acceptance oracle identity does not match the candidate; refusing receipt"
                        .into(),
                );
            }
            oracle
                .frozen_digest()
                .map_err(|error| format!("acceptance oracle digest is invalid: {error}"))?
        }
        None => String::new(),
    };
    // Deterministic final-diff review only. No local prompt construction and
    // no `/model/calls`; any model-backed review requires a Core-issued frozen
    // reviewer session/handoff bundle, which this process does not synthesize.
    let outcome = deterministic_outcome(inspection).await?;
    // Legacy deterministic receipt ingestion; canonical reviewer sessions use
    // Core-owned `role_verdicts` instead of this endpoint.
    let receipt = config
        .client
        .post(config.core.join("quality/deterministic-receipts")?)
        .bearer_auth(&config.token)
        .json(&json!({
            "candidate_id": candidate_id,
            "receipt_id": Uuid::new_v4().to_string(),
            "principal_id": config.principal,
            "oracleDigest": oracle_digest,
            "actionSpecSha256": action_spec_sha256,
            "commitSha": outcome.commit_sha,
            "treeSha": outcome.tree_sha,
            "result": outcome.result,
            "evidence": outcome.evidence,
            "findings": outcome.findings,
            "mechanism": factory_native::db::ReviewMechanism::Deterministic,
        }))
        .send()
        .await?;
    if !receipt.status().is_success() {
        return Err(format!(
            "Core rejected reviewer receipt: {} {}",
            receipt.status(),
            receipt.text().await.unwrap_or_default()
        )
        .into());
    }
    println!(
        "{}",
        serde_json::to_string(&json!({
            "candidateId": candidate_id,
            "commitSha": outcome.commit_sha,
            "treeSha": outcome.tree_sha,
            "verdict": outcome.result,
            "mechanism": factory_native::db::ReviewMechanism::Deterministic,
            "findings": outcome.findings,
        }))?
    );
    Ok(())
}

async fn deterministic_evidence(
    inspection: &CandidateInspection,
) -> Result<ReviewEvidence, Box<dyn std::error::Error>> {
    let repository = inspection.repository.clone();
    let base_commit = inspection.base_commit.clone();
    let commit_sha = inspection.candidate.commit_sha.clone();
    let tree_sha = inspection.candidate.tree_sha.clone();
    let allowed_paths = inspection.action_spec.candidate_scope_paths();
    let lineage = inspection.integration.then_some(inspection.lineage.clone());
    tokio::task::spawn_blocking(move || {
        factory_native::review::review_candidate(&ReviewRequest {
            repository: Path::new(&repository),
            base_commit: &base_commit,
            commit_sha: &commit_sha,
            tree_sha: &tree_sha,
            allowed_paths: &allowed_paths,
            integration_lineage: lineage.as_deref(),
        })
    })
    .await
    .map_err(|error| format!("review task failed: {error}"))?
    .map_err(Into::into)
}

async fn deterministic_outcome(
    inspection: CandidateInspection,
) -> Result<CompletedOutcome, Box<dyn std::error::Error>> {
    let evidence = deterministic_evidence(&inspection).await?;
    let result = match evidence.verdict {
        ReviewVerdict::Approve => ReceiptResult::Pass,
        ReviewVerdict::RequestChanges => ReceiptResult::ChangesRequested,
    };
    Ok(CompletedOutcome {
        commit_sha: evidence.commit_sha,
        tree_sha: evidence.tree_sha,
        result,
        evidence: EvidenceKind::Executed,
        findings: evidence.findings,
    })
}

fn validated_core_url(raw: &str) -> Result<reqwest::Url, Box<dyn std::error::Error>> {
    let container_mode = env::var("FACTORY_CONTAINER_MODE").as_deref() == Ok("1");
    let url = factory_native::service_network::validate_http_origin(
        raw,
        "FACTORY_CORE_URL",
        container_mode,
        &["core-control"],
    )?;
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_loopback_http_origin_with_explicit_port() {
        assert!(validated_core_url("http://127.0.0.1:8765").is_ok());
        for invalid in [
            "https://127.0.0.1:8765",
            "http://127.0.0.1",
            "http://localhost:8765/path",
            "http://user@127.0.0.1:8765",
            "http://example.com:8765",
        ] {
            assert!(validated_core_url(invalid).is_err(), "{invalid}");
        }
    }
}
