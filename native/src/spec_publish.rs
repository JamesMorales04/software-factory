//! Deterministic projection of a frozen specification to GitHub issues.
//!
//! The frozen specification and WorkGraph in Core remain authoritative. Issue
//! bodies carry deterministic markers so publication is idempotent and
//! recoverable. Issue edits or comments are operator context; they never
//! mutate the frozen record.

use crate::agentic::{FrozenSpec, ValidatedWorkGraph};
use crate::db::{AgenticSpecIssueRecord, AgenticSpecRecord, Database, Error};
use crate::github::{GitHubClient, GitHubError, NewGitHubIssue};
use crate::github_sync::GitHubCredential;

pub const EPIC_UNIT_ID: &str = "epic";
pub const SPEC_LABEL: &str = "factory-spec";

#[derive(Debug, thiserror::Error)]
pub enum SpecPublishError {
    #[error("database error: {0}")]
    Database(#[from] Error),
    #[error("GitHub upstream error: {0}")]
    GitHub(#[from] GitHubError),
    #[error("invalid spec publication: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecIssueTarget {
    pub unit_id: String,
    pub marker: String,
    pub title: String,
    pub body: String,
}

fn marker(spec_id: &str, unit_id: &str) -> String {
    format!("<!-- factory-spec:{spec_id}:{unit_id} -->")
}

fn bounded_title(text: &str) -> String {
    text.chars().take(200).collect()
}

/// Build the exact issue projection. IDs, ordering and bodies are deterministic
/// for a frozen spec revision.
pub fn build_issue_targets(
    objective: &str,
    spec_record_id: &str,
    spec: &FrozenSpec,
    graph: &ValidatedWorkGraph,
) -> Vec<SpecIssueTarget> {
    let mut targets = Vec::with_capacity(graph.units.len() + 1);
    let mut epic = String::new();
    epic.push_str(&marker(spec_record_id, EPIC_UNIT_ID));
    epic.push('\n');
    epic.push_str(&format!(
        "# {} (revision {})\n\n",
        objective.trim(),
        spec.revision
    ));
    epic.push_str(&format!("{}\n\n", spec.summary.trim()));
    epic.push_str(&format!("- Spec SHA-256: `{}`\n", spec.spec_sha256));
    epic.push_str(&format!("- WorkGraph SHA-256: `{}`\n", graph.graph_sha256));
    epic.push_str(&format!(
        "- Graph order: {}\n\n",
        graph.topological_order.join(" → ")
    ));
    epic.push_str("## Work units\n\n");
    for unit in &graph.units {
        epic.push_str(&format!(
            "- `{}` — {} (depends on: {})\n",
            unit.id,
            unit.title.trim(),
            if unit.depends_on.is_empty() {
                "none".to_string()
            } else {
                unit.depends_on.join(", ")
            }
        ));
    }
    epic.push_str("\n## Requirement traceability\n\n");
    for requirement in &spec.requirements {
        epic.push_str(&format!(
            "- `{}` {} — {}\n",
            requirement.id,
            requirement.statement.trim(),
            requirement
                .assertions
                .iter()
                .map(|assertion| format!("`{}` → `{}`", assertion.id, assertion.check_id))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !spec.assumptions.is_empty() {
        epic.push_str("\n## Assumptions\n\n");
        for assumption in &spec.assumptions {
            epic.push_str(&format!("- {}\n", assumption.trim()));
        }
    }
    if !spec.risks.is_empty() {
        epic.push_str("\n## Risks\n\n");
        for risk in &spec.risks {
            epic.push_str(&format!("- {}\n", risk.trim()));
        }
    }
    epic.push_str(
        "\n---\nCore is authoritative. Edited issue content is operator context and cannot mutate the frozen specification.\n",
    );
    targets.push(SpecIssueTarget {
        unit_id: EPIC_UNIT_ID.into(),
        marker: marker(spec_record_id, EPIC_UNIT_ID),
        title: bounded_title(&format!(
            "[Factory spec] {objective} (rev {})",
            spec.revision
        )),
        body: epic,
    });
    for unit in &graph.units {
        let mut body = String::new();
        body.push_str(&marker(spec_record_id, &unit.id));
        body.push('\n');
        body.push_str(&format!("# {}\n\n", unit.title.trim()));
        body.push_str(&format!("{}\n\n", unit.objective.trim()));
        body.push_str(&format!(
            "- Spec: `{spec_record_id}` revision {}\n",
            spec.revision
        ));
        body.push_str(&format!("- Spec SHA-256: `{}`\n", spec.spec_sha256));
        body.push_str(&format!("- Work unit: `{}`\n", unit.id));
        body.push_str(&format!(
            "- Depends on: {}\n",
            if unit.depends_on.is_empty() {
                "none".to_string()
            } else {
                unit.depends_on.join(", ")
            }
        ));
        body.push_str("- Paths:\n");
        for path in &unit.paths {
            body.push_str(&format!("  - `{path}`\n"));
        }
        body.push_str("\n## Acceptance\n\n");
        for acceptance in &unit.acceptance {
            body.push_str(&format!("- {}\n", acceptance.trim()));
        }
        body.push_str(
            "\n---\nCore is authoritative. This issue is a projection; it cannot widen the frozen scope.\n",
        );
        targets.push(SpecIssueTarget {
            unit_id: unit.id.clone(),
            marker: marker(spec_record_id, &unit.id),
            title: bounded_title(&format!("[Factory spec] {}", unit.title.trim())),
            body,
        });
    }
    targets
}

/// Parse a frozen record's exact spec and graph. A missing or mismatched value
/// fails closed instead of publishing a partial projection.
pub fn parse_frozen(
    record: &AgenticSpecRecord,
) -> Result<(FrozenSpec, ValidatedWorkGraph), SpecPublishError> {
    if record.state != "FROZEN" {
        return Err(SpecPublishError::Invalid(
            "only a frozen specification can be published".into(),
        ));
    }
    let frozen_json = record
        .frozen_json
        .as_deref()
        .ok_or_else(|| SpecPublishError::Invalid("frozen specification is missing".into()))?;
    let graph_json = record
        .graph_json
        .as_deref()
        .ok_or_else(|| SpecPublishError::Invalid("frozen work graph is missing".into()))?;
    let spec: FrozenSpec = serde_json::from_str(frozen_json)
        .map_err(|_| SpecPublishError::Invalid("frozen specification is not decodable".into()))?;
    let graph: ValidatedWorkGraph = serde_json::from_str(graph_json)
        .map_err(|_| SpecPublishError::Invalid("frozen work graph is not decodable".into()))?;
    if Some(&spec.spec_sha256) != record.spec_sha256.as_ref()
        || Some(&graph.graph_sha256) != record.graph_sha256.as_ref()
    {
        return Err(SpecPublishError::Invalid(
            "frozen identity does not match the stored record".into(),
        ));
    }
    Ok((spec, graph))
}

/// Publish or update the exact issue projection. Existing refs are updated;
/// otherwise a bounded marker scan recovers a create whose local write failed.
pub async fn publish_spec(
    db: &Database,
    github: &GitHubClient,
    credential: &GitHubCredential,
    record: &AgenticSpecRecord,
    objective: &str,
    owner: &str,
    repo: &str,
) -> Result<Vec<AgenticSpecIssueRecord>, SpecPublishError> {
    let (spec, graph) = parse_frozen(record)?;
    let targets = build_issue_targets(objective, &record.id, &spec, &graph);
    let labels = [SPEC_LABEL.to_string()];
    let mut published = Vec::with_capacity(targets.len());
    for target in targets {
        let existing = db
            .agentic_spec_issue(&record.id, &target.unit_id)
            .await
            .ok();
        let issue = match existing.as_ref().and_then(|issue| issue.external_number) {
            Some(number) => {
                github
                    .update_issue(
                        credential.token(),
                        owner,
                        repo,
                        u64::try_from(number).map_err(|_| {
                            SpecPublishError::Invalid("issue number is invalid".into())
                        })?,
                        NewGitHubIssue {
                            title: &target.title,
                            body: &target.body,
                            labels: &labels,
                        },
                    )
                    .await?
            }
            None => {
                let recovered = github
                    .find_issue_by_marker(credential.token(), owner, repo, &target.marker)
                    .await?;
                match recovered {
                    Some(issue) => {
                        github
                            .update_issue(
                                credential.token(),
                                owner,
                                repo,
                                issue.number,
                                NewGitHubIssue {
                                    title: &target.title,
                                    body: &target.body,
                                    labels: &labels,
                                },
                            )
                            .await?
                    }
                    None => {
                        github
                            .create_issue(
                                credential.token(),
                                owner,
                                repo,
                                NewGitHubIssue {
                                    title: &target.title,
                                    body: &target.body,
                                    labels: &labels,
                                },
                            )
                            .await?
                    }
                }
            }
        };
        published.push(
            db.record_agentic_spec_issue(
                &record.id,
                &target.unit_id,
                &target.marker,
                i64::try_from(issue.number).ok(),
                Some(&issue.html_url),
                "PUBLISHED",
            )
            .await?,
        );
    }
    Ok(published)
}

/// Re-read the projected issues and report drift. Core never repairs drift
/// silently; the operator can republish the projection.
pub async fn refresh_publication(
    db: &Database,
    github: &GitHubClient,
    credential: &GitHubCredential,
    record: &AgenticSpecRecord,
    owner: &str,
    repo: &str,
) -> Result<bool, SpecPublishError> {
    let (spec, _) = parse_frozen(record)?;
    let issues = db.agentic_spec_issues(&record.id).await?;
    if issues.is_empty() {
        return Ok(false);
    }
    let mut in_sync = true;
    for issue in issues {
        let Some(number) = issue.external_number else {
            in_sync = false;
            continue;
        };
        let external = match github
            .get_issue(
                credential.token(),
                owner,
                repo,
                u64::try_from(number)
                    .map_err(|_| SpecPublishError::Invalid("issue number is invalid".into()))?,
            )
            .await
        {
            Ok(issue) => issue,
            Err(GitHubError::NotFound) => {
                in_sync = false;
                continue;
            }
            Err(error) => return Err(SpecPublishError::GitHub(error)),
        };
        if !external.body.contains(&issue.marker)
            || !external.body.contains(&spec.spec_sha256)
            || external.state != "open"
        {
            in_sync = false;
        }
    }
    Ok(in_sync)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agentic::{
        PlannedWorkUnit, SpecDraftModel, SpecRequirementDraft, WorkGraphModel, compile_spec,
        validate_work_graph,
    };

    fn graph() -> ValidatedWorkGraph {
        validate_work_graph(
            &WorkGraphModel {
                units: vec![PlannedWorkUnit {
                    id: "api".into(),
                    title: "API".into(),
                    objective: "Expose the validator".into(),
                    depends_on: vec![],
                    paths: vec!["src/api.rs".into()],
                    acceptance: vec!["invalid input returns an error".into()],
                }],
                assumptions: vec![],
                risks: vec![],
            },
            &["src".into()],
        )
        .unwrap()
    }

    fn spec() -> FrozenSpec {
        compile_spec(
            &SpecDraftModel {
                summary: "Bounded validator".into(),
                requirements: vec![SpecRequirementDraft {
                    statement: "Invalid input MUST be rejected.".into(),
                    work_unit_id: "api".into(),
                    acceptance: vec!["invalid input returns an error".into()],
                    negative: vec!["valid input is accepted".into()],
                }],
                assumptions: vec![],
                risks: vec![],
            },
            1,
        )
        .unwrap()
    }

    #[test]
    fn targets_are_deterministic_and_carry_traceability() {
        let spec = spec();
        let targets = build_issue_targets("Fix validation", "spec-1", &spec, &graph());
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].unit_id, EPIC_UNIT_ID);
        assert!(targets[0].body.contains(&spec.spec_sha256));
        assert!(targets[0].body.contains("CHK-001-ACC-01"));
        assert!(targets[1].body.contains("<!-- factory-spec:spec-1:api -->"));
        assert!(targets[1].body.contains("invalid input returns an error"));
        let again = build_issue_targets("Fix validation", "spec-1", &spec, &graph());
        assert_eq!(targets, again);
    }

    fn record() -> AgenticSpecRecord {
        let spec = spec();
        let graph = graph();
        AgenticSpecRecord {
            id: "spec-1".into(),
            request_id: "request-1".into(),
            revision: 1,
            state: "FROZEN".into(),
            draft_json: "{}".into(),
            frozen_json: Some(serde_json::to_string(&spec).unwrap()),
            spec_sha256: Some(spec.spec_sha256.clone()),
            graph_json: Some(serde_json::to_string(&graph).unwrap()),
            graph_sha256: Some(graph.graph_sha256.clone()),
            provider: "test".into(),
            model: "test".into(),
            schema_sha256: "0".repeat(64),
            request_sha256: "1".repeat(64),
            input_tokens: 0,
            output_tokens: 0,
            total_tokens: 0,
            cost_micros: 0,
            usage_known: true,
            created_at: "2026-11-25T00:00:00Z".into(),
            frozen_at: Some("2026-11-25T00:00:00Z".into()),
        }
    }

    #[tokio::test]
    async fn publish_recovers_existing_markers_without_creating_duplicate_issues() {
        use crate::telemetry::SecretValue;
        use axum::{
            Router,
            extract::State,
            http::{HeaderMap, StatusCode},
            response::{IntoResponse, Response},
            routing::{get, patch},
        };
        use std::sync::{Arc, Mutex};

        const TOKEN: &str = "ghp_spec_publish_token_123456";

        #[derive(Clone)]
        struct Fake {
            creates: Arc<Mutex<u32>>,
            updates: Arc<Mutex<Vec<u64>>>,
            headers_seen: Arc<Mutex<Vec<HeaderMap>>>,
        }

        fn issue_payload(number: u64, body: &str) -> serde_json::Value {
            serde_json::json!({
                "id": 10_000 + number,
                "number": number,
                "title": "Recovered",
                "body": body,
                "state": "open",
                "labels": [{"name": SPEC_LABEL, "color": "00ff00"}],
                "user": {"id": 7, "login": "octo"},
                "author_association": "MEMBER",
                "html_url": format!("https://github.com/acme/widgets/issues/{number}"),
                "comments": 0,
                "created_at": "2026-11-25T00:00:00Z",
                "updated_at": "2026-11-25T00:00:00Z",
                "closed_at": null
            })
        }

        async fn list(State(fake): State<Fake>, headers: HeaderMap) -> Response {
            fake.headers_seen.lock().unwrap().push(headers);
            axum::Json(vec![
                issue_payload(7, &marker("spec-1", EPIC_UNIT_ID)),
                issue_payload(8, &marker("spec-1", "api")),
            ])
            .into_response()
        }

        async fn create(State(fake): State<Fake>, headers: HeaderMap) -> Response {
            fake.headers_seen.lock().unwrap().push(headers);
            *fake.creates.lock().unwrap() += 1;
            (StatusCode::CREATED, axum::Json(issue_payload(9, "created"))).into_response()
        }

        async fn update(
            State(fake): State<Fake>,
            axum::extract::Path((_owner, _repo, number)): axum::extract::Path<(
                String,
                String,
                u64,
            )>,
            headers: HeaderMap,
            axum::Json(body): axum::Json<serde_json::Value>,
        ) -> Response {
            fake.headers_seen.lock().unwrap().push(headers);
            fake.updates.lock().unwrap().push(number);
            let mut payload = issue_payload(number, body["body"].as_str().unwrap_or(""));
            payload["title"] = body["title"].clone();
            axum::Json(payload).into_response()
        }

        let fake = Fake {
            creates: Arc::new(Mutex::new(0)),
            updates: Arc::new(Mutex::new(Vec::new())),
            headers_seen: Arc::new(Mutex::new(Vec::new())),
        };
        let app = Router::new()
            .route("/repos/{owner}/{repo}/issues", get(list).post(create))
            .route("/repos/{owner}/{repo}/issues/{number}", patch(update))
            .with_state(fake.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let path = std::env::temp_dir().join(format!(
            "factory-spec-publish-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        let record = record();
        let base = "b".repeat(40);
        let now = chrono::Utc::now().to_rfc3339();
        for sql in [
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES ('project','/fixture',?1,?2,'fixture')",
            "INSERT INTO execution_profiles(id,current_revision,content_hash,created_at,updated_at)
             VALUES ('profile-1',1,'profile-hash',?1,?1)",
            "INSERT INTO execution_profile_revisions
             (revision_id,profile_id,revision,content_json,content_hash,actor,created_at)
             VALUES ('revision-1','profile-1',1,'{}','profile-hash','owner',?1)",
            "INSERT INTO standing_delegations
             (id,principal_id,audit_id,project_id,revision,content_hash,content_json,revoked_at,created_at)
             VALUES ('delegation-1','owner','audit-1','project',1,'delegation-hash','{}',NULL,?1)",
            "INSERT INTO actions
             (id,project_id,objective,provider,model,risk,status,objective_sha256,created_at)
             VALUES ('action-1','project','Deliver','test','model','R0','RUNNING','objective-hash',?1)",
            "INSERT INTO lead_requests
             (id,project_id,action_id,delegation_id,objective,request_hash,project_config_hash,
              state,failure_reason,created_at,updated_at)
             VALUES ('lead-1','project','action-1','delegation-1','Deliver',
                     'request-hash','config-hash','RUNNING',NULL,?1,?1)",
            "INSERT INTO intake_requests
             (id,project_id,objective,mode,profile_id,profile_revision_id,profile_revision,
              profile_hash,profile_name,action_id,delegation_id,lead_request_id,campaign_id,
              submission_json,submission_hash,idempotency_key,created_at,updated_at)
             VALUES ('request-1','project','Deliver','AUTONOMOUS','profile-1','revision-1',1,
                     'profile-hash','Fixture','action-1','delegation-1','lead-1',NULL,
                     '{}','submission-hash','spec-publish-key',?1,?1)",
        ] {
            let mut query = sqlx::query::query(sql).bind(&now);
            if sql.starts_with("INSERT INTO projects") {
                query = sqlx::query::query(sql).bind(&base).bind(&now);
            }
            query.execute(db.test_pool()).await.unwrap();
        }
        sqlx::query::query(
            "INSERT INTO agentic_specs
             (id,request_id,revision,state,draft_json,frozen_json,spec_sha256,graph_json,
              graph_sha256,provider,model,schema_sha256,request_sha256,input_tokens,
              output_tokens,total_tokens,cost_micros,usage_known,created_at,frozen_at)
             VALUES ('spec-1','request-1',1,'FROZEN',?1,?2,?3,?4,?5,'test','model',?6,?7,
                     0,0,0,0,1,?8,?8)",
        )
        .bind(&record.draft_json)
        .bind(&record.frozen_json)
        .bind(&record.spec_sha256)
        .bind(&record.graph_json)
        .bind(&record.graph_sha256)
        .bind(&record.schema_sha256)
        .bind(&record.request_sha256)
        .bind(&now)
        .execute(db.test_pool())
        .await
        .unwrap();
        let client = GitHubClient::with_base_url(&url, true).unwrap();
        let credential = GitHubCredential::new(1, SecretValue::from_string(TOKEN.into())).unwrap();
        let published = publish_spec(
            &db,
            &client,
            &credential,
            &record,
            "Objective",
            "acme",
            "widgets",
        )
        .await
        .unwrap();
        assert_eq!(published.len(), 2);
        let numbers: Vec<u64> = published
            .iter()
            .filter_map(|issue| {
                issue
                    .external_number
                    .and_then(|number| number.try_into().ok())
            })
            .collect();
        assert_eq!(numbers, vec![7, 8]);
        assert_eq!(
            *fake.creates.lock().unwrap(),
            0,
            "recovering an existing marker must not create a duplicate issue"
        );
        assert_eq!(*fake.updates.lock().unwrap(), vec![7, 8]);
        let stored = db.agentic_spec_issues("spec-1").await.unwrap();
        assert_eq!(stored.len(), 2);
        assert!(stored.iter().all(|issue| issue.state == "PUBLISHED"));
        let headers_seen = fake.headers_seen.lock().unwrap().clone();
        assert!(!headers_seen.is_empty());
        for headers in &headers_seen {
            assert_eq!(
                headers.get_all("user-agent").iter().count(),
                1,
                "exactly one user-agent per request"
            );
        }

        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
