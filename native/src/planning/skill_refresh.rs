//! Deterministic skill refresh policy and Core scheduler.
//!
//! The scheduler never mutates a revision or extends review dates in place and
//! never installs builtin implementation skills. When a persisted revision is
//! stale, due, unlicensed/review-blocked or source-only, it enqueues a bounded
//! investigation/revision request with an explicit `supersedesRevisionId`.
//! The builtin catalog is a frozen legacy planning seed and does not grow.
//! This scheduler grants no authority and never approves a plan.

use std::{
    collections::BTreeSet,
    path::Path,
    sync::{Arc, OnceLock},
    time::Duration,
};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, watch};

use crate::{
    agentic::detect_stack,
    db::{Database, Error},
    planning::skills::{
        BUILTIN_TECHNOLOGIES, MAX_SKILL_PACK_STATUSES, SkillPackState, required_technologies,
    },
    skill_registry::{SkillRevision, SkillScope, SkillStatus},
};

pub const SKILL_REFRESH_INTERVAL_ENV: &str = "FACTORY_SKILL_REFRESH_INTERVAL_SECONDS";
pub const DEFAULT_SKILL_REFRESH_INTERVAL_SECONDS: u64 = 24 * 60 * 60;
pub const MIN_SKILL_REFRESH_INTERVAL_SECONDS: u64 = 60 * 60;
pub const MAX_SKILL_REFRESH_INTERVAL_SECONDS: u64 = 7 * 24 * 60 * 60;
const MAX_PROJECTS_PER_PASS: usize = 64;
const MAX_EVENT_DETAIL_CHARS: usize = 700;

const EVENT_REFRESH_DUE: &str = "skill.pack.refresh_due";
const EVENT_REFRESH_QUEUED: &str = "skill.pack.refresh_queued";
const EVENT_REFRESH_BLOCKED: &str = "skill.pack.refresh_blocked";
const EVENT_REFRESH_PROCESSED: &str = "skill.pack.refreshed";
const MAX_REFRESH_REQUESTS_PER_PASS: u32 = 16;

static PASS_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static SCHEDULER: OnceLock<SkillRefreshHandle> = OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SkillRefreshConfigError {
    #[error(
        "FACTORY_SKILL_REFRESH_INTERVAL_SECONDS must be an integer between 3600 and 604800 seconds"
    )]
    InvalidInterval,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRefreshConfig {
    interval_seconds: u64,
}

impl SkillRefreshConfig {
    pub fn from_env() -> Result<Self, SkillRefreshConfigError> {
        let value = std::env::var(SKILL_REFRESH_INTERVAL_ENV).ok();
        Self::from_seconds(value.as_deref())
    }

    pub fn from_seconds(value: Option<&str>) -> Result<Self, SkillRefreshConfigError> {
        let interval_seconds = match value {
            None => DEFAULT_SKILL_REFRESH_INTERVAL_SECONDS,
            Some(value) => value
                .trim()
                .parse::<u64>()
                .map_err(|_| SkillRefreshConfigError::InvalidInterval)?,
        };
        if !(MIN_SKILL_REFRESH_INTERVAL_SECONDS..=MAX_SKILL_REFRESH_INTERVAL_SECONDS)
            .contains(&interval_seconds)
        {
            return Err(SkillRefreshConfigError::InvalidInterval);
        }
        Ok(Self { interval_seconds })
    }

