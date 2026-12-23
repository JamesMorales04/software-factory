//! Independent final-diff reviewer process.
//!
//! Fetches an exact candidate inspection from Core under a dedicated reviewer
//! credential, re-verifies Git identity and scope, applies deterministic review
//! rules by default, or a bounded model semantic review when
//! `FACTORY_REVIEW_MECHANISM=MODEL`. It submits a candidate-bound receipt with
//! validated findings and model provenance. It never edits the candidate,
//! executes candidate code, holds provider credentials, or uses the
//! implementer/verifier credential.

use std::{
    env,
    path::{Path, PathBuf},
    time::Duration,
};

use factory_native::{
    codex_auth::CodexHome,
    codex_review::{CodexReviewRequest, login, run_review, status},
    db::{CandidateInspection, QualityReceiptRecord, QualityRole, ReviewMechanism},
    quality::{EvidenceKind, ReceiptResult},
    review::{
        FindingCategory, FindingSeverity, ReviewEvidence, ReviewFinding, ReviewRequest,
        ReviewVerdict,
    },
    semantic_review::{
        ReviewBundleRequest, SemanticReviewBundle, SemanticReviewInput, SemanticReviewMechanism,
        SemanticVerdict, VerifierEvidence, build_review_bundle, mechanism_from_env,
        render_semantic_review_prompt,
    },
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

macro_rules! log_line {
    ($($arg:tt)*) => {
        eprintln!("{}", factory_native::telemetry::redact(&format!($($arg)*)));
    };
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelCallResponse {
    reservation_id: String,
    provider: String,
    model: String,
    request_sha256: String,
    content: String,
    input_tokens: u64,
    output_tokens: u64,
    total_tokens: u64,
    cost_micros: u64,
    usage_known: bool,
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
    role: factory_native::planning::ReviewerRole,
    mechanism: Option<SemanticReviewMechanism>,
    client: reqwest::Client,
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(command) = env::args().nth(1) {
        let home = CodexHome::from_env()?;
        match command.as_str() {
            "codex-status" => {
                let status = status(&home).await?;
                println!("{status}");
                if status
                    .get("configurationReady")
                    .and_then(serde_json::Value::as_bool)
                    != Some(true)
                {
                    return Err("Codex review configuration is not ready".into());
                }
                return Ok(());
            }
            "codex-login" => {
                let device_code =
                    env::var("FACTORY_CODEX_LOGIN_MODE").ok().as_deref() != Some("browser");
                println!("{}", login(&home, device_code).await?);
                return Ok(());
            }
            other => {
                return Err(format!(
                    "unsupported reviewer command {other:?}; expected codex-status or codex-login"
                )
                .into());
            }
        }
    }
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
    let role = env::var("FACTORY_REVIEWER_ROLE").unwrap_or_else(|_| "FUNCTIONAL".into());
    let role = factory_native::planning::ReviewerRole::parse(&role)
        .ok_or("FACTORY_REVIEWER_ROLE is not a canonical reviewer role")?;
    let config = ReviewerConfig {
        core: validated_core_url(&core)?,
        token,
        principal,
        role,
        mechanism: match env::var("FACTORY_REVIEW_MECHANISM").ok().as_deref() {
            None | Some("AUTO") => None,
            Some(value) => Some(
                mechanism_from_env(Some(value))
                    .map_err(|error| format!("invalid FACTORY_REVIEW_MECHANISM: {error}"))?,
            ),
        },
        // Must exceed the frozen 300s model-request timeout. A shorter client
        // timeout can cancel the Core call and leave a reservation RESERVED,
        // while the reviewer retries a receipt that Core cannot validate.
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

struct ReviewSelection {
    mechanism: SemanticReviewMechanism,
    provider: String,
    model: String,
    max_output_tokens: u32,
}

async fn review_mechanism(
    config: &ReviewerConfig,
    candidate_id: &str,
) -> Result<ReviewSelection, Box<dyn std::error::Error>> {
    let response = config
        .client
        .get(
            config
                .core
                .join(&format!("quality/candidates/{candidate_id}/review-config"))?,
        )
        .bearer_auth(&config.token)
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!(
            "Core refused semantic review configuration: HTTP {}",
            response.status()
        )
        .into());
    }
    let body: serde_json::Value = response.json().await?;
    let configured_role = body
        .get("reviewerRole")
        .and_then(serde_json::Value::as_str)
        .and_then(factory_native::planning::ReviewerRole::parse);
    if configured_role != Some(config.role) {
        return Err(
            "Core authenticated a different reviewer role than FACTORY_REVIEWER_ROLE".into(),
        );
    }
    let mechanism = match body.get("mechanism").and_then(serde_json::Value::as_str) {
        Some("MODEL") => SemanticReviewMechanism::Model,
        Some("DETERMINISTIC") => SemanticReviewMechanism::Deterministic,
        Some("CODEX_APP_SERVER") => SemanticReviewMechanism::CodexAppServer,
        _ => return Err("Core returned an unsupported review mechanism".into()),
    };
    let max_output_tokens = body
        .get("maxOutputTokens")
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .unwrap_or(0);
    Ok(ReviewSelection {
        mechanism,
        provider: body
            .get("provider")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        model: body
            .get("model")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        max_output_tokens,
    })
}

async fn watch(config: &ReviewerConfig) -> Result<(), Box<dyn std::error::Error>> {
    log_line!("reviewer watch mode: polling Core for candidate-bound review work");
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
    let environment_revision_sha256 = inspection
        .active_environment_revision
        .as_ref()
        .map(|revision| revision.revision_sha256.clone())
        .unwrap_or_default();
    let environment_revision_seq = inspection
        .active_environment_revision
        .as_ref()
        .map(|revision| revision.seq)
        .unwrap_or(0);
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
    let frozen = review_mechanism(config, candidate_id).await?;
    let selection = match config.mechanism {
        Some(mechanism) => ReviewSelection {
            mechanism,
            ..frozen
        },
        None => frozen,
    };
    let outcome = match selection.mechanism {
        SemanticReviewMechanism::Deterministic => deterministic_outcome(inspection).await?,
        SemanticReviewMechanism::CodexAppServer => {
            let deterministic = deterministic_evidence(&inspection).await?;
            if deterministic.verdict == ReviewVerdict::RequestChanges {
                CompletedOutcome {
                    commit_sha: deterministic.commit_sha,
                    tree_sha: deterministic.tree_sha,
                    result: ReceiptResult::ChangesRequested,
                    evidence: EvidenceKind::Executed,
                    findings: Vec::new(),
                    mechanism: ReviewMechanism::Deterministic,
                    provider: String::new(),
                    model: String::new(),
                    reservation_id: String::new(),
                    request_sha256: String::new(),
                    input_tokens: 0,
                    output_tokens: 0,
                    total_tokens: 0,
                    cost_micros: 0,
                    usage_known: false,
                }
            } else {
                codex_outcome(
                    candidate_id,
                    inspection,
                    deterministic,
                    &selection.provider,
                    &selection.model,
                )
                .await?
            }
        }
        SemanticReviewMechanism::Model => {
            let deterministic = deterministic_evidence(&inspection).await?;
            if deterministic.verdict == ReviewVerdict::RequestChanges {
                CompletedOutcome {
                    commit_sha: deterministic.commit_sha,
                    tree_sha: deterministic.tree_sha,
                    result: ReceiptResult::ChangesRequested,
                    evidence: EvidenceKind::Executed,
                    findings: Vec::new(),
                    mechanism: ReviewMechanism::Deterministic,
                    provider: String::new(),
                    model: String::new(),
                    reservation_id: String::new(),
                    request_sha256: String::new(),
                    input_tokens: 0,
                    output_tokens: 0,
                    total_tokens: 0,
                    cost_micros: 0,
                    usage_known: false,
                }
            } else {
                model_outcome(
                    config,
                    candidate_id,
                    inspection,
                    deterministic,
                    selection.max_output_tokens,
                    &selection,
                )
                .await?
            }
        }
    };
    let receipt = config
        .client
        .post(config.core.join("quality/receipts")?)
        .bearer_auth(&config.token)
        .json(&json!({
            "candidate_id": candidate_id,
            "receipt_id": Uuid::new_v4().to_string(),
            "principal_id": config.principal,
            "reviewerRole": config.role.as_str(),
            "oracleDigest": oracle_digest,
            "actionSpecSha256": action_spec_sha256,
            "environmentRevisionSha256": environment_revision_sha256,
            "environmentRevisionSeq": environment_revision_seq,
            "commitSha": outcome.commit_sha,
            "treeSha": outcome.tree_sha,
            "result": outcome.result,
            "evidence": outcome.evidence,
            "findings": outcome.findings,
            "mechanism": outcome.mechanism,
            "modelProvider": outcome.provider,
            "modelName": outcome.model,
            "modelReservationId": outcome.reservation_id,
            "modelRequestSha256": outcome.request_sha256,
            "inputTokens": outcome.input_tokens,
            "outputTokens": outcome.output_tokens,
            "totalTokens": outcome.total_tokens,
            "costMicros": outcome.cost_micros,
            "usageKnown": outcome.usage_known,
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
            "mechanism": outcome.mechanism,
            "modelProvider": outcome.provider,
            "modelName": outcome.model,
            "modelReservationId": outcome.reservation_id,
            "modelRequestSha256": outcome.request_sha256,
            "findings": outcome.findings,
            "inputTokens": outcome.input_tokens,
            "outputTokens": outcome.output_tokens,
            "totalTokens": outcome.total_tokens,
            "costMicros": outcome.cost_micros,
            "usageKnown": outcome.usage_known
        }))?
    );
    Ok(())
}

struct CompletedOutcome {
    commit_sha: String,
    tree_sha: String,
    result: ReceiptResult,
    evidence: EvidenceKind,
    findings: Vec<ReviewFinding>,
    mechanism: ReviewMechanism,
    provider: String,
    model: String,
    reservation_id: String,
    request_sha256: String,
    input_tokens: u64,
    output_tokens: u64,
    total_tokens: u64,
    cost_micros: u64,
    usage_known: bool,
}

async fn deterministic_evidence(
    inspection: &CandidateInspection,
) -> Result<ReviewEvidence, Box<dyn std::error::Error>> {
    let repository = inspection.repository.clone();
    let base_commit = inspection.base_commit.clone();
    let commit_sha = inspection.candidate.commit_sha.clone();
    let tree_sha = inspection.candidate.tree_sha.clone();
    let allowed_paths = inspection.action_spec.allowed_paths.clone();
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
        findings: Vec::new(),
        mechanism: ReviewMechanism::Deterministic,
        provider: String::new(),
        model: String::new(),
        reservation_id: String::new(),
        request_sha256: String::new(),
        input_tokens: 0,
        output_tokens: 0,
        total_tokens: 0,
        cost_micros: 0,
        usage_known: false,
    })
}