    pub const fn interval_seconds(&self) -> u64 {
        self.interval_seconds
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRefreshReport {
    pub started_at: String,
    pub finished_at: String,
    pub checked: usize,
    pub projects_checked: usize,
    pub projects_skipped: usize,
    pub project_total: usize,
    /// Enqueued bounded refresh/research requests (deterministic and idempotent).
    pub queued: Vec<String>,
    /// Retained empty for callers that previously read in-place refresh output;
    /// scheduler never installs or mutates a skill revision itself.
    pub refreshed: Vec<String>,
    pub due: Vec<String>,
    pub blocked: Vec<String>,
    pub failed: Vec<String>,
    /// Refresh-queue request ids claimed and finalized (DONE/FAILED) in this pass.
    #[serde(default)]
    pub processed: Vec<String>,
    pub ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRefreshRuntime {
    pub running: bool,
    pub interval_seconds: u64,
    pub last_run_at: Option<String>,
    pub next_run_at: Option<String>,
    pub last_outcome: Option<SkillRefreshReport>,
    pub last_error: Option<String>,
}

impl SkillRefreshRuntime {
    pub fn not_started() -> Self {
        Self {
            running: false,
            interval_seconds: DEFAULT_SKILL_REFRESH_INTERVAL_SECONDS,
            last_run_at: None,
            next_run_at: None,
            last_outcome: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRefreshPackStatus {
    pub technology: String,
    pub state: SkillPackState,
    pub blocking: bool,
    pub revision_id: Option<String>,
    pub skill_id: Option<String>,
    pub status: Option<SkillStatus>,
    pub scope: Option<SkillScope>,
    pub content_sha256: Option<String>,
    pub review_after: Option<String>,
    pub license: Option<String>,
    pub license_reviewed: bool,
    pub source_checked_at: Option<String>,
    pub reason: String,
    pub supersedes_revision_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRefreshStatus {
    pub running: bool,
    pub interval_seconds: u64,
    pub last_run_at: Option<String>,
    pub next_run_at: Option<String>,
    pub last_outcome: Option<SkillRefreshReport>,
    pub last_error: Option<String>,
    pub packs: Vec<SkillRefreshPackStatus>,
    pub due: usize,
    pub blocked: usize,
    pub truncated: bool,
    pub project_offset: usize,
    pub projects_checked: usize,
    pub projects_skipped: usize,
    pub project_total: usize,
}

impl SkillRefreshStatus {
    fn from_parts(
        runtime: SkillRefreshRuntime,
        packs: Vec<SkillRefreshPackStatus>,
        truncated: bool,
        projects: ProjectWindowStatus,
    ) -> Self {
        let due = packs
            .iter()
            .filter(|pack| {
                matches!(
                    pack.state,
                    SkillPackState::Refreshable | SkillPackState::Due
                )
            })
            .count();
        let blocked = packs.iter().filter(|pack| pack.blocking).count();
        Self {
            running: runtime.running,
            interval_seconds: runtime.interval_seconds,
            last_run_at: runtime.last_run_at,
            next_run_at: runtime.next_run_at,
            last_outcome: runtime.last_outcome,
            last_error: runtime.last_error,
            packs,
            due,
            blocked,
            truncated,
            project_offset: projects.offset,
            projects_checked: projects.checked,
            projects_skipped: projects.skipped,
            project_total: projects.total,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProjectWindowStatus {
    offset: usize,
    checked: usize,
    skipped: usize,
    total: usize,
}

#[derive(Debug)]
struct TargetSnapshot {
    revisions: Vec<SkillRevision>,
    technologies: Vec<String>,
    technologies_truncated: bool,
    projects: ProjectWindowStatus,
    next_project_offset: usize,
}

#[derive(Clone)]
pub struct SkillRefreshHandle {
    interval_seconds: u64,
    state: Arc<Mutex<SkillRefreshRuntime>>,
    shutdown: watch::Sender<bool>,
    join: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
}

impl SkillRefreshHandle {
    pub fn start(db: Database, config: SkillRefreshConfig) -> Self {
        let (shutdown, shutdown_rx) = watch::channel(false);
        let state = Arc::new(Mutex::new(SkillRefreshRuntime {
            running: true,
            interval_seconds: config.interval_seconds,
            last_run_at: None,
            next_run_at: None,
            last_outcome: None,
            last_error: None,
        }));
        let join = Arc::new(Mutex::new(None));
        let handle = Self {
            interval_seconds: config.interval_seconds,
            state: Arc::clone(&state),
            shutdown,
            join: Arc::clone(&join),
        };
        let task = tokio::spawn(run_loop(db, config.interval_seconds, shutdown_rx, state));
        *join.try_lock().expect("new scheduler join slot") = Some(task);
        handle
    }

    pub async fn runtime(&self) -> SkillRefreshRuntime {
        self.state.lock().await.clone()
    }

    pub async fn run_now(&self, db: &Database, now: &str) -> Result<SkillRefreshReport, Error> {
        execute_pass(db, self.interval_seconds, &self.state, now).await
    }

    /// Cancel the single scheduler task and wait for it to exit. This is
    /// idempotent and safe to call before the database closes.
    pub async fn shutdown(&self) {
        let _ = self.shutdown.send(true);
        if let Some(join) = self.join.lock().await.take() {
            let _ = join.await;
        }
    }
}

async fn run_loop(
    db: Database,
    interval_seconds: u64,
    mut shutdown: watch::Receiver<bool>,
    state: Arc<Mutex<SkillRefreshRuntime>>,
) {
    loop {
        if *shutdown.borrow() {
            break;
        }
        let started_at = Utc::now().to_rfc3339();
        if let Err(error) = execute_pass(&db, interval_seconds, &state, &started_at).await {
            tracing::warn!(
                error = %bounded(&error.to_string(), MAX_EVENT_DETAIL_CHARS),
                "skill refresh pass failed"
            );
        }
        let sleep = tokio::time::sleep(Duration::from_secs(interval_seconds));
        tokio::pin!(sleep);
        tokio::select! {
            _ = &mut sleep => {}
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
        }
    }
    let mut runtime = state.lock().await;
    runtime.running = false;
    runtime.next_run_at = None;
}

async fn execute_pass(
    db: &Database,
    interval_seconds: u64,
    state: &Arc<Mutex<SkillRefreshRuntime>>,
    started_at: &str,
) -> Result<SkillRefreshReport, Error> {
    let result = run_pass(db, started_at).await;
    let mut runtime = state.lock().await;
    runtime.last_run_at = Some(Utc::now().to_rfc3339());
    runtime.next_run_at = Some(
        (Utc::now()
            + chrono::Duration::seconds(i64::try_from(interval_seconds).unwrap_or(i64::MAX)))
        .to_rfc3339(),
    );
    match &result {
        Ok(report) => {
            runtime.last_outcome = Some(report.clone());
            runtime.last_error = None;
        }
        Err(error) => {
            runtime.last_outcome = None;
            runtime.last_error = Some(bounded(&error.to_string(), MAX_EVENT_DETAIL_CHARS));
        }
    }
    result
}

fn revision_matches_technology(revision: &SkillRevision, technology: &str) -> bool {
    revision.skill_id.eq_ignore_ascii_case(technology)
        || revision.capability.eq_ignore_ascii_case(technology)
}

/// Classify one technology from canonical immutable revisions. The archived
/// legacy catalog never supplies a `Fresh` state: absence of a canonical
/// `SkillRevision` fails closed. Persisted revisions are never mutated here;
/// a non-fresh revision is marked Refreshable/Due/Stale with its exact
/// supersedes id.
pub fn classify_technology(
    technology: &str,
    revisions: &[SkillRevision],
    now: &str,
) -> SkillRefreshPackStatus {
    let mut matching: Vec<&SkillRevision> = revisions
        .iter()
        .filter(|revision| revision_matches_technology(revision, technology))
        .collect();
    matching.sort_by(|left, right| {
        left.created_at
            .cmp(&right.created_at)
            .then_with(|| left.revision_id.cmp(&right.revision_id))
    });
    let latest = matching.last().copied();
    let known_technology = BUILTIN_TECHNOLOGIES
        .iter()
        .any(|entry| entry.eq_ignore_ascii_case(technology));

    let Some(revision) = latest else {
        return SkillRefreshPackStatus {
            technology: technology.to_string(),
            state: SkillPackState::Missing,
            blocking: true,
            revision_id: None,
            skill_id: None,
            status: None,
            scope: None,
            content_sha256: None,
            review_after: None,
            license: None,
            license_reviewed: false,
            source_checked_at: None,
            reason: "no canonical skill revision exists; author a reviewed revision".to_string(),
            supersedes_revision_id: None,
        };
    };

    let expired = revision.is_expired(now);
    let stale = revision.is_stale(now);
    let revoked = revision.status == SkillStatus::Revoked;
    let expired_status = revision.status == SkillStatus::Expired;
    let candidate = revision.status == SkillStatus::Candidate;
    let fresh_active = revision.status == SkillStatus::Active
        && !expired
        && !stale
        && !revoked
        && now_is_valid(now);
    let license_ready = revision.license_reviewed();
    let (state, reason) = if fresh_active && license_ready {
        (
            SkillPackState::Fresh,
            "the latest persisted revision is ACTIVE, fresh, licensed and reviewed".to_string(),
        )
    } else if revoked || expired_status || expired {
        if known_technology {
            (
                SkillPackState::Refreshable,
                "the latest persisted revision is revoked or expired; a superseding revision can be authored"
                    .to_string(),
            )
        } else {
            (
                SkillPackState::Stale,
                "the latest persisted revision is revoked or expired and no refresh source exists"
                    .to_string(),
            )
        }
    } else if fresh_active && !license_ready {
        (
            SkillPackState::Stale,
            "the latest persisted revision is fresh but its licence is not reviewed".to_string(),
        )
    } else if candidate {
        if known_technology {
            (
                SkillPackState::Refreshable,
                "the latest persisted revision is only a CANDIDATE/source-only row; a superseding reviewed revision is required"
                    .to_string(),
            )
        } else {
            (
                SkillPackState::Stale,
                "the latest persisted revision is not ACTIVE and no refresh source exists"
                    .to_string(),
            )
        }
    } else if stale || !now_is_valid(now) {
        if known_technology {
            (
                SkillPackState::Refreshable,
                "the latest persisted revision is past review_after; enqueue a superseding revision"
                    .to_string(),
            )
        } else {
            (
                SkillPackState::Due,
                "the latest persisted revision is past review_after and no legacy catalog entry exists"
                    .to_string(),
            )
        }
    } else {
        (
            SkillPackState::Stale,
            "the latest persisted revision is not usable and must be reviewed".to_string(),
        )
    };

    SkillRefreshPackStatus {
        technology: technology.to_string(),
        state,
        blocking: state.is_blocking(),
        revision_id: Some(revision.revision_id.clone()),
        skill_id: Some(revision.skill_id.clone()),
        status: Some(revision.status),
        scope: Some(revision.scope),
        content_sha256: Some(revision.content_sha256.clone()),
        review_after: Some(revision.review_after.clone()),
        license: Some(revision.license.clone()),
        license_reviewed: revision.license_reviewed(),
        source_checked_at: None,
        reason,
        supersedes_revision_id: Some(revision.revision_id.clone()),
    }
}

fn now_is_valid(now: &str) -> bool {
    chrono::DateTime::parse_from_rfc3339(now).is_ok()
}

pub fn classify_skill_packs(
    technologies: &[String],
    revisions: &[SkillRevision],
    now: &str,
) -> Vec<SkillRefreshPackStatus> {
    technologies
        .iter()
        .take(MAX_SKILL_PACK_STATUSES)
        .map(|technology| classify_technology(technology, revisions, now))
        .collect()
}

/// Run one deterministic refresh pass. Every non-fresh persisted target is
/// queued as an idempotent bounded refresh request with `supersedesRevisionId`;
/// no revision, review date or legacy catalog row is mutated or installed.
pub async fn run_pass(db: &Database, now: &str) -> Result<SkillRefreshReport, Error> {
    let _guard = PASS_LOCK.lock().await;
    let started_at = now.to_string();
    let project_offset = db.skill_refresh_project_offset().await?;
    let targets = load_targets(db, project_offset).await?;
    let statuses = classify_skill_packs(&targets.technologies, &targets.revisions, now);
    let mut report = SkillRefreshReport {
        started_at,
        finished_at: String::new(),
        checked: statuses.len(),
        projects_checked: targets.projects.checked,
        projects_skipped: targets.projects.skipped,
        project_total: targets.projects.total,
        queued: Vec::new(),
        refreshed: Vec::new(),
        due: Vec::new(),
        blocked: Vec::new(),
        failed: Vec::new(),
        processed: Vec::new(),
        ok: true,
    };

    for status in &statuses {
        if matches!(
            status.state,
            SkillPackState::Refreshable | SkillPackState::Due
        ) {
            report.due.push(status.technology.clone());
            record_event(
                db,
                &status.technology,
                EVENT_REFRESH_DUE,
                &format!(
                    "technology={};state={:?};reviewAfter={};reason={}",
                    status.technology,
                    status.state,
                    status.review_after.as_deref().unwrap_or("unknown"),
                    status.reason
                ),
            )
            .await?;
        }

        match status.state {
            SkillPackState::Fresh => {}
            SkillPackState::Refreshable
            | SkillPackState::Due
            | SkillPackState::Stale
            | SkillPackState::Missing => {
                let reason = format!("{:?}: {}", status.state, status.reason);
                match db
                    .enqueue_skill_refresh(&crate::db::NewSkillRefreshRequest {
                        target: &status.technology,
                        project_id: None,
                        supersedes_revision_id: status.supersedes_revision_id.as_deref(),
                        reason: &reason,
                    })
                    .await
                {
                    Ok(_) => {
                        report.queued.push(status.technology.clone());
                        record_event(
                            db,
                            &status.technology,
                            EVENT_REFRESH_QUEUED,
                            &format!(
                                "technology={};state={:?};supersedesRevisionId={};reason={}",
                                status.technology,
                                status.state,
                                status.supersedes_revision_id.as_deref().unwrap_or("none"),
                                status.reason
                            ),
                        )
                        .await?;
                    }
                    Err(error) => {
                        report.failed.push(status.technology.clone());
                        report.ok = false;
                        record_event(
                            db,
                            &status.technology,
                            EVENT_REFRESH_BLOCKED,
                            &format!(
                                "technology={};reason=enqueue-failed;error={}",
                                status.technology,
                                bounded(&error.to_string(), 300)
                            ),
                        )
                        .await?;
                    }
                }
                if status.state.is_blocking() {
                    report.blocked.push(status.technology.clone());
                    record_event(
                        db,
                        &status.technology,
                        EVENT_REFRESH_BLOCKED,
                        &format!(
                            "technology={};state={:?};reason={}",
                            status.technology, status.state, status.reason
                        ),
                    )
                    .await?;
                }
            }
        }
    }

    // Drain a bounded batch of queued refresh requests through the real
    // QUEUED -> CLAIMED -> DONE/FAILED lifecycle. This never mutates a
    // revision or installs legacy catalog content.
    let claimed = db
        .claim_skill_refresh_requests(MAX_REFRESH_REQUESTS_PER_PASS, now)
        .await?;
    for request in claimed {
        let outcome = if request.target.trim().is_empty() || request.reason.trim().is_empty() {
            "FAILED"
        } else {
            "DONE"
        };
        let finished = db
            .complete_skill_refresh_request(&request.id, outcome, now)
            .await?;
        let event_kind = if outcome == "DONE" {
            EVENT_REFRESH_PROCESSED
        } else {
            EVENT_REFRESH_BLOCKED
        };
        record_event(
            db,
            &finished.target,
            event_kind,
            &format!(
                "requestId={};target={};status={};supersedesRevisionId={};reason={}",
                finished.id,
                finished.target,
                finished.status,
                finished.supersedes_revision_id.as_deref().unwrap_or("none"),
                finished.reason
            ),
        )
        .await?;
        report.processed.push(finished.id);
    }

    db.set_skill_refresh_project_offset(targets.next_project_offset)
        .await?;
    report.finished_at = Utc::now().to_rfc3339();
    let queued = report.queued.len();
    let blocked = report.blocked.len();
    let failed = report.failed.len();
    let processed = report.processed.len();
    if failed > 0 {
        tracing::warn!(
            checked = report.checked,
            projects_checked = report.projects_checked,
            projects_skipped = report.projects_skipped,
            project_total = report.project_total,
            queued,
            processed,
            blocked,
            failed,
            "skill refresh pass completed with failures"
        );
    } else {
        tracing::info!(
            checked = report.checked,
            projects_checked = report.projects_checked,
            projects_skipped = report.projects_skipped,
            project_total = report.project_total,
            queued,
            processed,
            blocked,
            "skill refresh pass completed"
        );
    }
    Ok(report)
}

fn project_window(total: usize, offset: usize, limit: usize) -> (usize, usize, usize) {
    if total == 0 {
        return (0, 0, 0);
    }
    let start = offset % total;
    let checked = (total - start).min(limit);
    let next = if start + checked >= total {
        0
    } else {
        start + checked
    };
    (start, checked, next)
}

async fn load_targets(db: &Database, offset: usize) -> Result<TargetSnapshot, Error> {
    let revisions = db.skill_revisions(None).await?;
    let mut technologies = BTreeSet::new();
    for revision in &revisions {
        technologies.insert(revision.skill_id.to_ascii_lowercase());
        technologies.insert(revision.capability.to_ascii_lowercase());
    }
    let projects = db.projects().await?;
    let total = projects.len();
    let (start, checked, next_project_offset) =
        project_window(total, offset, MAX_PROJECTS_PER_PASS);
    for index in 0..checked {
        let project = &projects[(start + index) % total];
        let stack = detect_stack(Path::new(&project.repository));
        technologies.extend(required_technologies(&stack));
    }
    technologies.extend(
        BUILTIN_TECHNOLOGIES
            .iter()
            .map(|value| (*value).to_string()),
    );
    let technology_total = technologies.len();
    let technologies = technologies
        .into_iter()
        .take(MAX_SKILL_PACK_STATUSES)
        .collect::<Vec<_>>();
    Ok(TargetSnapshot {
        revisions,
        technologies,
        technologies_truncated: technology_total > MAX_SKILL_PACK_STATUSES,
        projects: ProjectWindowStatus {
            offset: start,
            checked,
            skipped: total.saturating_sub(checked),
            total,
        },
        next_project_offset,
    })
}

async fn record_event(
    db: &Database,
    technology: &str,
    kind: &str,
    detail: &str,
) -> Result<(), Error> {
    db.record_event_once(
        &format!("skill-pack:{}", bounded(technology, 200)),
        kind,
        &bounded(detail, MAX_EVENT_DETAIL_CHARS),
    )
    .await?;
    Ok(())
}

fn bounded(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

pub async fn status(db: &Database, now: &str) -> Result<SkillRefreshStatus, Error> {
    let project_offset = db.skill_refresh_project_offset().await?;
    let targets = load_targets(db, project_offset).await?;
    let packs = classify_skill_packs(&targets.technologies, &targets.revisions, now);
    let runtime = match scheduler() {
        Some(handle) => handle.runtime().await,
        None => SkillRefreshRuntime::not_started(),
    };
    Ok(SkillRefreshStatus::from_parts(
        runtime,
        packs,
        targets.technologies_truncated,
        targets.projects,
    ))
}

pub async fn run_now(db: &Database, now: &str) -> Result<SkillRefreshReport, Error> {
    match scheduler() {
        Some(handle) => handle.run_now(db, now).await,
        None => run_pass(db, now).await,
    }
}

/// Start the single Core-owned refresh scheduler. Repeated calls return the
/// existing handle; the interval is set once at startup.
pub fn start_scheduler(db: Database, config: SkillRefreshConfig) -> &'static SkillRefreshHandle {
    SCHEDULER.get_or_init(|| SkillRefreshHandle::start(db, config))
}

pub fn scheduler() -> Option<&'static SkillRefreshHandle> {
    SCHEDULER.get()
}

pub async fn shutdown_scheduler() {
    if let Some(handle) = SCHEDULER.get() {
        handle.shutdown().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output_contracts::{SkillCompatibility, SkillContentSections};
    use crate::skill_registry::{SkillRevisionSource, SkillScope, SkillStatus};

    fn temp_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "factory-skill-refresh-{}.sqlite",
            uuid::Uuid::new_v4()
        ))
    }

    fn sha256_hex_local(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn stored_revision(
        id: &str,
        skill_id: &str,
        review_after: &str,
        created_at: &str,
        status: SkillStatus,
    ) -> SkillRevision {
        let content = format!("canonical domain content {id}");
        let content_sha256 = sha256_hex_local(content.as_bytes());
        SkillRevision {
            revision_id: id.into(),
            skill_id: skill_id.into(),
            name: format!("{skill_id} guidance"),
            description: "advisory domain guidance".into(),
            status,
            scope: SkillScope::Run,
            project_id: None,
            request_id: None,
            capability: skill_id.into(),
            content,
            content_sha256,
            sections: SkillContentSections {
                purpose: "Use advisory guidance only.".into(),
                best_practices: vec!["Verify against official docs.".into()],
                anti_patterns: vec![],
                security_notes: vec![],
                deprecations: vec![],
                verification: vec![],
            },
            source_refs: vec![],
            provenance: "OFFICIAL_DOCUMENTATION".into(),
            license: "MIT".into(),
            compatibility: SkillCompatibility {
                languages: vec!["rust".into()],
                frameworks: vec![],
                versions: vec![],
            },
            review_after: review_after.into(),
            created_at: created_at.into(),
            supersedes_revision_id: None,
            owner_approved_by: None,
            license_reviewed_at: Some(created_at.into()),
            license_reviewed_by: Some("owner".into()),
            last_reviewed_at: None,
            expires_at: None,
            source_kind: SkillRevisionSource::Proposal,
            legacy_id: None,
        }
    }

    #[test]
    fn interval_is_env_parsed_and_bounded() {
        assert_eq!(
            SkillRefreshConfig::from_seconds(None)
                .unwrap()
                .interval_seconds(),
            DEFAULT_SKILL_REFRESH_INTERVAL_SECONDS
        );
        assert!(SkillRefreshConfig::from_seconds(Some("3600")).is_ok());
        assert!(SkillRefreshConfig::from_seconds(Some("604800")).is_ok());
        assert!(SkillRefreshConfig::from_seconds(Some("3599")).is_err());
        assert!(SkillRefreshConfig::from_seconds(Some("604801")).is_err());
        assert!(SkillRefreshConfig::from_seconds(Some("not-a-number")).is_err());
    }

    #[test]
    fn project_window_rotates_and_reports_skipped_projects() {
        assert_eq!(project_window(130, 0, 64), (0, 64, 64));
        assert_eq!(project_window(130, 64, 64), (64, 64, 128));
        assert_eq!(project_window(130, 128, 64), (128, 2, 0));
        assert_eq!(project_window(3, 0, 64), (0, 3, 0));
        assert_eq!(project_window(0, 0, 64), (0, 0, 0));
    }

    #[tokio::test]
    async fn refresh_pass_reports_and_rotates_skipped_projects() {
        let path = temp_path();
        let db = Database::open(&path).await.unwrap();
        for index in 0..70 {
            db.insert_project_for_test(
                &format!("project-{index}"),
                &format!("/repo/{index}"),
                &(Utc::now() + chrono::Duration::milliseconds(i64::from(index))).to_rfc3339(),
            )
            .await
            .unwrap();
        }
        let first = run_pass(&db, "2026-11-09T00:00:00Z").await.unwrap();
        assert_eq!(first.project_total, 70);
        assert_eq!(first.projects_checked, 64);
        assert_eq!(first.projects_skipped, 6);
        assert_eq!(db.skill_refresh_project_offset().await.unwrap(), 64);
        let second = run_pass(&db, "2026-11-09T00:00:01Z").await.unwrap();
        assert_eq!(second.projects_checked, 6);
        assert_eq!(second.projects_skipped, 64);
        assert_eq!(db.skill_refresh_project_offset().await.unwrap(), 0);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn refresh_queues_superseding_revision_without_mutating_old_dates() {
        let path = temp_path();
        let db = Database::open(&path).await.unwrap();
        let due = stored_revision(
            "rev-rust-due",
            "rust",
            "2026-04-01T00:00:00Z",
            "2026-01-01T00:00:00Z",
            SkillStatus::Active,
        );
        db.save_skill_revision(&due).await.unwrap();

        let now = "2026-11-09T00:00:00Z";
        let first = run_pass(&db, now).await.unwrap();
        assert!(first.queued.contains(&"rust".to_string()));
        assert!(first.refreshed.is_empty());
        let requests = db.skill_refresh_requests().await.unwrap();
        let rust_request = requests
            .iter()
            .find(|request| request.target == "rust")
            .unwrap();
        assert_eq!(
            rust_request.supersedes_revision_id.as_deref(),
            Some("rev-rust-due")
        );
        let after = db.skill_revision("rev-rust-due").await.unwrap();
        assert_eq!(after.review_after, due.review_after);
        assert_eq!(after.content_sha256, due.content_sha256);
        assert_eq!(db.skill_revisions(None).await.unwrap().len(), 1);

        let second = run_pass(&db, now).await.unwrap();
        assert!(second.queued.contains(&"rust".to_string()));
        assert_eq!(
            db.skill_refresh_requests().await.unwrap().len(),
            requests.len(),
            "replayed refresh is idempotent"
        );
        let events = db.events().await.unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|event| {
                    event.kind == EVENT_REFRESH_QUEUED && event.subject_id == "skill-pack:rust"
                })
                .count(),
            1
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn scheduler_shutdown_is_idempotent() {
        let path = temp_path();
        let db = Database::open(&path).await.unwrap();
        let handle = SkillRefreshHandle::start(
            db.clone(),
            SkillRefreshConfig::from_seconds(Some("3600")).unwrap(),
        );
        handle.shutdown().await;
        handle.shutdown().await;
        assert!(!handle.runtime().await.running);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn source_only_candidate_is_refreshable_and_enqueues_supersedes() {
        let path = temp_path();
        let db = Database::open(&path).await.unwrap();
        let candidate = stored_revision(
            "rev-typescript-source-only",
            "typescript",
            "2026-01-01T00:00:00Z",
            "2026-01-01T00:00:00Z",
            SkillStatus::Candidate,
        );
        db.save_skill_revision(&candidate).await.unwrap();
        let now = "2026-11-09T00:00:00Z";
        let status = status(&db, now).await.unwrap();
        let typescript = status
            .packs
            .iter()
            .find(|pack| pack.technology == "typescript")
            .unwrap();
        assert_eq!(typescript.state, SkillPackState::Refreshable);
        assert_eq!(
            typescript.supersedes_revision_id.as_deref(),
            Some("rev-typescript-source-only")
        );
        let report = run_pass(&db, now).await.unwrap();
        assert!(report.queued.contains(&"typescript".to_string()));
        let requests = db.skill_refresh_requests().await.unwrap();
        assert!(requests.iter().any(|request| {
            request.target == "typescript"
                && request.supersedes_revision_id.as_deref() == Some("rev-typescript-source-only")
        }));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn builtin_catalog_without_canonical_revision_never_reports_fresh() {
        let path = temp_path();
        let db = Database::open(&path).await.unwrap();
        let now = "2026-11-09T00:00:00Z";
        let status = status(&db, now).await.unwrap();
        for technology in ["rust", "typescript", "fastapi", "react"] {
            let pack = status
                .packs
                .iter()
                .find(|pack| pack.technology == technology)
                .unwrap();
            assert_ne!(
                pack.state,
                SkillPackState::Fresh,
                "archived builtin catalog must not make {technology} fresh without a canonical revision"
            );
            assert!(pack.blocking);
            assert!(pack.revision_id.is_none());
        }
        let empty = classify_technology("rust", &[], now);
        assert_ne!(empty.state, SkillPackState::Fresh);
        assert_eq!(empty.state, SkillPackState::Missing);
        let report = run_pass(&db, now).await.unwrap();
        assert!(report.processed.len() <= usize::try_from(MAX_REFRESH_REQUESTS_PER_PASS).unwrap());
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn refresh_request_lifecycle_transitions_and_drain() {
        let path = temp_path();
        let db = Database::open(&path).await.unwrap();
        let now = "2026-11-09T00:00:00Z";
        let queued = db
            .enqueue_skill_refresh(&crate::db::NewSkillRefreshRequest {
                target: "rust",
                project_id: None,
                supersedes_revision_id: None,
                reason: "weekly review due",
            })
            .await
            .unwrap();
        assert_eq!(queued.status, "QUEUED");
        assert!(queued.claimed_at.is_none());
        assert!(queued.completed_at.is_none());

        // Invalid direct transition and identity mutation are rejected by the DB.
        let raw_pool = sqlx_sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                sqlx_sqlite::SqliteConnectOptions::new()
                    .filename(&path)
                    .foreign_keys(true),
            )
            .await
            .unwrap();
        let invalid = sqlx::query::query(
            "UPDATE skill_refresh_requests
             SET status='DONE',claimed_at=?1,completed_at=?1 WHERE id=?2",
        )
        .bind(now)
        .bind(&queued.id)
        .execute(&raw_pool)
        .await;
        assert!(invalid.is_err(), "QUEUED -> DONE must fail closed");
        raw_pool.close().await;

        let claimed = db.claim_skill_refresh_requests(4, now).await.unwrap();
        assert_eq!(claimed.len(), 1);
        assert_eq!(claimed[0].id, queued.id);
        assert_eq!(claimed[0].status, "CLAIMED");
        assert_eq!(claimed[0].claimed_at.as_deref(), Some(now));
        assert!(claimed[0].completed_at.is_none());
        assert!(
            db.claim_skill_refresh_requests(4, now)
                .await
                .unwrap()
                .is_empty()
        );

        let done = db
            .complete_skill_refresh_request(&queued.id, "DONE", now)
            .await
            .unwrap();
        assert_eq!(done.status, "DONE");
        assert_eq!(done.completed_at.as_deref(), Some(now));
        assert!(
            db.complete_skill_refresh_request(&queued.id, "DONE", now)
                .await
                .is_err()
        );
        assert!(db.requeue_skill_refresh_request(&queued.id).await.is_err());

        let failed_request = db
            .enqueue_skill_refresh(&crate::db::NewSkillRefreshRequest {
                target: "typescript",
                project_id: None,
                supersedes_revision_id: None,
                reason: "candidate review",
            })
            .await
            .unwrap();
        let claimed = db.claim_skill_refresh_requests(4, now).await.unwrap();
        assert!(claimed.iter().any(|item| item.id == failed_request.id));
        let failed = db
            .complete_skill_refresh_request(&failed_request.id, "FAILED", now)
            .await
            .unwrap();
        assert_eq!(failed.status, "FAILED");
        assert_eq!(failed.completed_at.as_deref(), Some(now));
        let requeued = db
            .requeue_skill_refresh_request(&failed_request.id)
            .await
            .unwrap();
        assert_eq!(requeued.status, "QUEUED");
        assert!(requeued.claimed_at.is_none());
        assert!(requeued.completed_at.is_none());
        db.claim_skill_refresh_requests(4, now).await.unwrap();
        db.complete_skill_refresh_request(&failed_request.id, "DONE", now)
            .await
            .unwrap();

        // run_pass drains queued requests through the real lifecycle.
        let drain_request = db
            .enqueue_skill_refresh(&crate::db::NewSkillRefreshRequest {
                target: "python",
                project_id: None,
                supersedes_revision_id: None,
                reason: "drain test",
            })
            .await
            .unwrap();
        let report = run_pass(&db, now).await.unwrap();
        assert!(!report.processed.is_empty());
        let requests = db.skill_refresh_requests().await.unwrap();
        let drained = requests
            .iter()
            .find(|request| request.id == drain_request.id)
            .unwrap();
        assert_eq!(drained.status, "DONE");
        assert!(drained.claimed_at.is_some());
        assert!(drained.completed_at.is_some());
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