fn combine_review_verdicts(deterministic: ReviewVerdict, semantic: ReceiptResult) -> ReceiptResult {
    match (deterministic, semantic) {
        (ReviewVerdict::RequestChanges, _) => ReceiptResult::ChangesRequested,
        (ReviewVerdict::Approve, ReceiptResult::Pass) => ReceiptResult::Pass,
        (ReviewVerdict::Approve, ReceiptResult::ChangesRequested) => {
            ReceiptResult::ChangesRequested
        }
        (ReviewVerdict::Approve, ReceiptResult::NotTested) => ReceiptResult::NotTested,
        (ReviewVerdict::Approve, ReceiptResult::Fail) => ReceiptResult::Fail,
    }
}

async fn model_outcome(
    config: &ReviewerConfig,
    candidate_id: &str,
    inspection: CandidateInspection,
    deterministic: ReviewEvidence,
    max_output_tokens: u32,
    selection: &ReviewSelection,
) -> Result<CompletedOutcome, Box<dyn std::error::Error>> {
    let mut outcome = model_outcome_inner(
        config,
        candidate_id,
        inspection,
        deterministic,
        max_output_tokens,
    )
    .await?;
    fill_missing_provenance(&mut outcome, selection);
    Ok(outcome)
}

async fn model_outcome_inner(
    config: &ReviewerConfig,
    candidate_id: &str,
    inspection: CandidateInspection,
    deterministic: ReviewEvidence,
    max_output_tokens: u32,
) -> Result<CompletedOutcome, Box<dyn std::error::Error>> {
    let (client, core, token, principal) = (
        &config.client,
        &config.core,
        config.token.as_str(),
        config.principal.as_str(),
    );
    let project_id = inspection.action_spec.project_id.clone();
    let commit_sha = deterministic.commit_sha.clone();
    let tree_sha = deterministic.tree_sha.clone();
    let receipts: Vec<QualityReceiptRecord> = match client
        .get(core.join(&format!("quality/candidates/{candidate_id}/receipts"))?)
        .bearer_auth(token)
        .send()
        .await
    {
        Ok(response) => response.json().await.unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    let verifier = receipts
        .iter()
        .find(|receipt| receipt.role == QualityRole::Verifier)
        .map(|receipt| VerifierEvidence {
            principal_id: receipt.principal_id.clone(),
            result: receipt.result,
            evidence: receipt.evidence,
        });
    let bundle = match build_bundle(inspection, candidate_id, verifier).await {
        Ok(bundle) => bundle,
        Err(error) => {
            return Ok(failed_model_outcome(
                &commit_sha,
                &tree_sha,
                candidate_id,
                ReceiptResult::NotTested,
                EvidenceKind::Unknown,
                &format!("semantic review bundle could not be built: {error}"),
                None,
            ));
        }
    };
    let (system_prompt, user_prompt) = render_semantic_review_prompt(&bundle);
    let request = client
        .post(core.join("model/calls")?)
        .bearer_auth(token)
        .json(&json!({
            "role": "semantic_reviewer",
            "principalId": principal,
            "projectId": project_id,
            "objectiveId": candidate_id,
            "scopeId": candidate_id,
            "purpose": "semantic_review",
            "systemPrompt": system_prompt,
            "userPrompt": user_prompt,
            "maxOutputTokens": max_output_tokens
        }))
        .send()
        .await;
    let response = match request {
        Ok(response) => response,
        Err(_) => {
            return Ok(failed_model_outcome(
                &commit_sha,
                &tree_sha,
                candidate_id,
                ReceiptResult::NotTested,
                EvidenceKind::Unknown,
                "semantic model call could not reach Core",
                None,
            ));
        }
    };
    let status = response.status();
    if !status.is_success() {
        let detail = response.text().await.unwrap_or_default();
        let detail = bounded(&factory_native::telemetry::redact(&detail), 300);
        return Ok(failed_model_outcome(
            &commit_sha,
            &tree_sha,
            candidate_id,
            ReceiptResult::NotTested,
            EvidenceKind::Unknown,
            &format!("semantic model call failed with HTTP {status}: {detail}"),
            None,
        ));
    }
    let call: ModelCallResponse = match response.json().await {
        Ok(call) => call,
        Err(_) => {
            return Ok(failed_model_outcome(
                &commit_sha,
                &tree_sha,
                candidate_id,
                ReceiptResult::NotTested,
                EvidenceKind::Unknown,
                "semantic model call returned an unreadable response envelope",
                None,
            ));
        }
    };
    if !call.usage_known {
        return Ok(failed_model_outcome(
            &commit_sha,
            &tree_sha,
            candidate_id,
            ReceiptResult::NotTested,
            EvidenceKind::Unknown,
            "semantic model usage is unknown",
            Some(&call),
        ));
    }
    let input = SemanticReviewInput {
        candidate_commit_sha: bundle.candidate_commit_sha.clone(),
        candidate_tree_sha: bundle.candidate_tree_sha.clone(),
        action_spec_sha256: bundle.action_spec_sha256.clone(),
    };
    let review =
        match factory_native::model_output::decode_semantic_review(call.content.as_bytes(), &input)
        {
            Ok(review) => review,
            Err(error) => {
                let message = bounded(
                    &format!("semantic review output was rejected: {error}"),
                    500,
                );
                return Ok(CompletedOutcome {
                    commit_sha,
                    tree_sha,
                    result: ReceiptResult::Fail,
                    evidence: EvidenceKind::Executed,
                    findings: vec![failure_finding(candidate_id, &message)],
                    mechanism: ReviewMechanism::Model,
                    provider: call.provider,
                    model: call.model,
                    reservation_id: call.reservation_id,
                    request_sha256: call.request_sha256,
                    input_tokens: call.input_tokens,
                    output_tokens: call.output_tokens,
                    total_tokens: call.total_tokens,
                    cost_micros: call.cost_micros,
                    usage_known: call.usage_known,
                });
            }
        };
    let semantic_result = match review.verdict {
        SemanticVerdict::Approve => ReceiptResult::Pass,
        SemanticVerdict::RequestChanges => ReceiptResult::ChangesRequested,
        SemanticVerdict::Uncertain => ReceiptResult::NotTested,
    };
    let result = combine_review_verdicts(deterministic.verdict, semantic_result);
    let mut findings: Vec<ReviewFinding> = deterministic
        .findings
        .into_iter()
        .filter(|finding| !finding.evidence_refs.is_empty())
        .collect();
    findings.extend(review.findings);
    Ok(CompletedOutcome {
        commit_sha,
        tree_sha,
        result,
        evidence: EvidenceKind::Executed,
        findings,
        mechanism: ReviewMechanism::Model,
        provider: call.provider,
        model: call.model,
        reservation_id: call.reservation_id,
        request_sha256: call.request_sha256,
        input_tokens: call.input_tokens,
        output_tokens: call.output_tokens,
        total_tokens: call.total_tokens,
        cost_micros: call.cost_micros,
        usage_known: call.usage_known,
    })
}

async fn codex_outcome(
    candidate_id: &str,
    inspection: CandidateInspection,
    deterministic: ReviewEvidence,
    provider: &str,
    model: &str,
) -> Result<CompletedOutcome, Box<dyn std::error::Error>> {
    let workspace_root =
        PathBuf::from(env::var("FACTORY_REVIEW_WORKSPACE").unwrap_or_else(|_| "/state".into()));
    let timeout = env::var("FACTORY_CODEX_REVIEW_TIMEOUT_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(300)
        .clamp(10, 900);
    let request = CodexReviewRequest {
        repository: PathBuf::from(&inspection.repository),
        workspace_root,
        base_sha: inspection.base_commit.clone(),
        candidate_sha: inspection.candidate.commit_sha.clone(),
        tree_sha: inspection.candidate.tree_sha.clone(),
        model: model.into(),
        timeout: Duration::from_secs(timeout),
    };
    let deterministic_findings: Vec<ReviewFinding> = deterministic
        .findings
        .into_iter()
        .filter(|finding| !finding.evidence_refs.is_empty())
        .collect();
    let outcome = match run_review(&request).await {
        Ok(outcome) => outcome,
        Err(error) => {
            let message = bounded(&format!("Codex App Server review failed: {error}"), 500);
            let commit_sha = inspection.candidate.commit_sha.clone();
            return Ok(CompletedOutcome {
                commit_sha: inspection.candidate.commit_sha,
                tree_sha: inspection.candidate.tree_sha,
                result: ReceiptResult::NotTested,
                evidence: EvidenceKind::Unknown,
                findings: vec![failure_finding(candidate_id, &message)],
                mechanism: ReviewMechanism::CodexAppServer,
                provider: provider.into(),
                model: model.into(),
                reservation_id: String::new(),
                request_sha256: factory_native::hashing::sha256_hex(&format!(
                    "codex-review-failure:v1:{commit_sha}:{message}"
                )),
                input_tokens: 0,
                output_tokens: 0,
                total_tokens: 0,
                cost_micros: 0,
                usage_known: false,
            });
        }
    };
    if !outcome.cleanup_ok {
        log_line!("reviewer: Codex review snapshot cleanup failed for candidate {candidate_id}");
    }
    let usage_known = outcome.usage.is_some();
    let usage = outcome.usage.unwrap_or_default();
    let mut result = outcome.result;
    let mut findings = deterministic_findings;
    findings.extend(outcome.findings);
    if !usage_known {
        if result == ReceiptResult::Pass {
            result = ReceiptResult::NotTested;
        }
        findings.push(failure_finding(
            candidate_id,
            "Codex review completed without measured token usage; acceptance is unavailable",
        ));
    }
    if result != ReceiptResult::Pass && findings.is_empty() {
        findings.push(failure_finding(
            candidate_id,
            "Codex review did not produce an explicit clean result",
        ));
    }
    Ok(CompletedOutcome {
        commit_sha: inspection.candidate.commit_sha,
        tree_sha: inspection.candidate.tree_sha,
        result,
        evidence: EvidenceKind::Executed,
        findings,
        mechanism: ReviewMechanism::CodexAppServer,
        provider: provider.into(),
        model: model.into(),
        reservation_id: String::new(),
        request_sha256: outcome.request_sha256,
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        total_tokens: usage.total_tokens,
        cost_micros: 0,
        usage_known,
    })
}

async fn build_bundle(
    inspection: CandidateInspection,
    candidate_id: &str,
    verifier: Option<VerifierEvidence>,
) -> Result<SemanticReviewBundle, Box<dyn std::error::Error>> {
    let candidate_id = candidate_id.to_owned();
    tokio::task::spawn_blocking(move || {
        let lineage = inspection
            .integration
            .then_some(inspection.lineage.as_slice());
        build_review_bundle(&ReviewBundleRequest {
            candidate_id: &candidate_id,
            repository: Path::new(&inspection.repository),
            base_commit: &inspection.base_commit,
            commit_sha: &inspection.candidate.commit_sha,
            tree_sha: &inspection.candidate.tree_sha,
            action_spec_sha256: &inspection.action_spec_sha256,
            objective: &inspection.action_spec.objective,
            allowed_paths: &inspection.action_spec.allowed_paths,
            checks: &inspection.action_spec.checks,
            integration_lineage: lineage,
            verifier,
        })
    })
    .await
    .map_err(|error| format!("review bundle task failed: {error}"))?
    .map_err(Into::into)
}

fn failed_model_outcome(
    commit_sha: &str,
    tree_sha: &str,
    candidate_id: &str,
    result: ReceiptResult,
    evidence: EvidenceKind,
    message: &str,
    call: Option<&ModelCallResponse>,
) -> CompletedOutcome {
    CompletedOutcome {
        commit_sha: commit_sha.into(),
        tree_sha: tree_sha.into(),
        result,
        evidence,
        findings: vec![failure_finding(candidate_id, message)],
        mechanism: ReviewMechanism::Model,
        provider: call.map(|call| call.provider.clone()).unwrap_or_default(),
        model: call.map(|call| call.model.clone()).unwrap_or_default(),
        reservation_id: call
            .map(|call| call.reservation_id.clone())
            .unwrap_or_default(),
        request_sha256: call
            .map(|call| call.request_sha256.clone())
            .unwrap_or_default(),
        input_tokens: call.map(|call| call.input_tokens).unwrap_or_default(),
        output_tokens: call.map(|call| call.output_tokens).unwrap_or_default(),
        total_tokens: call.map(|call| call.total_tokens).unwrap_or_default(),
        cost_micros: call.map(|call| call.cost_micros).unwrap_or_default(),
        usage_known: call.map(|call| call.usage_known).unwrap_or(false),
    }
}

fn failure_finding(candidate_id: &str, message: &str) -> ReviewFinding {
    ReviewFinding {
        id: "semantic-review-unavailable".into(),
        severity: FindingSeverity::Blocking,
        category: FindingCategory::Other,
        points: FindingSeverity::Blocking.canonical_points(),
        rationale: bounded(message, 500),
        message: bounded(message, 500),
        evidence_refs: vec![candidate_id.to_owned()],
    }
}

fn fill_missing_provenance(outcome: &mut CompletedOutcome, selection: &ReviewSelection) {
    // A failed call has no response envelope, but the receipt still attests
    // which frozen route was attempted. Core requires that provenance even for
    // non-PASS evidence; leaving it empty would make the reviewer retry forever.
    if outcome.provider.is_empty() {
        outcome.provider = selection.provider.clone();
    }
    if outcome.model.is_empty() {
        outcome.model = selection.model.clone();
    }
}

fn bounded(value: &str, limit: usize) -> String {
    if value.len() <= limit {
        return value.to_owned();
    }
    let mut end = limit;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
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

    #[test]
    fn deterministic_approval_is_required_for_a_model_review_pass() {
        assert_eq!(
            combine_review_verdicts(ReviewVerdict::Approve, ReceiptResult::Pass),
            ReceiptResult::Pass
        );
        assert_eq!(
            combine_review_verdicts(ReviewVerdict::RequestChanges, ReceiptResult::Pass),
            ReceiptResult::ChangesRequested
        );
        assert_eq!(
            combine_review_verdicts(ReviewVerdict::Approve, ReceiptResult::ChangesRequested),
            ReceiptResult::ChangesRequested
        );
        assert_eq!(
            combine_review_verdicts(ReviewVerdict::Approve, ReceiptResult::NotTested),
            ReceiptResult::NotTested
        );
        assert_eq!(
            combine_review_verdicts(ReviewVerdict::Approve, ReceiptResult::Fail),
            ReceiptResult::Fail
        );
    }

    #[test]
    fn failed_model_outcomes_keep_the_frozen_provenance() {
        let mut outcome = CompletedOutcome {
            commit_sha: "commit".into(),
            tree_sha: "tree".into(),
            result: ReceiptResult::NotTested,
            evidence: EvidenceKind::Unknown,
            findings: Vec::new(),
            mechanism: ReviewMechanism::Model,
            provider: String::new(),
            model: String::new(),
            reservation_id: String::new(),
            request_sha256: String::new(),
            input_tokens: 0,
            output_tokens: 0,
            total_tokens: 0,
            cost_micros: 0,
            usage_known: false,
        };
        let selection = ReviewSelection {
            mechanism: SemanticReviewMechanism::Model,
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            max_output_tokens: 4096,
        };
        fill_missing_provenance(&mut outcome, &selection);
        assert_eq!(outcome.provider, "opencode-go");
        assert_eq!(outcome.model, "deepseek-v4.1-flash");
    }

    #[test]
    fn failure_findings_are_bounded_and_concrete() {
        let long = "x".repeat(2000);
        let finding = failure_finding("candidate", &long);
        assert_eq!(finding.evidence_refs, vec!["candidate"]);
        assert_eq!(finding.message.len(), 500);
        assert_eq!(finding.severity, FindingSeverity::Blocking);
    }
}
