//! Code-owned Office API wire DTOs migrated from the former manual TypeScript
//! declarations in `office/src/coreApi.ts`. `ts-rs` exports
//! `office/src/generated/officeApi.ts`; this module is the single Rust-side
//! contract for those Office transport shapes. The runtime handlers remain
//! authoritative for actual responses; the existing drift tests and generated
//! bindings keep Office aligned with this contract.
//!
//! No type here grants authority, scope, tools, budget, leases or Gate rights.

#![allow(dead_code, non_snake_case, clippy::all)]

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReviewerRouteOverrideInput {
    #[ts(type = "number | null")]
    pub expectedRevision: serde_json::Value,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "AgentThinking")]
    pub thinking: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SpecCheck {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub kind: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub tags: Option<Vec<String>>,
    #[ts(type = "string")]
    pub description: String,
    #[ts(type = "string[]")]
    pub command: Vec<String>,
    #[ts(type = "number")]
    pub expectExit: f64,
    #[ts(type = "number")]
    pub timeoutSecs: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ActionSpec {
    #[ts(type = "number")]
    pub schema_version: f64,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub repository: String,
    #[ts(type = "string")]
    pub base_commit: String,
    #[ts(type = "string")]
    pub objective: String,
    #[ts(type = "string")]
    pub objective_sha256: String,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string[]")]
    pub allowed_paths: Vec<String>,
    #[ts(type = "SpecCheck[]")]
    pub checks: Vec<Box<SpecCheck>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Project {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub repository: String,
    #[ts(type = "string")]
    pub base_commit: String,
    #[ts(type = "string")]
    pub created_at: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub identity: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub name: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "\"local\" | \"git\" | \"github\"")]
    pub source_kind: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub source_url: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub source_key: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "\"\" | \"public\" | \"private\"")]
    pub source_visibility: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub default_branch: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub remote_origin: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectImportOptions {
    #[ts(
        type = "{connected: boolean; enabled: boolean; login: string | null; scopes: string[]; scopes_reported: boolean; revision: number; verified_at: string | null; revoked_at: string | null; detail: string; fine_grained_detail: string; app_oauth_available: boolean;}"
    )]
    pub github: serde_json::Value,
    #[ts(type = "{enabled: boolean; managed_root: string | null; detail: string;}")]
    pub local: serde_json::Value,
    #[ts(type = "boolean")]
    pub managed_storage_required: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubProjectImportRequest {
    #[ts(type = "string")]
    pub owner: String,
    #[ts(type = "string")]
    pub repo: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub name: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub default_branch: Option<String>,
    #[ts(type = "string")]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubRepositoryPermissions {
    #[ts(type = "boolean")]
    pub admin: bool,
    #[ts(type = "boolean")]
    pub maintain: bool,
    #[ts(type = "boolean")]
    pub push: bool,
    #[ts(type = "boolean")]
    pub triage: bool,
    #[ts(type = "boolean")]
    pub pull: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubRepositoryDetail {
    #[ts(type = "number | null")]
    pub id: serde_json::Value,
    #[ts(type = "string")]
    pub full_name: String,
    #[ts(type = "boolean")]
    pub private: bool,
    #[ts(type = "string")]
    pub default_branch: String,
    #[ts(type = "string")]
    pub html_url: String,
    #[ts(type = "string | null")]
    pub pushed_at: serde_json::Value,
    #[ts(type = "GitHubRepositoryPermissions | null")]
    pub permissions: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubProjectImportResult {
    #[ts(type = "Project")]
    pub project: Box<Project>,
    #[ts(type = "GitHubRepositoryDetail")]
    pub repository: Box<GitHubRepositoryDetail>,
    #[ts(type = "ProjectGitHubBinding | null")]
    pub binding: serde_json::Value,
    #[ts(type = "string | null")]
    pub binding_error: serde_json::Value,
    #[ts(type = "GitHubSyncState | null")]
    pub sync_state: serde_json::Value,
    #[ts(type = "GitHubConnection")]
    pub connection: Box<GitHubConnection>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectCampaignSummary {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub actionId: String,
    #[ts(type = "string")]
    pub objective: String,
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub effectiveStatus: String,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectToolchainSummary {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub label: String,
    #[ts(type = "string[]")]
    pub manifests: Vec<String>,
    #[ts(type = "string[]")]
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectDiscoveryTooling {
    #[ts(type = "string")]
    pub base_commit: String,
    #[ts(type = "string")]
    pub scanned_at: String,
    #[ts(type = "boolean")]
    pub stale: bool,
    #[ts(type = "ProjectToolchainSummary[]")]
    pub toolchains: Vec<Box<ProjectToolchainSummary>>,
    #[ts(type = "string[]")]
    pub suggested_capabilities: Vec<String>,
    #[ts(type = "SpecCheck[]")]
    pub suggested_checks: Vec<Box<SpecCheck>>,
    #[ts(type = "boolean")]
    pub truncated: bool,
    #[ts(type = "string")]
    pub provenance: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DiscoveredToolchain {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub label: String,
    #[ts(type = "string[]")]
    pub manifests: Vec<String>,
    #[ts(type = "string[]")]
    pub evidence: Vec<String>,
    #[ts(type = "string | null")]
    pub suggestedCapability: serde_json::Value,
    #[ts(type = "SpecCheck[]")]
    pub suggestedChecks: Vec<Box<SpecCheck>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectDiscovery {
    #[ts(type = "string")]
    pub baseCommit: String,
    #[ts(type = "DiscoveredToolchain[]")]
    pub toolchains: Vec<Box<DiscoveredToolchain>>,
    #[ts(type = "string[]")]
    pub suggestedCapabilities: Vec<String>,
    #[ts(type = "SpecCheck[]")]
    pub suggestedChecks: Vec<Box<SpecCheck>>,
    #[ts(type = "string[]")]
    pub scannedManifests: Vec<String>,
    #[ts(type = "boolean")]
    pub truncated: bool,
    #[ts(type = "number")]
    pub skippedEntries: f64,
    #[ts(type = "string")]
    pub provenance: String,
    #[ts(type = "string")]
    pub scannedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectDiscoveryRecord {
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub baseCommit: String,
    #[ts(type = "string")]
    pub scannedAt: String,
    #[ts(type = "ProjectDiscovery")]
    pub discovery: Box<ProjectDiscovery>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectDiscoveryView {
    #[ts(type = "ProjectDiscoveryRecord | null")]
    pub discovery: serde_json::Value,
    #[ts(type = "string")]
    pub current_base_commit: String,
    #[ts(type = "boolean")]
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectSummary {
    #[ts(type = "string")]
    pub as_of: String,
    #[ts(
        type = "{id: string; name: string; source_kind: \"local\" | \"git\" | \"github\"; source_url: string; source_visibility: \"\" | \"public\" | \"private\"; default_branch: string; base_commit: string; created_at: string; last_activity_at: string | null; remote_origin: string; technical: {id: string; repository_path: string; identity: string; source_key: string; remote_origin: string;};}"
    )]
    pub project: serde_json::Value,
    #[ts(
        type = "{health: \"NOT_APPLICABLE\" | \"NOT_CONNECTED\" | \"REVOKED\" | \"CONNECTED\"; connection: GitHubConnection; binding: ProjectGitHubBinding | null; sync_state: GitHubSyncState | null;}"
    )]
    pub github: serde_json::Value,
    #[ts(
        type = "{revision: number; configHash: string; allowedPaths: string[]; excludedPaths: string[]; capabilities: string[]; qualityProfile: QualityProfile; licensePolicy: LicensePolicy; documentationBaseline?: DocumentationBaseline; platforms?: string[]; planning?: PlanningWorkflowPolicy; active: boolean; updatedAt: string;}"
    )]
    pub config: serde_json::Value,
    #[ts(
        type = "{active: ProjectCampaignSummary[]; active_count: number; recent: ProjectCampaignSummary[]; total: number;}"
    )]
    pub campaigns: serde_json::Value,
    #[ts(type = "DecisionItem[]")]
    pub pending_decisions: Vec<Box<DecisionItem>>,
    #[ts(type = "number")]
    pub pending_decision_count: f64,
    #[ts(type = "ProjectDiscoveryTooling | null")]
    pub tooling: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ProjectTreeEntryKind {
    #[serde(rename = "FILE")]
    FILE,
    #[serde(rename = "DIRECTORY")]
    DIRECTORY,
    #[serde(rename = "SYMLINK")]
    SYMLINK,
    #[serde(rename = "SUBMODULE")]
    SUBMODULE,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectRevision {
    #[ts(type = "string")]
    pub commit: String,
    #[ts(type = "string")]
    pub tree: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectTreeEntry {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub path: String,
    #[ts(type = "ProjectTreeEntryKind")]
    pub kind: Box<ProjectTreeEntryKind>,
    #[ts(type = "string")]
    pub mode: String,
    #[ts(type = "string")]
    pub objectId: String,
    #[ts(type = "number | null")]
    pub size: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectTreeProjection {
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "ProjectRevision")]
    pub revision: Box<ProjectRevision>,
    #[ts(type = "string")]
    pub path: String,
    #[ts(type = "ProjectTreeEntry[]")]
    pub entries: Vec<Box<ProjectTreeEntry>>,
    #[ts(type = "boolean")]
    pub truncated: bool,
    #[ts(type = "number")]
    pub skippedEntries: f64,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub nextCursor: Option<serde_json::Value>,
    #[ts(type = "string")]
    pub provenance: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ProjectContentOmission {
    #[serde(rename = "BINARY")]
    BINARY,
    #[serde(rename = "TOO_LARGE")]
    TOOLARGE,
    #[serde(rename = "NOT_A_FILE")]
    NOTAFILE,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectFileProjection {
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "ProjectRevision")]
    pub revision: Box<ProjectRevision>,
    #[ts(type = "string")]
    pub path: String,
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "ProjectTreeEntryKind")]
    pub kind: Box<ProjectTreeEntryKind>,
    #[ts(type = "string")]
    pub mode: String,
    #[ts(type = "string")]
    pub objectId: String,
    #[ts(type = "number | null")]
    pub size: serde_json::Value,
    #[ts(type = "string | null")]
    pub content: serde_json::Value,
    #[ts(type = "ProjectContentOmission | null")]
    pub omitted: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub lineCount: Option<f64>,
    #[ts(type = "string")]
    pub provenance: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectRef {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "\"BRANCH\"")]
    pub kind: String,
    #[ts(type = "string")]
    pub commit: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectRefsProjection {
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub baseCommit: String,
    #[ts(type = "string | null")]
    pub head: serde_json::Value,
    #[ts(type = "ProjectRef[]")]
    pub refs: Vec<Box<ProjectRef>>,
    #[ts(type = "boolean")]
    pub truncated: bool,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub nextCursor: Option<serde_json::Value>,
    #[ts(type = "string")]
    pub provenance: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Action {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub objective: String,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub risk: String,
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub objective_sha256: String,
    #[ts(type = "string")]
    pub created_at: String,
    #[ts(type = "ActionSpec")]
    pub spec: Box<ActionSpec>,
    #[ts(type = "string")]
    pub spec_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Campaign {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub action_id: String,
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub created_at: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub objective: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub project_id: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub effective_status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Run {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Attempt {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub run_id: String,
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct WorkerSummary {
    #[ts(type = "string")]
    pub worker_id: String,
    #[ts(type = "string")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderSession {
    #[ts(type = "string")]
    pub session_record_id: String,
    #[ts(type = "string")]
    pub attempt_id: String,
    #[ts(type = "string")]
    pub worker_id: String,
    #[ts(type = "number")]
    pub generation: f64,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub provider_mode: String,
    #[ts(type = "string")]
    pub state: String,
    #[ts(type = "string")]
    pub provider_session_id: String,
    #[ts(type = "string")]
    pub provider_directory: String,
    #[ts(type = "string")]
    pub turn_id: String,
    #[ts(type = "number")]
    pub input_tokens: f64,
    #[ts(type = "number")]
    pub output_tokens: f64,
    #[ts(type = "number")]
    pub total_tokens: f64,
    #[ts(type = "number")]
    pub cost_micros: f64,
    #[ts(type = "boolean")]
    pub usage_known: bool,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub cleanup: Option<String>,
    #[ts(type = "string")]
    pub cleanup_receipt: String,
    #[ts(type = "string")]
    pub error: String,
    #[ts(type = "string")]
    pub created_at: String,
    #[ts(type = "string")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum CandidateFinalSource {
    #[serde(rename = "MODEL_FINAL")]
    MODELFINAL,
    #[serde(rename = "STAGNATION_SALVAGE")]
    STAGNATIONSALVAGE,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Candidate {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub attempt_id: String,
    #[ts(type = "string")]
    pub action_spec_sha256: String,
    #[ts(type = "string")]
    pub commit_sha: String,
    #[ts(type = "string")]
    pub tree_sha: String,
    #[ts(type = "string")]
    pub implementer_id: String,
    #[ts(type = "string")]
    pub created_at: String,
    #[ts(type = "CandidateFinalSource")]
    pub final_source: Box<CandidateFinalSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum GateOutcome {
    #[serde(rename = "ACCEPTED")]
    ACCEPTED,
    #[serde(rename = "REPAIR_REQUIRED")]
    REPAIRREQUIRED,
    #[serde(rename = "BLOCKED")]
    BLOCKED,
    #[serde(rename = "HUMAN_REQUIRED")]
    HUMANREQUIRED,
    #[serde(rename = "NOT_TESTED")]
    NOTTESTED,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RepairAuthorization {
    #[ts(type = "string")]
    pub repair_id: String,
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "string")]
    pub work_item_id: String,
    #[ts(type = "string")]
    pub repair_trigger: String,
    #[ts(type = "string")]
    pub risk_class: String,
    #[ts(type = "number")]
    pub total_points: f64,
    #[ts(type = "number")]
    pub critical_count: f64,
    #[ts(type = "number")]
    pub blocking_count: f64,
    #[ts(type = "number")]
    pub warning_count: f64,
    #[ts(type = "number")]
    pub info_count: f64,
    #[ts(type = "number")]
    pub cycle_index: f64,
    #[ts(type = "\"AUTHORIZED\" | \"DENIED\" | \"HUMAN_REQUIRED\"")]
    pub decision: serde_json::Value,
    #[ts(type = "string")]
    pub reason_code: String,
    #[ts(type = "string")]
    pub reason: String,
    #[ts(type = "string")]
    pub policy_sha256: String,
    #[ts(type = "string")]
    pub reviewer_receipt_id: String,
    #[ts(type = "string")]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Gate {
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "GateOutcome")]
    pub outcome: Box<GateOutcome>,
    #[ts(type = "string[]")]
    pub reasons: Vec<String>,
    #[ts(type = "string")]
    pub decided_at: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub reviewerReceiptIds: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "RepairAuthorization | null")]
    pub repair_authorization: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "CandidateFinalSource")]
    pub final_source: Option<Box<CandidateFinalSource>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CheapOpsReport {
    #[ts(type = "string")]
    pub authority: String,
    #[ts(type = "string")]
    pub summary: String,
    #[ts(type = "number")]
    pub passed: f64,
    #[ts(type = "number")]
    pub failed: f64,
    #[ts(type = "number")]
    pub notTested: f64,
    #[ts(type = "number")]
    pub reviewerCount: f64,
    #[ts(type = "boolean")]
    pub verifierPresent: bool,
    #[ts(type = "string | null")]
    pub gateOutcome: serde_json::Value,
    #[ts(type = "string[]")]
    pub gateReasons: Vec<String>,
    #[ts(type = "string[]")]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FactoryEvent {
    #[ts(type = "number")]
    pub sequence: f64,
    #[ts(type = "string")]
    pub subject_id: String,
    #[ts(type = "string")]
    pub kind: String,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "string")]
    pub recorded_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeadTask {
    #[ts(type = "string")]
    pub task_id: String,
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub request_id: String,
    #[ts(type = "string")]
    pub unit_id: String,
    #[ts(type = "number")]
    pub sequence: f64,
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub base_commit: String,
    #[ts(type = "string[]")]
    pub depends_on: Vec<String>,
    #[ts(type = "string | null")]
    pub run_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub attempt_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub candidate_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub candidate_commit: serde_json::Value,
    #[ts(type = "string | null")]
    pub candidate_tree: serde_json::Value,
    #[ts(type = "string")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ParticipantRole {
    #[serde(rename = "IMPLEMENTER")]
    IMPLEMENTER,
    #[serde(rename = "LEAD")]
    LEAD,
    #[serde(rename = "VERIFIER")]
    VERIFIER,
    #[serde(rename = "REVIEWER")]
    REVIEWER,
    #[serde(rename = "WORKER")]
    WORKER,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ParticipantObservation {
    #[serde(rename = "CURRENT")]
    CURRENT,
    #[serde(rename = "STALE")]
    STALE,
    #[serde(rename = "FINAL")]
    FINAL,
    #[serde(rename = "NOT_EXPOSED")]
    NOTEXPOSED,
    #[serde(rename = "UNKNOWN")]
    UNKNOWN,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ParticipantRoute {
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string | null")]
    pub mode: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ParticipantUsage {
    #[ts(type = "number")]
    pub input_tokens: f64,
    #[ts(type = "number")]
    pub output_tokens: f64,
    #[ts(type = "number")]
    pub total_tokens: f64,
    #[ts(type = "number")]
    pub cost_micros: f64,
    #[ts(type = "boolean")]
    pub usage_known: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ParticipantSession {
    #[ts(type = "string")]
    pub session_record_id: String,
    #[ts(type = "string")]
    pub attempt_id: String,
    #[ts(type = "string")]
    pub worker_id: String,
    #[ts(type = "number")]
    pub generation: f64,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub provider_mode: String,
    #[ts(type = "string")]
    pub state: String,
    #[ts(type = "string | null")]
    pub provider_session_id: serde_json::Value,
    #[ts(type = "number")]
    pub input_tokens: f64,
    #[ts(type = "number")]
    pub output_tokens: f64,
    #[ts(type = "number")]
    pub total_tokens: f64,
    #[ts(type = "number")]
    pub cost_micros: f64,
    #[ts(type = "boolean")]
    pub usage_known: bool,
    #[ts(type = "string")]
    pub cleanup: String,
    #[ts(type = "string | null")]
    pub cleanup_receipt: serde_json::Value,
    #[ts(type = "string | null")]
    pub error: serde_json::Value,
    #[ts(type = "string")]
    pub created_at: String,
    #[ts(type = "string")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ParticipantEvidence {
    #[ts(type = "string | null")]
    pub candidate_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub candidate_commit: serde_json::Value,
    #[ts(type = "string | null")]
    pub candidate_tree: serde_json::Value,
    #[ts(type = "string | null")]
    pub gate_outcome: serde_json::Value,
    #[ts(type = "string | null")]
    pub gate_decided_at: serde_json::Value,
    #[ts(type = "string | null")]
    pub verifier_receipt_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub reviewer_receipt_id: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ParticipantRecord {
    #[ts(type = "string")]
    pub participant_id: String,
    #[ts(type = "ParticipantRole")]
    pub role: Box<ParticipantRole>,
    #[ts(type = "string")]
    pub identity_kind: String,
    #[ts(type = "string")]
    pub identity_id: String,
    #[ts(type = "string | null")]
    pub principal_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub project_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub action_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub campaign_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub request_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub work_unit_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub run_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub attempt_id: serde_json::Value,
    #[ts(type = "number | null")]
    pub attempt_generation: serde_json::Value,
    #[ts(type = "string | null")]
    pub worker_id: serde_json::Value,
    #[ts(type = "ParticipantRoute | null")]
    pub requested_route: serde_json::Value,
    #[ts(type = "ParticipantRoute | null")]
    pub observed_route: serde_json::Value,
    #[ts(type = "string")]
    pub route_provenance: String,
    #[ts(type = "ParticipantSession | null")]
    pub session: serde_json::Value,
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub status_source: String,
    #[ts(type = "string")]
    pub lease_state: String,
    #[ts(type = "ParticipantObservation")]
    pub observation: Box<ParticipantObservation>,
    #[ts(type = "string | null")]
    pub failure_reason: serde_json::Value,
    #[ts(type = "ParticipantUsage | null")]
    pub usage: serde_json::Value,
    #[ts(type = "string")]
    pub usage_provenance: String,
    #[ts(type = "ParticipantEvidence | null")]
    pub evidence: serde_json::Value,
    #[ts(type = "number | null")]
    pub model_call_count: serde_json::Value,
    #[ts(type = "string | null")]
    pub model_call_state: serde_json::Value,
    #[ts(type = "string")]
    pub observation_note: String,
    #[ts(type = "string")]
    pub recorded_at: String,
    #[ts(type = "string")]
    pub last_observed_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ParticipantPageInfo {
    #[ts(type = "number")]
    pub limit: f64,
    #[ts(type = "number")]
    pub offset: f64,
    #[ts(type = "number")]
    pub returned: f64,
    #[ts(type = "boolean")]
    pub has_more: bool,
    #[ts(type = "string")]
    pub order: String,
    #[ts(type = "string")]
    pub as_of: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ParticipantSource {
    #[ts(type = "ParticipantRole")]
    pub role: Box<ParticipantRole>,
    #[ts(type = "string")]
    pub source: String,
    #[ts(type = "string")]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ParticipantPage {
    #[ts(type = "ParticipantRecord[]")]
    pub participants: Vec<Box<ParticipantRecord>>,
    #[ts(type = "ParticipantPageInfo")]
    pub page: Box<ParticipantPageInfo>,
    #[ts(type = "ParticipantSource[]")]
    pub sources: Vec<Box<ParticipantSource>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ParticipantFilters {
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub role: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub provider: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub status: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub campaignId: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub projectId: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub participantId: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub limit: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub offset: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderSessionContext {
    #[ts(type = "string")]
    pub participant_id: String,
    #[ts(type = "string")]
    pub session_record_id: String,
    #[ts(type = "string")]
    pub attempt_id: String,
    #[ts(type = "string")]
    pub run_id: String,
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub worker_id: String,
    #[ts(type = "number")]
    pub generation: f64,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub provider_mode: String,
    #[ts(type = "string")]
    pub state: String,
    #[ts(type = "string")]
    pub lease_state: String,
    #[ts(type = "string")]
    pub cleanup: String,
    #[ts(type = "string")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderToolEventView {
    #[ts(type = "number")]
    pub sequence: f64,
    #[ts(type = "string")]
    pub call_ref: String,
    #[ts(type = "string")]
    pub tool: String,
    #[ts(type = "string")]
    pub tool_digest: String,
    #[ts(type = "string")]
    pub decision: String,
    #[ts(type = "string | null")]
    pub detail: serde_json::Value,
    #[ts(type = "string")]
    pub detail_state: String,
    #[ts(type = "string")]
    pub recorded_at: String,
    #[ts(type = "string")]
    pub provenance: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderToolEventProjection {
    #[ts(type = "ProviderSessionContext")]
    pub session: Box<ProviderSessionContext>,
    #[ts(type = "ProviderToolEventView[]")]
    pub events: Vec<Box<ProviderToolEventView>>,
    #[ts(type = "number")]
    pub after_sequence: f64,
    #[ts(type = "number")]
    pub limit: f64,
    #[ts(type = "number")]
    pub returned: f64,
    #[ts(type = "number | null")]
    pub next_sequence: serde_json::Value,
    #[ts(type = "boolean")]
    pub has_more: bool,
    #[ts(type = "number")]
    pub discarded: f64,
    #[ts(type = "string")]
    pub source: String,
    #[ts(type = "string")]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum CandidateFileStatus {
    #[serde(rename = "ADDED")]
    ADDED,
    #[serde(rename = "MODIFIED")]
    MODIFIED,
    #[serde(rename = "DELETED")]
    DELETED,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum CandidateDiffOmission {
    #[serde(rename = "BINARY")]
    BINARY,
    #[serde(rename = "TOO_LARGE")]
    TOOLARGE,
    #[serde(rename = "NOT_A_FILE")]
    NOTAFILE,
    #[serde(rename = "NON_UTF8")]
    NONUTF8,
    #[serde(rename = "BUDGET")]
    BUDGET,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidateFileDiff {
    #[ts(type = "string")]
    pub path: String,
    #[ts(type = "CandidateFileStatus")]
    pub status: Box<CandidateFileStatus>,
    #[ts(type = "string")]
    pub oldMode: String,
    #[ts(type = "string")]
    pub newMode: String,
    #[ts(type = "number")]
    pub additions: f64,
    #[ts(type = "number")]
    pub deletions: f64,
    #[ts(type = "boolean")]
    pub binary: bool,
    #[ts(type = "CandidateDiffOmission | null")]
    pub omitted: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub patch: Option<String>,
    #[ts(type = "boolean")]
    pub patchTruncated: bool,
    #[ts(type = "number")]
    pub patchBytes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidateDiffCandidateIdentity {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub attempt_id: String,
    #[ts(type = "string")]
    pub action_spec_sha256: String,
    #[ts(type = "string")]
    pub commit_sha: String,
    #[ts(type = "string")]
    pub tree_sha: String,
    #[ts(type = "string")]
    pub implementer_id: String,
    #[ts(type = "string")]
    pub created_at: String,
    #[ts(type = "boolean")]
    pub integration: bool,
    #[ts(type = "string[]")]
    pub lineage: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidateGateIdentity {
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "string")]
    pub outcome: String,
    #[ts(type = "string[]")]
    pub reasons: Vec<String>,
    #[ts(type = "string")]
    pub decided_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidateDiffSummary {
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "CandidateDiffCandidateIdentity")]
    pub candidate: Box<CandidateDiffCandidateIdentity>,
    #[ts(type = "CandidateGateIdentity | null")]
    pub gate: serde_json::Value,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub commit_sha: String,
    #[ts(type = "string")]
    pub tree_sha: String,
    #[ts(type = "string")]
    pub base_commit: String,
    #[ts(type = "string")]
    pub base_tree_sha: String,
    #[ts(type = "string[]")]
    pub changed_paths: Vec<String>,
    #[ts(type = "boolean")]
    pub changed_paths_truncated: bool,
    #[ts(type = "string")]
    pub diff_stat: String,
    #[ts(type = "CandidateFileDiff[]")]
    pub files: Vec<Box<CandidateFileDiff>>,
    #[ts(type = "number")]
    pub returned_files: f64,
    #[ts(type = "boolean")]
    pub files_truncated: bool,
    #[ts(type = "number")]
    pub total_additions: f64,
    #[ts(type = "number")]
    pub total_deletions: f64,
    #[ts(type = "number")]
    pub patch_bytes: f64,
    #[ts(type = "boolean")]
    pub patch_truncated: bool,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequest {
    #[ts(type = "number")]
    pub number: f64,
    #[ts(type = "string")]
    pub title: String,
    #[ts(type = "\"open\" | \"closed\"")]
    pub state: serde_json::Value,
    #[ts(type = "boolean")]
    pub draft: bool,
    #[ts(type = "boolean")]
    pub merged: bool,
    #[ts(type = "boolean | null")]
    pub mergeable: serde_json::Value,
    #[ts(type = "string")]
    pub mergeableState: String,
    #[ts(type = "string")]
    pub headRef: String,
    #[ts(type = "string")]
    pub headSha: String,
    #[ts(type = "string")]
    pub baseRef: String,
    #[ts(type = "string")]
    pub baseSha: String,
    #[ts(type = "string | null")]
    pub author: serde_json::Value,
    #[ts(type = "string")]
    pub htmlUrl: String,
    #[ts(type = "number")]
    pub changedFiles: f64,
    #[ts(type = "number")]
    pub additions: f64,
    #[ts(type = "number")]
    pub deletions: f64,
    #[ts(type = "number")]
    pub comments: f64,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidateCheckRun {
    #[ts(type = "number")]
    pub id: f64,
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub conclusion: String,
    #[ts(type = "string | null")]
    pub app: serde_json::Value,
    #[ts(type = "string")]
    pub detailsUrl: String,
    #[ts(type = "string | null")]
    pub startedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub completedAt: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidateStatusContext {
    #[ts(type = "string")]
    pub context: String,
    #[ts(type = "string")]
    pub state: String,
    #[ts(type = "string")]
    pub description: String,
    #[ts(type = "string")]
    pub targetUrl: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequestChecks {
    #[ts(type = "string")]
    pub headSha: String,
    #[ts(type = "\"SUCCESS\" | \"PENDING\" | \"FAILURE\" | \"NO_CHECKS\" | string")]
    pub state: serde_json::Value,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "boolean")]
    pub ready: bool,
    #[ts(type = "CandidateCheckRun[]")]
    pub checkRuns: Vec<Box<CandidateCheckRun>>,
    #[ts(type = "boolean")]
    pub checkRunsTruncated: bool,
    #[ts(type = "string")]
    pub combinedStatus: String,
    #[ts(type = "CandidateStatusContext[]")]
    pub statuses: Vec<Box<CandidateStatusContext>>,
    #[ts(type = "boolean")]
    pub statusesTruncated: bool,
    #[ts(type = "string")]
    pub fetchedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequestComment {
    #[ts(type = "number")]
    pub id: f64,
    #[ts(type = "\"issue\" | \"review\" | string")]
    pub kind: serde_json::Value,
    #[ts(type = "string | null")]
    pub author: serde_json::Value,
    #[ts(type = "string")]
    pub body: String,
    #[ts(type = "boolean")]
    pub bodyTruncated: bool,
    #[ts(type = "string | null")]
    pub path: serde_json::Value,
    #[ts(type = "number | null")]
    pub line: serde_json::Value,
    #[ts(type = "string")]
    pub htmlUrl: String,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequestCommentList {
    #[ts(type = "CandidatePullRequestComment[]")]
    pub comments: Vec<Box<CandidatePullRequestComment>>,
    #[ts(type = "boolean")]
    pub truncated: bool,
    #[ts(type = "string")]
    pub fetchedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequestDiff {
    #[ts(type = "string")]
    pub patch: String,
    #[ts(type = "number")]
    pub bytes: f64,
    #[ts(type = "boolean")]
    pub truncated: bool,
    #[ts(type = "string")]
    pub fetchedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequestStatus {
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "string")]
    pub candidate_commit_sha: String,
    #[ts(type = "string")]
    pub candidate_tree_sha: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "CandidateGateIdentity | null")]
    pub gate: serde_json::Value,
    #[ts(type = "ProjectGitHubBinding")]
    pub binding: Box<ProjectGitHubBinding>,
    #[ts(type = "CandidatePullRequest")]
    pub pull_request: Box<CandidatePullRequest>,
    #[ts(type = "CandidatePullRequestChecks")]
    pub checks: Box<CandidatePullRequestChecks>,
    #[ts(type = "boolean")]
    pub head_matches_candidate: bool,
    #[ts(type = "boolean")]
    pub merge_ready: bool,
    #[ts(type = "string[]")]
    pub merge_blocked_reasons: Vec<String>,
    #[ts(type = "string")]
    pub checked_at: String,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequestDiffResult {
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "string")]
    pub candidate_commit_sha: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "ProjectGitHubBinding")]
    pub binding: Box<ProjectGitHubBinding>,
    #[ts(type = "CandidatePullRequest")]
    pub pull_request: Box<CandidatePullRequest>,
    #[ts(type = "CandidatePullRequestDiff")]
    pub diff: Box<CandidatePullRequestDiff>,
    #[ts(type = "boolean")]
    pub head_matches_candidate: bool,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequestCommentsResult {
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "ProjectGitHubBinding")]
    pub binding: Box<ProjectGitHubBinding>,
    #[ts(type = "number")]
    pub pull_request_number: f64,
    #[ts(type = "CandidatePullRequestCommentList")]
    pub comments: Box<CandidatePullRequestCommentList>,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequestCommentResult {
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "number")]
    pub pull_request_number: f64,
    #[ts(type = "CandidatePullRequestComment")]
    pub comment: Box<CandidatePullRequestComment>,
    #[ts(type = "string")]
    pub recorded_at: String,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequestReviewResult {
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "number")]
    pub pull_request_number: f64,
    #[ts(type = "string[]")]
    pub reviewers: Vec<String>,
    #[ts(type = "string")]
    pub requested_at: String,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequestMergeResult {
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "number")]
    pub pull_request_number: f64,
    #[ts(type = "string")]
    pub expected_head_sha: String,
    #[ts(type = "boolean")]
    pub merged: bool,
    #[ts(type = "string")]
    pub merge_commit_sha: String,
    #[ts(type = "string")]
    pub message: String,
    #[ts(type = "string")]
    pub merged_at: String,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequestBindingResult {
    #[ts(type = "ProjectGitHubBinding | null")]
    pub binding: serde_json::Value,
    #[ts(type = "GitHubSyncState | null")]
    pub sync_state: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidatePullRequestOpenResult {
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "string")]
    pub candidate_commit_sha: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "CandidateGateIdentity | null")]
    pub gate: serde_json::Value,
    #[ts(type = "ProjectGitHubBinding")]
    pub binding: Box<ProjectGitHubBinding>,
    #[ts(type = "CandidatePullRequest")]
    pub pull_request: Box<CandidatePullRequest>,
    #[ts(type = "string")]
    pub head_sha: String,
    #[ts(type = "string")]
    pub base: String,
    #[ts(type = "string")]
    pub opened_at: String,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum DeliveryRisk {
    #[serde(rename = "R0")]
    R0,
    #[serde(rename = "R1")]
    R1,
    #[serde(rename = "R2")]
    R2,
    #[serde(rename = "R3")]
    R3,
    #[serde(rename = "UNKNOWN")]
    UNKNOWN,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum DeliveryAttemptState {
    #[serde(rename = "PENDING")]
    PENDING,
    #[serde(rename = "AUTHORIZED")]
    AUTHORIZED,
    #[serde(rename = "MERGING")]
    MERGING,
    #[serde(rename = "MERGED")]
    MERGED,
    #[serde(rename = "BLOCKED")]
    BLOCKED,
    #[serde(rename = "NEEDS_ATTENTION")]
    NEEDSATTENTION,
    #[serde(rename = "REVERTED")]
    REVERTED,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum DeliveryAuthorization {
    #[serde(rename = "POLICY_R0")]
    POLICYR0,
    #[serde(rename = "CHARTER_R1")]
    CHARTERR1,
    #[serde(rename = "OWNER_MANUAL")]
    OWNERMANUAL,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidateSalvageEvidenceRecord {
    #[ts(type = "string")]
    pub candidateId: String,
    #[ts(type = "string")]
    pub commitSha: String,
    #[ts(type = "string")]
    pub attemptId: String,
    #[ts(type = "string")]
    pub workItemId: String,
    #[ts(type = "number")]
    pub frozenChecks: f64,
    #[ts(type = "number")]
    pub passedChecks: f64,
    #[ts(type = "boolean")]
    pub written: bool,
    #[ts(type = "string")]
    pub decision: String,
    #[ts(type = "string[]")]
    pub changedPaths: Vec<String>,
    #[ts(type = "string[]")]
    pub checkReceiptIds: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum DeliveryIncidentState {
    #[serde(rename = "OPEN")]
    OPEN,
    #[serde(rename = "ACKNOWLEDGED")]
    ACKNOWLEDGED,
    #[serde(rename = "REVERT_PENDING")]
    REVERTPENDING,
    #[serde(rename = "REVERTED")]
    REVERTED,
    #[serde(rename = "CLOSED")]
    CLOSED,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryBlock {
    #[ts(type = "string")]
    pub code: String,
    #[ts(type = "string")]
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryAttempt {
    #[ts(type = "string")]
    pub attemptId: String,
    #[ts(type = "string")]
    pub idempotencyKey: String,
    #[ts(type = "number")]
    pub schemaVersion: f64,
    #[ts(type = "string")]
    pub operation: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub campaignId: String,
    #[ts(type = "string")]
    pub candidateId: String,
    #[ts(type = "string")]
    pub candidateSha: String,
    #[ts(type = "string")]
    pub candidateTreeSha: String,
    #[ts(type = "string")]
    pub contentDigest: String,
    #[ts(type = "string")]
    pub gateRevision: String,
    #[ts(type = "string")]
    pub gateOutcome: String,
    #[ts(type = "number")]
    pub policyRevision: f64,
    #[ts(type = "string")]
    pub policySha256: String,
    #[ts(type = "DeliveryRisk")]
    pub riskClass: Box<DeliveryRisk>,
    #[ts(type = "DeliveryAuthorization | null")]
    pub authorization: serde_json::Value,
    #[ts(type = "string | null")]
    pub charterGrantId: serde_json::Value,
    #[ts(type = "number | null")]
    pub pullRequestNumber: serde_json::Value,
    #[ts(type = "string")]
    pub baseBranch: String,
    #[ts(type = "string")]
    pub expectedHeadSha: String,
    #[ts(type = "string | null")]
    pub observedHeadSha: serde_json::Value,
    #[ts(type = "string | null")]
    pub observedBaseSha: serde_json::Value,
    #[ts(type = "string")]
    pub mergeMethod: String,
    #[ts(type = "DeliveryAttemptState")]
    pub state: Box<DeliveryAttemptState>,
    #[ts(type = "string | null")]
    pub mergeCommitSha: serde_json::Value,
    #[ts(type = "string | null")]
    pub incidentId: serde_json::Value,
    #[ts(type = "string | null")]
    pub postMergeCheckId: serde_json::Value,
    #[ts(type = "string | null")]
    pub blockerCode: serde_json::Value,
    #[ts(type = "string | null")]
    pub blockerDetail: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
    #[ts(type = "string | null")]
    pub mergedAt: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryDecisionRecord {
    #[ts(type = "string")]
    pub decisionId: String,
    #[ts(type = "string")]
    pub attemptId: String,
    #[ts(type = "string")]
    pub candidateId: String,
    #[ts(type = "string")]
    pub candidateSha: String,
    #[ts(type = "string")]
    pub gateRevision: String,
    #[ts(type = "string")]
    pub gateOutcome: String,
    #[ts(type = "number")]
    pub policyRevision: f64,
    #[ts(type = "string")]
    pub policySha256: String,
    #[ts(type = "string | null")]
    pub charterGrantId: serde_json::Value,
    #[ts(type = "DeliveryRisk")]
    pub riskClass: Box<DeliveryRisk>,
    #[ts(type = "string")]
    pub expectedHeadSha: String,
    #[ts(type = "string")]
    pub baseBranch: String,
    #[ts(type = "string")]
    pub checksReadAt: String,
    #[ts(type = "string")]
    pub branchProtectionReadAt: String,
    #[ts(type = "\"ALLOW\" | \"DENY\"")]
    pub decision: serde_json::Value,
    #[ts(type = "DeliveryBlock[]")]
    pub reasons: Vec<Box<DeliveryBlock>>,
    #[ts(type = "string")]
    pub decidedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryCheckReceipt {
    #[ts(type = "string")]
    pub attemptId: String,
    #[ts(type = "string")]
    pub checkName: String,
    #[ts(type = "string")]
    pub headSha: String,
    #[ts(type = "string")]
    pub state: String,
    #[ts(type = "string")]
    pub conclusion: String,
    #[ts(type = "boolean")]
    pub requiredByProtection: bool,
    #[ts(type = "string")]
    pub observedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryPostMergeCheck {
    #[ts(type = "string")]
    pub attemptId: String,
    #[ts(type = "string")]
    pub checkId: String,
    #[ts(type = "string")]
    pub mergeCommitSha: String,
    #[ts(type = "\"PENDING\" | \"PASSED\" | \"FAILED\" | \"MISSING\"")]
    pub status: serde_json::Value,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "string")]
    pub observedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryIncident {
    #[ts(type = "string")]
    pub incidentId: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub attemptId: String,
    #[ts(type = "string")]
    pub candidateId: String,
    #[ts(type = "string")]
    pub mergeCommitSha: String,
    #[ts(type = "string")]
    pub kind: String,
    #[ts(type = "DeliveryIncidentState")]
    pub state: Box<DeliveryIncidentState>,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
    #[ts(type = "string | null")]
    pub acknowledgedBy: serde_json::Value,
    #[ts(type = "string | null")]
    pub acknowledgedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub resolvedAt: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryRevertRecord {
    #[ts(type = "string")]
    pub revertId: String,
    #[ts(type = "string")]
    pub incidentId: String,
    #[ts(type = "number")]
    pub revertPrNumber: f64,
    #[ts(type = "string")]
    pub revertMergeSha: String,
    #[ts(type = "string")]
    pub actor: String,
    #[ts(type = "string")]
    pub rationale: String,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryIssueReceipt {
    #[ts(type = "string")]
    pub receiptId: String,
    #[ts(type = "string")]
    pub attemptId: String,
    #[ts(type = "string | null")]
    pub issueLinkId: serde_json::Value,
    #[ts(type = "string")]
    pub action: String,
    #[ts(type = "string")]
    pub state: String,
    #[ts(type = "string | null")]
    pub externalId: serde_json::Value,
    #[ts(type = "string | null")]
    pub detail: serde_json::Value,
    #[ts(type = "string")]
    pub recordedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryProjection {
    #[ts(type = "DeliveryPolicy | null")]
    pub policy: serde_json::Value,
    #[ts(type = "DeliveryAttempt[]")]
    pub attempts: Vec<Box<DeliveryAttempt>>,
    #[ts(type = "DeliveryDecisionRecord[]")]
    pub decisions: Vec<Box<DeliveryDecisionRecord>>,
    #[ts(type = "DeliveryCheckReceipt[]")]
    pub checkReceipts: Vec<Box<DeliveryCheckReceipt>>,
    #[ts(type = "DeliveryPostMergeCheck[]")]
    pub postMergeChecks: Vec<Box<DeliveryPostMergeCheck>>,
    #[ts(type = "DeliveryIncident[]")]
    pub incidents: Vec<Box<DeliveryIncident>>,
    #[ts(type = "DeliveryRevertRecord[]")]
    pub reverts: Vec<Box<DeliveryRevertRecord>>,
    #[ts(type = "DeliveryIssueReceipt[]")]
    pub issueReceipts: Vec<Box<DeliveryIssueReceipt>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryProtection {
    #[ts(type = "boolean")]
    pub protected: bool,
    #[ts(type = "boolean")]
    pub requiredStatusChecksStrict: bool,
    #[ts(type = "string[]")]
    pub requiredChecks: Vec<String>,
    #[ts(type = "boolean")]
    pub requiredPullRequestReviews: bool,
    #[ts(type = "number")]
    pub requiredApprovingReviewCount: f64,
    #[ts(type = "boolean")]
    pub enforceAdmins: bool,
    #[ts(type = "boolean")]
    pub allowForcePushes: bool,
    #[ts(type = "boolean")]
    pub allowDeletions: bool,
    #[ts(type = "boolean")]
    pub requiredConversationResolution: bool,
    #[ts(type = "string")]
    pub fetchedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryStatus {
    #[ts(type = "string")]
    pub campaignId: String,
    #[ts(type = "string")]
    pub candidateId: String,
    #[ts(type = "string")]
    pub candidateSha: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "DeliveryRisk")]
    pub riskClass: Box<DeliveryRisk>,
    #[ts(type = "CandidateFinalSource")]
    pub finalSource: Box<CandidateFinalSource>,
    #[ts(type = "boolean")]
    pub salvageRequiresHumanReview: bool,
    #[ts(type = "CandidateSalvageEvidenceRecord | null")]
    pub salvageEvidence: serde_json::Value,
    #[ts(type = "string | null")]
    pub salvageError: serde_json::Value,
    #[ts(type = "string | null")]
    pub gateOutcome: serde_json::Value,
    #[ts(type = "string | null")]
    pub gateRevision: serde_json::Value,
    #[ts(type = "DeliveryPolicy | null")]
    pub policy: serde_json::Value,
    #[ts(type = "ProjectGitHubBinding | null")]
    pub binding: serde_json::Value,
    #[ts(type = "DeliveryProjection")]
    pub projection: Box<DeliveryProjection>,
    #[ts(type = "CandidatePullRequest | null")]
    pub pullRequest: serde_json::Value,
    #[ts(type = "CandidatePullRequestChecks | null")]
    pub checks: serde_json::Value,
    #[ts(type = "DeliveryProtection | null")]
    pub protection: serde_json::Value,
    #[ts(
        type = "{decision: \"ALLOW\" | \"DENY\"; authorization: DeliveryAuthorization | null; reasons: DeliveryBlock[];} | null"
    )]
    pub eligibility: serde_json::Value,
    #[ts(type = "string | null")]
    pub liveError: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryRunResult {
    #[ts(type = "DeliveryAttempt")]
    pub attempt: Box<DeliveryAttempt>,
    #[ts(type = "DeliveryPolicy")]
    pub policy: serde_json::Value,
    #[ts(type = "DeliveryDecisionRecord")]
    pub decision: Box<DeliveryDecisionRecord>,
    #[ts(type = "CandidatePullRequest | null")]
    pub pullRequest: serde_json::Value,
    #[ts(type = "CandidatePullRequestChecks | null")]
    pub checks: serde_json::Value,
    #[ts(type = "DeliveryProtection | null")]
    pub protection: serde_json::Value,
    #[ts(type = "IssueDeliveryOutcome | null")]
    pub issueOutcome: serde_json::Value,
    #[ts(type = "boolean")]
    pub replayed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CandidateDeliveryOpenResult {
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "\"OPEN_PR\"")]
    pub operation: String,
    #[ts(type = "CandidatePullRequest")]
    pub pull_request: Box<CandidatePullRequest>,
    #[ts(type = "boolean")]
    pub created: bool,
    #[ts(type = "IssueDeliveryOutcome | null")]
    pub issue_delivery: serde_json::Value,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DeliveryRevertResult {
    #[ts(type = "DeliveryRevertRecord")]
    pub revert: Box<DeliveryRevertRecord>,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum IssueRole {
    #[serde(rename = "PRIMARY")]
    PRIMARY,
    #[serde(rename = "RELATED")]
    RELATED,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum IssueLinkState {
    #[serde(rename = "READY")]
    READY,
    #[serde(rename = "QUEUED")]
    QUEUED,
    #[serde(rename = "IN_PROGRESS")]
    INPROGRESS,
    #[serde(rename = "NEEDS_ATTENTION")]
    NEEDSATTENTION,
    #[serde(rename = "IN_REVIEW")]
    INREVIEW,
    #[serde(rename = "DONE")]
    DONE,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum IssueDeliveryState {
    #[serde(rename = "NONE")]
    NONE,
    #[serde(rename = "PENDING")]
    PENDING,
    #[serde(rename = "COMMENTED")]
    COMMENTED,
    #[serde(rename = "CLOSED")]
    CLOSED,
    #[serde(rename = "PARTIAL")]
    PARTIAL,
    #[serde(rename = "FAILED")]
    FAILED,
    #[serde(rename = "BLOCKED")]
    BLOCKED,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum IssueDeliveryAction {
    #[serde(rename = "COMMENT")]
    COMMENT,
    #[serde(rename = "LABEL")]
    LABEL,
    #[serde(rename = "CLOSE")]
    CLOSE,
    #[serde(rename = "FAILURE")]
    FAILURE,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum IssueLinkResolution {
    #[serde(rename = "UNRESOLVED")]
    UNRESOLVED,
    #[serde(rename = "RESOLVED")]
    RESOLVED,
    #[serde(rename = "PARTIAL")]
    PARTIAL,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum IssueDeliveryEventStatus {
    #[serde(rename = "PENDING")]
    PENDING,
    #[serde(rename = "APPLIED")]
    APPLIED,
    #[serde(rename = "FAILED")]
    FAILED,
    #[serde(rename = "BLOCKED")]
    BLOCKED,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueDeliveryFailure {
    #[ts(type = "string")]
    pub kind: String,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "boolean")]
    pub retryable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueDeliveryEvent {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub issueLinkId: String,
    #[ts(type = "string | null")]
    pub campaignId: serde_json::Value,
    #[ts(type = "string | null")]
    pub candidateId: serde_json::Value,
    #[ts(type = "IssueDeliveryAction")]
    pub action: Box<IssueDeliveryAction>,
    #[ts(type = "string")]
    pub eventKey: String,
    #[ts(type = "string | null")]
    pub marker: serde_json::Value,
    #[ts(type = "string | null")]
    pub body: serde_json::Value,
    #[ts(type = "string | null")]
    pub labelName: serde_json::Value,
    #[ts(type = "IssueDeliveryEventStatus")]
    pub status: Box<IssueDeliveryEventStatus>,
    #[ts(type = "number")]
    pub attempts: f64,
    #[ts(type = "string | null")]
    pub externalId: serde_json::Value,
    #[ts(type = "string | null")]
    pub errorKind: serde_json::Value,
    #[ts(type = "string | null")]
    pub errorDetail: serde_json::Value,
    #[ts(type = "string | null")]
    pub lastAttemptAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub appliedAt: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueLink {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string | null")]
    pub campaignId: serde_json::Value,
    #[ts(type = "string | null")]
    pub candidateId: serde_json::Value,
    #[ts(type = "string")]
    pub repositoryOwner: String,
    #[ts(type = "string")]
    pub repositoryName: String,
    #[ts(type = "string")]
    pub repositoryFullName: String,
    #[ts(type = "number")]
    pub issueNumber: f64,
    #[ts(type = "number | null")]
    pub githubIssueId: serde_json::Value,
    #[ts(type = "string")]
    pub issueTitle: String,
    #[ts(type = "IssueRole")]
    pub role: Box<IssueRole>,
    #[ts(type = "IssueLinkState")]
    pub state: Box<IssueLinkState>,
    #[ts(type = "IssueDeliveryState")]
    pub deliveryState: Box<IssueDeliveryState>,
    #[ts(type = "IssueLinkResolution")]
    pub resolution: Box<IssueLinkResolution>,
    #[ts(type = "string | null")]
    pub workUnitId: serde_json::Value,
    #[ts(type = "number | null")]
    pub pullRequestNumber: serde_json::Value,
    #[ts(type = "string | null")]
    pub pullRequestUrl: serde_json::Value,
    #[ts(type = "string | null")]
    pub mergeSha: serde_json::Value,
    #[ts(type = "string | null")]
    pub mergedAt: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
    #[ts(type = "IssueDeliveryFailure | null")]
    pub latestError: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueLinkProjection {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string | null")]
    pub campaignId: serde_json::Value,
    #[ts(type = "string | null")]
    pub candidateId: serde_json::Value,
    #[ts(type = "string")]
    pub repositoryOwner: String,
    #[ts(type = "string")]
    pub repositoryName: String,
    #[ts(type = "string")]
    pub repositoryFullName: String,
    #[ts(type = "number")]
    pub issueNumber: f64,
    #[ts(type = "number | null")]
    pub githubIssueId: serde_json::Value,
    #[ts(type = "string")]
    pub issueTitle: String,
    #[ts(type = "IssueRole")]
    pub role: Box<IssueRole>,
    #[ts(type = "IssueLinkState")]
    pub state: Box<IssueLinkState>,
    #[ts(type = "IssueDeliveryState")]
    pub deliveryState: Box<IssueDeliveryState>,
    #[ts(type = "IssueLinkResolution")]
    pub resolution: Box<IssueLinkResolution>,
    #[ts(type = "string | null")]
    pub workUnitId: serde_json::Value,
    #[ts(type = "number | null")]
    pub pullRequestNumber: serde_json::Value,
    #[ts(type = "string | null")]
    pub pullRequestUrl: serde_json::Value,
    #[ts(type = "string | null")]
    pub mergeSha: serde_json::Value,
    #[ts(type = "string | null")]
    pub mergedAt: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
    #[ts(type = "IssueDeliveryFailure | null")]
    pub latestError: serde_json::Value,
    #[ts(type = "IssueDeliveryEvent[]")]
    pub events: Vec<Box<IssueDeliveryEvent>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueLinkSummary {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string | null")]
    pub campaignId: serde_json::Value,
    #[ts(type = "string | null")]
    pub candidateId: serde_json::Value,
    #[ts(type = "IssueRole")]
    pub role: Box<IssueRole>,
    #[ts(type = "IssueLinkState")]
    pub state: Box<IssueLinkState>,
    #[ts(type = "IssueDeliveryState")]
    pub deliveryState: Box<IssueDeliveryState>,
    #[ts(type = "IssueLinkResolution")]
    pub resolution: Box<IssueLinkResolution>,
    #[ts(type = "number | null")]
    pub pullRequestNumber: serde_json::Value,
    #[ts(type = "string | null")]
    pub pullRequestUrl: serde_json::Value,
    #[ts(type = "string | null")]
    pub mergeSha: serde_json::Value,
    #[ts(type = "string | null")]
    pub mergedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub latestErrorKind: serde_json::Value,
    #[ts(type = "string | null")]
    pub latestErrorDetail: serde_json::Value,
    #[ts(type = "string | null")]
    pub latestErrorEventId: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueDeliveryOutcome {
    #[ts(type = "string")]
    pub campaignId: String,
    #[ts(type = "string")]
    pub candidateId: String,
    #[ts(type = "number")]
    pub attempted: f64,
    #[ts(type = "number")]
    pub applied: f64,
    #[ts(type = "number")]
    pub partial: f64,
    #[ts(type = "number")]
    pub failed: f64,
    #[ts(type = "IssueDeliveryFailure[]")]
    pub failures: Vec<Box<IssueDeliveryFailure>>,
    #[ts(type = "IssueLinkProjection[]")]
    pub links: Vec<Box<IssueLinkProjection>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CampaignDetail {
    #[ts(type = "Campaign")]
    pub campaign: Box<Campaign>,
    #[ts(type = "CampaignAuthorization | null")]
    pub authorization: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "EnvironmentStateView | null")]
    pub environment: Option<serde_json::Value>,
    #[ts(type = "LeadTask[]")]
    pub tasks: Vec<Box<LeadTask>>,
    #[ts(type = "Run[]")]
    pub runs: Vec<Box<Run>>,
    #[ts(type = "Attempt[]")]
    pub attempts: Vec<Box<Attempt>>,
    #[ts(type = "Candidate[]")]
    pub candidates: Vec<Box<Candidate>>,
    #[ts(type = "FactoryEvent[]")]
    pub events: Vec<Box<FactoryEvent>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "IssueLinkProjection[] | null")]
    pub linked_issues: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ProgressHoldResolution {
    #[serde(rename = "OPERATOR")]
    OPERATOR,
    #[serde(rename = "VERIFIED_CHANGE")]
    VERIFIEDCHANGE,
    #[serde(rename = "CANCELLED")]
    CANCELLED,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProgressHoldRecord {
    #[ts(type = "string")]
    pub holdId: String,
    #[ts(type = "string")]
    pub campaignId: String,
    #[ts(type = "string")]
    pub workItemId: String,
    #[ts(type = "string")]
    pub state: String,
    #[ts(type = "string")]
    pub reason: String,
    #[ts(type = "string | null")]
    pub checkpointId: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string | null")]
    pub resolvedAt: serde_json::Value,
    #[ts(type = "ProgressHoldResolution | null")]
    pub resolution: serde_json::Value,
    #[ts(type = "string | null")]
    pub resolvedBy: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProgressWorkItemState {
    #[ts(type = "string")]
    pub workItemId: String,
    #[ts(type = "number")]
    pub stagnantCheckpoints: f64,
    #[ts(type = "number")]
    pub unsuccessfulReplans: f64,
    #[ts(type = "number")]
    pub verifiedAdvances: f64,
    #[ts(type = "number")]
    pub lastSequence: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CampaignProgress {
    #[ts(type = "string")]
    pub campaignId: String,
    #[ts(
        type = "{schemaVersion: number; workItems: Record<string, ProgressWorkItemState>;} | null"
    )]
    pub state: serde_json::Value,
    #[ts(type = "ProgressHoldRecord[]")]
    pub openHolds: Vec<Box<ProgressHoldRecord>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionPolicyV2 {
    #[ts(type = "string")]
    pub policyId: String,
    #[ts(type = "string")]
    pub authorizationId: String,
    #[ts(type = "string")]
    pub monetaryEnvelopeId: String,
    #[ts(type = "string")]
    pub scopeSha256: String,
    #[ts(type = "ExecutionProgressPolicy")]
    pub progress: Box<ExecutionProgressPolicy>,
    #[ts(type = "ExecutionOperationLimits")]
    pub operations: Box<ExecutionOperationLimits>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LegacyCampaignAuthorizationCaps {
    #[ts(type = "number")]
    pub maxAttempts: f64,
    #[ts(type = "number")]
    pub maxSessions: f64,
    #[ts(type = "number")]
    pub maxTurns: f64,
    #[ts(type = "number")]
    pub maxInputTokens: f64,
    #[ts(type = "number")]
    pub maxOutputTokens: f64,
    #[ts(type = "number")]
    pub maxCostMicros: f64,
    #[ts(type = "number")]
    pub deadlineSecs: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CampaignAuthorization {
    #[ts(type = "string")]
    pub campaignId: String,
    #[ts(type = "string")]
    pub authorizationId: String,
    #[ts(type = "string")]
    pub riskClass: String,
    #[ts(type = "string")]
    pub executionMode: String,
    #[ts(type = "string")]
    pub actor: String,
    #[ts(type = "string")]
    pub rationale: String,
    #[ts(type = "string[]")]
    pub authorizedPaths: Vec<String>,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub providerMode: String,
    #[ts(type = "string")]
    pub delegationId: String,
    #[ts(type = "string[]")]
    pub allowedTools: Vec<String>,
    #[ts(type = "1 | 2")]
    pub schemaVersion: serde_json::Value,
    #[ts(type = "ExecutionPolicyV2 | null")]
    pub policy: serde_json::Value,
    #[ts(type = "LegacyCampaignAuthorizationCaps | null")]
    pub legacy: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ReceiptResult {
    #[serde(rename = "PASS")]
    PASS,
    #[serde(rename = "FAIL")]
    FAIL,
    #[serde(rename = "CHANGES_REQUESTED")]
    CHANGESREQUESTED,
    #[serde(rename = "NOT_TESTED")]
    NOTTESTED,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum EvidenceKind {
    #[serde(rename = "EXECUTED")]
    EXECUTED,
    #[serde(rename = "MOCKED")]
    MOCKED,
    #[serde(rename = "UNKNOWN")]
    UNKNOWN,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum QualityRole {
    #[serde(rename = "verifier")]
    Verifier,
    #[serde(rename = "reviewer")]
    Reviewer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ReviewMechanism {
    #[serde(rename = "DETERMINISTIC")]
    DETERMINISTIC,
    #[serde(rename = "MODEL")]
    MODEL,
    #[serde(rename = "CODEX_APP_SERVER")]
    CODEXAPPSERVER,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum FindingSeverity {
    #[serde(rename = "critical")]
    Critical,
    #[serde(rename = "blocking")]
    Blocking,
    #[serde(rename = "warning")]
    Warning,
    #[serde(rename = "info")]
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum FindingCategory {
    #[serde(rename = "functional")]
    Functional,
    #[serde(rename = "architecture")]
    Architecture,
    #[serde(rename = "security")]
    Security,
    #[serde(rename = "testing")]
    Testing,
    #[serde(rename = "scope")]
    Scope,
    #[serde(rename = "other")]
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReviewFinding {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "FindingSeverity")]
    pub severity: Box<FindingSeverity>,
    #[ts(type = "FindingCategory")]
    pub category: Box<FindingCategory>,
    #[ts(type = "string")]
    pub message: String,
    #[ts(type = "number")]
    pub points: f64,
    #[ts(type = "string")]
    pub rationale: String,
    #[ts(type = "string[]")]
    pub evidenceRefs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct QualityReceipt {
    #[ts(type = "string")]
    pub receipt_id: String,
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "QualityRole")]
    pub role: Box<QualityRole>,
    #[ts(type = "string")]
    pub principal_id: String,
    #[ts(type = "string")]
    pub action_spec_sha256: String,
    #[ts(type = "string")]
    pub commit_sha: String,
    #[ts(type = "string")]
    pub tree_sha: String,
    #[ts(type = "ReceiptResult")]
    pub result: Box<ReceiptResult>,
    #[ts(type = "EvidenceKind")]
    pub evidence: Box<EvidenceKind>,
    #[ts(type = "ReviewFinding[]")]
    pub findings: Vec<Box<ReviewFinding>>,
    #[ts(type = "ReviewMechanism")]
    pub mechanism: Box<ReviewMechanism>,
    #[ts(type = "string")]
    pub model_provider: String,
    #[ts(type = "string")]
    pub model_name: String,
    #[ts(type = "string")]
    pub model_reservation_id: String,
    #[ts(type = "string")]
    pub model_request_sha256: String,
    #[ts(type = "number")]
    pub input_tokens: f64,
    #[ts(type = "number")]
    pub output_tokens: f64,
    #[ts(type = "number")]
    pub total_tokens: f64,
    #[ts(type = "number")]
    pub cost_micros: f64,
    #[ts(type = "boolean")]
    pub usage_known: bool,
    #[ts(type = "string")]
    pub received_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ModelCallRole {
    #[serde(rename = "lead")]
    Lead,
    #[serde(rename = "triage")]
    Triage,
    #[serde(rename = "planner")]
    Planner,
    #[serde(rename = "spec_manager")]
    SpecManager,
    #[serde(rename = "explorer")]
    Explorer,
    #[serde(rename = "librarian")]
    Librarian,
    #[serde(rename = "implementer")]
    Implementer,
    #[serde(rename = "repairer")]
    Repairer,
    #[serde(rename = "reviewer")]
    Reviewer,
    #[serde(rename = "operation_manager")]
    OperationManager,
    #[serde(rename = "evaluation")]
    Evaluation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ModelCallRecord {
    #[ts(type = "string")]
    pub reservation_id: String,
    #[ts(type = "ModelCallRole")]
    pub role: Box<ModelCallRole>,
    #[ts(type = "string")]
    pub principal_id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub objective_id: String,
    #[ts(type = "string")]
    pub scope_id: String,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub purpose: String,
    #[ts(type = "string")]
    pub request_sha256: String,
    #[ts(type = "number")]
    pub input_tokens: f64,
    #[ts(type = "number")]
    pub output_tokens: f64,
    #[ts(type = "number")]
    pub total_tokens: f64,
    #[ts(type = "number")]
    pub cost_micros: f64,
    #[ts(type = "number")]
    pub max_cost_micros: f64,
    #[ts(type = "boolean")]
    pub usage_known: bool,
    #[ts(type = "string")]
    pub state: String,
    #[ts(type = "string")]
    pub error: String,
    #[ts(type = "string")]
    pub created_at: String,
    #[ts(type = "string")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ObservabilityStatus {
    #[ts(type = "boolean")]
    pub enabled: bool,
    #[ts(type = "number")]
    pub cursor: f64,
    #[ts(type = "number")]
    pub exported: f64,
    #[ts(type = "number")]
    pub dropped: f64,
    #[ts(type = "number")]
    pub failed_attempts: f64,
    #[ts(type = "number")]
    pub pending: f64,
    #[ts(type = "string | null")]
    pub last_error: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ToolGatewayServer {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub transport: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ToolGatewayTool {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub server: String,
    #[ts(type = "boolean")]
    pub readOnly: bool,
    #[ts(type = "string")]
    pub hint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ToolGatewayCall {
    #[ts(type = "string")]
    pub callId: String,
    #[ts(type = "string")]
    pub workerId: String,
    #[ts(type = "string")]
    pub attemptId: String,
    #[ts(type = "number")]
    pub generation: f64,
    #[ts(type = "string")]
    pub role: String,
    #[ts(type = "string")]
    pub tool: String,
    #[ts(type = "string")]
    pub argsSha256: String,
    #[ts(type = "\"ALLOW\" | \"DENY\"")]
    pub decision: serde_json::Value,
    #[ts(type = "number")]
    pub responseBytes: f64,
    #[ts(type = "number")]
    pub durationMs: f64,
    #[ts(type = "string | null")]
    pub error: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ToolGatewayStatus {
    #[ts(type = "boolean")]
    pub enabled: bool,
    #[ts(type = "ToolGatewayServer[]")]
    pub servers: Vec<Box<ToolGatewayServer>>,
    #[ts(type = "ToolGatewayTool[]")]
    pub tools: Vec<Box<ToolGatewayTool>>,
    #[ts(type = "number")]
    pub maxCallsPerMinute: f64,
    #[ts(type = "ToolGatewayCall[]")]
    pub recentCalls: Vec<Box<ToolGatewayCall>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Health {
    #[ts(type = "boolean")]
    pub healthy: bool,
    #[ts(type = "string")]
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct OverviewCounts {
    #[ts(type = "number")]
    pub projects: f64,
    #[ts(type = "number")]
    pub actions: f64,
    #[ts(type = "number")]
    pub campaigns: f64,
    #[ts(type = "number")]
    pub runs: f64,
    #[ts(type = "number")]
    pub attempts: f64,
    #[ts(type = "number")]
    pub candidates: f64,
    #[ts(type = "number")]
    pub workers: f64,
    #[ts(type = "number")]
    pub lead_requests: f64,
    #[ts(type = "number")]
    pub authorized_campaigns: f64,
    #[ts(type = "number")]
    pub campaigns_awaiting_authorization: f64,
    #[ts(type = "number")]
    pub active_agents: f64,
    #[ts(type = "number")]
    pub unresolved_sessions: f64,
    #[ts(type = "number")]
    pub unresolved_model_calls: f64,
    #[ts(type = "number")]
    pub pending_decisions: f64,
    #[ts(type = "number")]
    pub blocked_signals: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct OverviewBudget {
    #[ts(type = "number")]
    pub measured_session_cost_micros: f64,
    #[ts(type = "number")]
    pub measured_session_tokens: f64,
    #[ts(type = "number")]
    pub measured_model_cost_micros: f64,
    #[ts(type = "number")]
    pub measured_model_tokens: f64,
    #[ts(type = "number")]
    pub unmeasured_sessions: f64,
    #[ts(type = "number")]
    pub unmeasured_model_calls: f64,
    #[ts(type = "number")]
    pub unmeasured_bound_cost_micros: f64,
    #[ts(type = "number")]
    pub model_calls_sampled: f64,
    #[ts(type = "string")]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct OverviewRuntime {
    #[ts(type = "boolean")]
    pub core_healthy: bool,
    #[ts(type = "number")]
    pub workers: f64,
    #[ts(type = "number")]
    pub active_agents: f64,
    #[ts(type = "number")]
    pub unresolved_sessions: f64,
    #[ts(type = "number")]
    pub unresolved_model_calls: f64,
    #[ts(type = "ObservabilityStatus")]
    pub observability: Box<ObservabilityStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RecentAcceptedCandidate {
    #[ts(type = "string")]
    pub candidate_id: String,
    #[ts(type = "string")]
    pub campaign_id: String,
    #[ts(type = "string")]
    pub commit_sha: String,
    #[ts(type = "string")]
    pub decided_at: String,
    #[ts(type = "GateOutcome")]
    pub outcome: Box<GateOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum DecisionActionKind {
    #[serde(rename = "resolve_model_call")]
    ResolveModelCall,
    #[serde(rename = "approve_intake_plan")]
    ApproveIntakePlan,
    #[serde(rename = "cancel_intake")]
    CancelIntake,
    #[serde(rename = "withdraw_lead")]
    WithdrawLead,
    #[serde(rename = "cancel_campaign")]
    CancelCampaign,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DecisionAction {
    #[ts(type = "DecisionActionKind | string")]
    pub kind: serde_json::Value,
    #[ts(type = "string")]
    pub label: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub model_call_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub intake_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub lead_request_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub campaign_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub expected_plan_hash: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub expected_profile_revision_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub expected_profile_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DecisionProject {
    #[ts(type = "string")]
    pub id: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub name: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub repository: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub identity: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DecisionCampaign {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub status: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub effective_status: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub objective: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub project_id: Option<serde_json::Value>,
    #[ts(type = "string")]
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DecisionChange {
    #[ts(type = "string")]
    pub summary: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub work_units: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub paths: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub acceptance_criteria: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub negative_cases: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DecisionRisk {
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub class: Option<serde_json::Value>,
    #[ts(type = "string")]
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DecisionBudget {
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub max_attempts: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub max_sessions: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub max_turns: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub max_input_tokens: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub max_output_tokens: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub max_cost_micros: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub deadline_secs: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub max_repair_cycles: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub max_parallel: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub max_wall_clock_secs: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub timeout_secs: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub cost_micros: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub usage_known: Option<bool>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DecisionPermissions {
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub execution_mode: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub allowed_paths: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub allowed_tools: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub delegation_id: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "ProviderRoute")]
    pub route: Option<Box<ProviderRoute>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DecisionImpact {
    #[serde(default)]
    #[ts(optional = nullable, type = "DecisionBudget | null")]
    pub budget: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DecisionPermissions | null")]
    pub permissions: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub note: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DecisionEvidence {
    #[ts(type = "string")]
    pub label: String,
    #[ts(type = "string")]
    pub value: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub reference: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DecisionItem {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub kind: String,
    #[ts(type = "\"critical\" | \"attention\" | \"info\"")]
    pub severity: serde_json::Value,
    #[ts(type = "boolean")]
    pub actionable: bool,
    #[ts(type = "string")]
    pub title: String,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "string")]
    pub target: String,
    #[ts(type = "string")]
    pub subject_id: String,
    #[ts(type = "string")]
    pub updated_at: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub revision: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DecisionProject | null")]
    pub project: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DecisionCampaign | null")]
    pub campaign: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DecisionChange | null")]
    pub change: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DecisionRisk | null")]
    pub risk: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DecisionImpact | null")]
    pub impact: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DecisionEvidence[]")]
    pub evidence: Option<Vec<Box<DecisionEvidence>>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DecisionAction[]")]
    pub actions: Option<Vec<Box<DecisionAction>>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub blocked_reason: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DecisionAction")]
    pub action: Option<Box<DecisionAction>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct OfficeOverview {
    #[ts(type = "string")]
    pub as_of: String,
    #[ts(type = "string")]
    pub source: String,
    #[ts(type = "OverviewCounts")]
    pub counts: Box<OverviewCounts>,
    #[ts(type = "Record<string, number>")]
    pub actions_by_status: serde_json::Value,
    #[ts(type = "Record<string, number>")]
    pub campaigns_by_status: serde_json::Value,
    #[ts(type = "Record<string, number>")]
    pub runs_by_status: serde_json::Value,
    #[ts(type = "Record<string, number>")]
    pub gate_outcomes: serde_json::Value,
    #[ts(type = "OverviewBudget")]
    pub budget: Box<OverviewBudget>,
    #[ts(type = "OverviewRuntime")]
    pub runtime: Box<OverviewRuntime>,
    #[ts(type = "RecentAcceptedCandidate[]")]
    pub recent_accepted: Vec<Box<RecentAcceptedCandidate>>,
    #[ts(type = "DecisionItem[]")]
    pub recent_decisions: Vec<Box<DecisionItem>>,
    #[ts(type = "FactoryEvent[]")]
    pub recent_events: Vec<Box<FactoryEvent>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DecisionList {
    #[ts(type = "DecisionItem[]")]
    pub items: Vec<Box<DecisionItem>>,
    #[ts(type = "string")]
    pub as_of: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct NewProjectRequest {
    #[ts(type = "string")]
    pub repository: String,
    #[ts(type = "string")]
    pub idempotency_key: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub name: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub default_branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct NewActionRequest {
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub objective: String,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub idempotency_key: String,
    #[ts(type = "string[]")]
    pub allowed_paths: Vec<String>,
    #[ts(type = "SpecCheck[]")]
    pub checks: Vec<Box<SpecCheck>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectConfig {
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub configHash: String,
    #[ts(type = "string")]
    pub repository: String,
    #[ts(type = "string")]
    pub baseCommit: String,
    #[ts(type = "string[]")]
    pub allowedPaths: Vec<String>,
    #[ts(type = "string[]")]
    pub excludedPaths: Vec<String>,
    #[ts(type = "string[]")]
    pub capabilities: Vec<String>,
    #[ts(type = "QualityProfile")]
    pub qualityProfile: Box<QualityProfile>,
    #[ts(type = "LicensePolicy")]
    pub licensePolicy: Box<LicensePolicy>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DependencyPolicy")]
    pub dependencies: Option<Box<DependencyPolicy>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "ProjectEnvironmentConfig")]
    pub environment: Option<Box<ProjectEnvironmentConfig>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DocumentationBaseline")]
    pub documentationBaseline: Option<Box<DocumentationBaseline>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub platforms: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "PlanningWorkflowPolicy")]
    pub planning: Option<Box<PlanningWorkflowPolicy>>,
    #[ts(type = "boolean")]
    pub active: bool,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(type = "NewProjectConfig")]
pub struct UpdateProjectConfig(pub serde_json::Value);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ProjectSyncState {
    #[serde(rename = "UP_TO_DATE")]
    UPTODATE,
    #[serde(rename = "BEHIND")]
    BEHIND,
    #[serde(rename = "DIVERGED")]
    DIVERGED,
    #[serde(rename = "LOCAL_ONLY")]
    LOCALONLY,
    #[serde(rename = "FETCH_ERROR")]
    FETCHERROR,
    #[serde(rename = "UNKNOWN")]
    UNKNOWN,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectSyncStatus {
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub remoteUrl: String,
    #[ts(type = "string")]
    pub branch: String,
    #[ts(type = "string")]
    pub localBaseCommit: String,
    #[ts(type = "string | null")]
    pub remoteCommit: serde_json::Value,
    #[ts(type = "ProjectSyncState")]
    pub state: Box<ProjectSyncState>,
    #[ts(type = "string | null")]
    pub lastFetchedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub lastError: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectConfigureResult {
    #[ts(type = "Project")]
    pub project: Box<Project>,
    #[ts(type = "ProjectConfig")]
    pub config: Box<ProjectConfig>,
    #[ts(type = "unknown")]
    pub discovery: serde_json::Value,
    #[ts(type = "string")]
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AutonomyBudgets {
    #[ts(type = "number | null")]
    pub maxCostMicros: serde_json::Value,
    #[ts(type = "number | null")]
    pub maxWallClockSecs: serde_json::Value,
    #[ts(type = "number | null")]
    pub maxRepairCycles: serde_json::Value,
    #[ts(type = "number | null")]
    pub maxToolInstalls: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AutonomyCharter {
    #[ts(type = "number")]
    pub schemaVersion: f64,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub scopeSummary: String,
    #[ts(type = "string[]")]
    pub excludedPaths: Vec<String>,
    #[ts(type = "AutonomyBudgets")]
    pub budgets: Box<AutonomyBudgets>,
    #[ts(type = "string[]")]
    pub allowedExternalEffects: Vec<String>,
    #[ts(type = "string[]")]
    pub reservedActions: Vec<String>,
    #[ts(type = "boolean")]
    pub active: bool,
    #[ts(type = "string")]
    pub contentHash: String,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SaveAutonomyCharterInput {
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub scopeSummary: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub excludedPaths: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "AutonomyBudgets")]
    pub budgets: Option<Box<AutonomyBudgets>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub allowedExternalEffects: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub reservedActions: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum LeadQuestionKind {
    #[serde(rename = "CHOICE")]
    CHOICE,
    #[serde(rename = "FREE_TEXT")]
    FREETEXT,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum LeadQuestionStatus {
    #[serde(rename = "ASKED")]
    ASKED,
    #[serde(rename = "ANSWERED")]
    ANSWERED,
    #[serde(rename = "CANCELLED")]
    CANCELLED,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeadQuestion {
    #[ts(type = "string")]
    pub questionId: String,
    #[ts(type = "LeadQuestionKind")]
    pub kind: Box<LeadQuestionKind>,
    #[ts(type = "string")]
    pub prompt: String,
    #[ts(type = "string[]")]
    pub options: Vec<String>,
    #[ts(type = "boolean")]
    pub required: bool,
    #[ts(type = "LeadQuestionStatus")]
    pub status: Box<LeadQuestionStatus>,
    #[ts(type = "string | null")]
    pub answer: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeadQuestionInput {
    #[ts(type = "string")]
    pub prompt: String,
    #[ts(type = "LeadQuestionKind")]
    pub kind: Box<LeadQuestionKind>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub options: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub required: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PlanSummary {
    #[ts(type = "number")]
    pub schemaVersion: f64,
    #[ts(type = "string | null")]
    pub requestId: serde_json::Value,
    #[ts(type = "string")]
    pub what: String,
    #[ts(type = "string[]")]
    pub changes: Vec<String>,
    #[ts(type = "string[]")]
    pub toolsToInstall: Vec<String>,
    #[ts(type = "string")]
    pub verificationSummary: String,
    #[ts(type = "string")]
    pub riskSummary: String,
    #[ts(type = "string[]")]
    pub externalEffects: Vec<String>,
    #[ts(type = "string")]
    pub budgetSummary: String,
    #[ts(type = "LeadQuestion[]")]
    pub questions: Vec<Box<LeadQuestion>>,
    #[ts(type = "string")]
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SavePlanSummaryQuestionInput {
    #[ts(type = "string")]
    pub question_id: String,
    #[ts(type = "LeadQuestionKind")]
    pub kind: Box<LeadQuestionKind>,
    #[ts(type = "string")]
    pub prompt: String,
    #[ts(type = "string[]")]
    pub options: Vec<String>,
    #[ts(type = "boolean")]
    pub required: bool,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub answer: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "LeadQuestionStatus")]
    pub status: Option<Box<LeadQuestionStatus>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SavePlanSummaryInput {
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub what: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub changes: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub tools_to_install: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub verification_summary: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub risk_summary: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub external_effects: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub budget_summary: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "SavePlanSummaryQuestionInput[]")]
    pub questions: Option<Vec<Box<SavePlanSummaryQuestionInput>>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderRoute {
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct StandingDelegation {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub principalId: String,
    #[ts(type = "string")]
    pub auditId: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub contentHash: String,
    #[ts(type = "string[]")]
    pub objectiveClasses: Vec<String>,
    #[ts(type = "string[]")]
    pub allowedPaths: Vec<String>,
    #[ts(type = "string[]")]
    pub capabilities: Vec<String>,
    #[ts(type = "string[]")]
    pub riskClasses: Vec<String>,
    #[ts(type = "boolean")]
    pub autonomousStart: bool,
    #[ts(type = "string[]")]
    pub autonomousRiskClasses: Vec<String>,
    #[ts(type = "ProviderRoute")]
    pub route: Box<ProviderRoute>,
    #[ts(type = "number")]
    pub maxAttempts: f64,
    #[ts(type = "number")]
    pub maxTimeoutSecs: f64,
    #[ts(type = "number")]
    pub maxRepairCycles: f64,
    #[ts(type = "number")]
    pub maxWallClockSecs: f64,
    #[ts(type = "number")]
    pub maxParallel: f64,
    #[ts(type = "number")]
    pub maxSessions: f64,
    #[ts(type = "number")]
    pub maxRequests: f64,
    #[ts(type = "number")]
    pub maxCumulativeSessions: f64,
    #[ts(type = "number")]
    pub maxCumulativeAttempts: f64,
    #[ts(type = "string")]
    pub expiresAt: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub revokedAt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct StandingDelegationV2 {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub principalId: String,
    #[ts(type = "string")]
    pub auditId: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub contentHash: String,
    #[ts(type = "string[]")]
    pub objectiveClasses: Vec<String>,
    #[ts(type = "string[]")]
    pub allowedPaths: Vec<String>,
    #[ts(type = "string[]")]
    pub capabilities: Vec<String>,
    #[ts(type = "string[]")]
    pub riskClasses: Vec<String>,
    #[ts(type = "boolean")]
    pub autonomousStart: bool,
    #[ts(type = "string[]")]
    pub autonomousRiskClasses: Vec<String>,
    #[ts(type = "ProviderRoute")]
    pub route: Box<ProviderRoute>,
    #[ts(type = "number")]
    pub maxTimeoutSecs: f64,
    #[ts(type = "number")]
    pub maxParallel: f64,
    #[ts(type = "ExecutionOperationLimits")]
    pub operations: Box<ExecutionOperationLimits>,
    #[ts(type = "ExecutionProgressPolicy")]
    pub progress: Box<ExecutionProgressPolicy>,
    #[ts(type = "string")]
    pub expiresAt: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub revokedAt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DelegationUsage {
    #[ts(type = "string")]
    pub delegation_id: String,
    #[ts(type = "number")]
    pub requests: f64,
    #[ts(type = "number")]
    pub sessions: f64,
    #[ts(type = "number")]
    pub attempts: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(
    type = "{schemaVersion: 2; delegation: StandingDelegationV2; usage: DelegationUsage | null;} | {schemaVersion: 1; historical: true; delegation: StandingDelegation; usage: DelegationUsage | null;}"
)]
pub struct DelegationProjection(pub serde_json::Value);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeadRequestRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub action_id: String,
    #[ts(type = "string")]
    pub delegation_id: String,
    #[ts(type = "string")]
    pub objective: String,
    #[ts(type = "string")]
    pub request_hash: String,
    #[ts(type = "string")]
    pub project_config_hash: String,
    #[ts(type = "string")]
    pub state: String,
    #[ts(type = "string | null")]
    pub assessment_mechanism: serde_json::Value,
    #[ts(type = "string | null")]
    pub failure_reason: serde_json::Value,
    #[ts(type = "string | null")]
    pub campaign_id: serde_json::Value,
    #[ts(type = "string")]
    pub created_at: String,
    #[ts(type = "string")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeadWithdrawalRecord {
    #[ts(type = "string")]
    pub request_id: String,
    #[ts(type = "string")]
    pub principal_id: String,
    #[ts(type = "string | null")]
    pub principal_label: serde_json::Value,
    #[ts(type = "string")]
    pub reason: String,
    #[ts(type = "string")]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeadAssessmentRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub request_id: String,
    #[ts(type = "string")]
    pub mechanism: String,
    #[ts(type = "string")]
    pub assessment_json: String,
    #[ts(type = "string")]
    pub schema_sha256: String,
    #[ts(type = "string")]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeadProposalRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub request_id: String,
    #[ts(type = "string")]
    pub assessment_id: String,
    #[ts(type = "string")]
    pub proposal_json: String,
    #[ts(type = "string")]
    pub proposal_hash: String,
    #[ts(type = "string")]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FrozenLeadPlanRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub request_id: String,
    #[ts(type = "string")]
    pub proposal_id: String,
    #[ts(type = "string")]
    pub plan_hash: String,
    #[ts(type = "string")]
    pub config_hash: String,
    #[ts(type = "string")]
    pub delegation_hash: String,
    #[ts(type = "string")]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeadRequestProjection {
    #[ts(type = "LeadRequestRecord")]
    pub request: Box<LeadRequestRecord>,
    #[ts(type = "LeadAssessmentRecord | null")]
    pub assessment: serde_json::Value,
    #[ts(type = "LeadProposalRecord | null")]
    pub proposal: serde_json::Value,
    #[ts(type = "FrozenLeadPlanRecord | null")]
    pub plan: serde_json::Value,
    #[ts(type = "LeadStartBinding | null")]
    pub start_binding: serde_json::Value,
    #[ts(type = "ModelCallRecord[]")]
    pub model_calls: Vec<Box<ModelCallRecord>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeadStartBinding {
    #[ts(type = "string")]
    pub request_hash: String,
    #[ts(type = "string")]
    pub plan_hash: String,
    #[ts(type = "string")]
    pub spec_sha256: String,
    #[ts(type = "string")]
    pub config_hash: String,
    #[ts(type = "string")]
    pub delegation_hash: String,
    #[ts(type = "string | null")]
    pub profile_revision_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub profile_hash: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EffortEstimateView {
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub unit: String,
    #[ts(type = "number")]
    pub minPersonHours: f64,
    #[ts(type = "number")]
    pub maxPersonHours: f64,
    #[ts(type = "string[]")]
    pub assumptions: Vec<String>,
    #[ts(type = "string")]
    pub unknownReason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeadAssessmentView {
    #[ts(type = "number")]
    pub schemaRevision: f64,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub actionId: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string[]")]
    pub evidenceRefs: Vec<String>,
    #[ts(type = "string")]
    pub intent: String,
    #[ts(type = "string")]
    pub complexity: String,
    #[ts(type = "EffortEstimateView")]
    pub effortEstimate: Box<EffortEstimateView>,
    #[ts(type = "string[]")]
    pub knowledgeGaps: Vec<String>,
    #[ts(type = "string[]")]
    pub changeImpact: Vec<String>,
    #[ts(type = "string[]")]
    pub validationNeeds: Vec<String>,
    #[ts(type = "string[]")]
    pub assumptions: Vec<String>,
    #[ts(type = "string[]")]
    pub uncertainty: Vec<String>,
    #[ts(type = "string")]
    pub suggestedNextAction: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeadWorkUnitView {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub kind: String,
    #[ts(type = "string")]
    pub description: String,
    #[ts(type = "string[]")]
    pub dependsOn: Vec<String>,
    #[ts(type = "string[]")]
    pub allowedPaths: Vec<String>,
    #[ts(type = "string[]")]
    pub capabilities: Vec<String>,
    #[ts(type = "SpecCheck[]")]
    pub acceptanceCriteria: Vec<Box<SpecCheck>>,
    #[ts(type = "SpecCheck[]")]
    pub negativeCases: Vec<Box<SpecCheck>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LeadPlanProposalView {
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub actionId: String,
    #[ts(type = "string")]
    pub baseRevision: String,
    #[ts(type = "string")]
    pub projectConfigHash: String,
    #[ts(type = "string")]
    pub objective: String,
    #[ts(type = "string")]
    pub class: String,
    #[ts(type = "string[]")]
    pub assumptions: Vec<String>,
    #[ts(type = "string[]")]
    pub risks: Vec<String>,
    #[ts(type = "SpecCheck[]")]
    pub acceptanceCriteria: Vec<Box<SpecCheck>>,
    #[ts(type = "SpecCheck[]")]
    pub negativeCases: Vec<Box<SpecCheck>>,
    #[ts(type = "QualityProfile")]
    pub qualityProfile: Box<QualityProfile>,
    #[ts(type = "string")]
    pub riskClass: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "{maxAttempts?: number; timeoutSecs?: number;}")]
    pub budget: Option<serde_json::Value>,
    #[ts(type = "ProviderRoute")]
    pub route: Box<ProviderRoute>,
    #[ts(type = "number")]
    pub maxRepairCycles: f64,
    #[ts(type = "number")]
    pub maxWallClockSecs: f64,
    #[ts(type = "number")]
    pub maxParallel: f64,
    #[ts(type = "number")]
    pub maxSessions: f64,
    #[ts(type = "LeadWorkUnitView[]")]
    pub workUnits: Vec<Box<LeadWorkUnitView>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct NewLeadRequest {
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub action_id: String,
    #[ts(type = "string")]
    pub delegation_id: String,
    #[ts(type = "string")]
    pub objective: String,
    #[ts(type = "string")]
    pub project_config_hash: String,
    #[ts(type = "string")]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum IntakeMode {
    #[serde(rename = "REVIEW_PLAN")]
    REVIEWPLAN,
    #[serde(rename = "AUTONOMOUS")]
    AUTONOMOUS,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum IntakeState {
    #[serde(rename = "SUBMITTED")]
    SUBMITTED,
    #[serde(rename = "ASSESSING")]
    ASSESSING,
    #[serde(rename = "PLAN_READY")]
    PLANREADY,
    #[serde(rename = "AWAITING_APPROVAL")]
    AWAITINGAPPROVAL,
    #[serde(rename = "EXECUTING")]
    EXECUTING,
    #[serde(rename = "BLOCKED")]
    BLOCKED,
    #[serde(rename = "FAILED")]
    FAILED,
    #[serde(rename = "COMPLETED")]
    COMPLETED,
    #[serde(rename = "CANCELLED")]
    CANCELLED,
    #[serde(rename = "ASSESSED")]
    ASSESSED,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IntakeProfileReference {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub revisionId: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub contentHash: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IntakeAuthorizationState {
    #[ts(type = "boolean")]
    pub required: bool,
    #[ts(type = "boolean")]
    pub available: bool,
    #[ts(type = "string | null")]
    pub reason: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IntakeMessage {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub role: String,
    #[ts(type = "string")]
    pub body: String,
    #[ts(type = "string")]
    pub createdAt: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub followUpRequestId: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IntakeRequestSummary {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub objective: String,
    #[ts(type = "IntakeState")]
    pub state: Box<IntakeState>,
    #[ts(type = "string | null")]
    pub stateDetail: serde_json::Value,
    #[ts(type = "IntakeProfileReference")]
    pub profile: Box<IntakeProfileReference>,
    #[ts(type = "string")]
    pub actionId: String,
    #[ts(type = "string")]
    pub delegationId: String,
    #[ts(type = "string")]
    pub leadRequestId: String,
    #[ts(type = "string | null")]
    pub campaignId: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub parentRequestId: Option<serde_json::Value>,
    #[ts(type = "IntakeAuthorizationState")]
    pub authorization: Box<IntakeAuthorizationState>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub campaignStatus: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "GateOutcome | null")]
    pub gateOutcome: Option<serde_json::Value>,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ParticipantPlanReadinessView {
    #[ts(type = "boolean")]
    pub required: bool,
    #[ts(type = "boolean")]
    pub present: bool,
    #[ts(type = "boolean")]
    pub ready: bool,
    #[ts(
        type = "\"PLANNED\" | \"PLANNED_PENDING\" | \"WORK_GRAPH_NOT_PLANNED\" | \"NOT_REQUIRED\""
    )]
    pub workGraphState: serde_json::Value,
    #[ts(type = "number")]
    pub reviewerCount: f64,
    #[ts(type = "number")]
    pub requiredReviewerCount: f64,
    #[ts(type = "AgenticReviewerRole[]")]
    pub reviewerRoles: Vec<Box<AgenticReviewerRole>>,
    #[ts(type = "AgenticReviewerRole[]")]
    pub requiredRoles: Vec<Box<AgenticReviewerRole>>,
    #[ts(type = "AgenticReviewerRole[]")]
    pub missingRoles: Vec<Box<AgenticReviewerRole>>,
    #[ts(type = "AgenticReviewerRole[]")]
    pub unexpectedRoles: Vec<Box<AgenticReviewerRole>>,
    #[ts(type = "AgenticReviewerRole[]")]
    pub missingAssignments: Vec<Box<AgenticReviewerRole>>,
    #[ts(type = "boolean")]
    pub graphStale: bool,
    #[ts(type = "string[]")]
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum EnvironmentPlanStatus {
    #[serde(rename = "DRAFT")]
    DRAFT,
    #[serde(rename = "CORE_VALIDATED")]
    COREVALIDATED,
    #[serde(rename = "LEAD_APPROVED")]
    LEADAPPROVED,
    #[serde(rename = "FROZEN")]
    FROZEN,
    #[serde(rename = "REJECTED")]
    REJECTED,
    #[serde(rename = "BLOCKED")]
    BLOCKED,
    #[serde(rename = "MISSING")]
    MISSING,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentBlockerView {
    #[ts(type = "string")]
    pub code: String,
    #[ts(type = "string")]
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentConventionPinView {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub value: String,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentConventionFileView {
    #[ts(type = "string")]
    pub path: String,
    #[ts(type = "string")]
    pub kind: String,
    #[ts(type = "string")]
    pub sha256: String,
    #[ts(type = "string")]
    pub precedence: String,
    #[ts(type = "EnvironmentConventionPinView[]")]
    pub pins: Vec<Box<EnvironmentConventionPinView>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentConventionCommandView {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string[]")]
    pub argv: Vec<String>,
    #[ts(type = "string")]
    pub cwd: String,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentConventionConflictView {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "string[]")]
    pub sources: Vec<String>,
    #[ts(type = "string[]")]
    pub values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentConventionsView {
    #[ts(type = "number")]
    pub schemaVersion: f64,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub baseCommit: String,
    #[ts(type = "string")]
    pub conventionsSha256: String,
    #[ts(type = "string")]
    pub scannedAt: String,
    #[ts(type = "EnvironmentConventionFileView[]")]
    pub files: Vec<Box<EnvironmentConventionFileView>>,
    #[ts(type = "EnvironmentConventionCommandView[]")]
    pub commands: Vec<Box<EnvironmentConventionCommandView>>,
    #[ts(type = "EnvironmentConventionConflictView[]")]
    pub conflicts: Vec<Box<EnvironmentConventionConflictView>>,
    #[ts(type = "boolean")]
    pub truncated: bool,
    #[ts(type = "number")]
    pub skippedEntries: f64,
    #[ts(type = "string")]
    pub provenance: String,
    #[ts(type = "string")]
    pub existingEnvironment: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentToolchainView {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub version: String,
    #[ts(type = "string")]
    pub source: String,
    #[ts(type = "string[]")]
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentPackageView {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub version: String,
    #[ts(type = "string")]
    pub license: String,
    #[ts(type = "string")]
    pub source: String,
    #[ts(type = "string")]
    pub attr: String,
    #[ts(type = "string")]
    pub sha256: String,
    #[ts(type = "boolean")]
    pub unfree: bool,
    #[ts(type = "string")]
    pub attribution: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentServiceView {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub version: String,
    #[ts(type = "boolean")]
    pub ephemeral: bool,
    #[ts(type = "string")]
    pub network: String,
    #[ts(type = "number | null")]
    pub port: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentCommandView {
    #[ts(type = "string[]")]
    pub argv: Vec<String>,
    #[ts(type = "string")]
    pub cwd: String,
    #[ts(type = "number")]
    pub timeoutSecs: f64,
    #[ts(type = "number")]
    pub expectExit: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentBrowserView {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub version: String,
    #[ts(type = "string")]
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentFileView {
    #[ts(type = "string")]
    pub path: String,
    #[ts(type = "string")]
    pub sha256: String,
    #[ts(type = "string")]
    pub origin: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub content: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentNixView {
    #[ts(type = "string")]
    pub nixpkgs: String,
    #[ts(type = "Array<{name: string; url: string; sha256: string;}>")]
    pub inputs: Vec<serde_json::Value>,
    #[ts(type = "boolean")]
    pub allowUnfree: bool,
    #[ts(
        type = "{sandbox: boolean; impure: boolean; hostMounts: string[]; privileged: boolean; hostNetwork: boolean; hostSockets: string[];}"
    )]
    pub sandbox: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentResourceLimitsView {
    #[ts(type = "number")]
    pub cpu: f64,
    #[ts(type = "number")]
    pub memoryMiB: f64,
    #[ts(type = "number")]
    pub diskMiB: f64,
    #[ts(type = "number")]
    pub pids: f64,
    #[ts(type = "number")]
    pub timeoutSecs: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentNetworkView {
    #[ts(type = "string")]
    pub build: String,
    #[ts(type = "string")]
    pub fetch: String,
    #[ts(type = "string[]")]
    pub fetchAllowlist: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentLicenseEntryView {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub version: String,
    #[ts(type = "string")]
    pub license: String,
    #[ts(type = "string")]
    pub source: String,
    #[ts(type = "string")]
    pub sha256: String,
    #[ts(type = "boolean")]
    pub unfree: bool,
    #[ts(type = "string | null")]
    pub ownerOverrideId: serde_json::Value,
    #[ts(type = "string")]
    pub attribution: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentUnfreeOverrideView {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub package: String,
    #[ts(type = "string")]
    pub version: String,
    #[ts(type = "string")]
    pub license: String,
    #[ts(type = "string")]
    pub planSha256: String,
    #[ts(type = "string")]
    pub reason: String,
    #[ts(type = "string")]
    pub decisionId: String,
    #[ts(type = "string")]
    pub expiresAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentLicenseInventoryView {
    #[ts(type = "number")]
    pub schemaVersion: f64,
    #[ts(type = "string")]
    pub policyRevision: String,
    #[ts(type = "string")]
    pub catalogSha256: String,
    #[ts(type = "string")]
    pub policySha256: String,
    #[ts(type = "LicensePolicy")]
    pub licensePolicy: Box<LicensePolicy>,
    #[ts(type = "EnvironmentLicenseEntryView[]")]
    pub entries: Vec<Box<EnvironmentLicenseEntryView>>,
    #[ts(type = "EnvironmentUnfreeOverrideView[]")]
    pub overrides: Vec<Box<EnvironmentUnfreeOverrideView>>,
    #[ts(type = "EnvironmentBlockerView[]")]
    pub blockers: Vec<Box<EnvironmentBlockerView>>,
    #[ts(type = "string")]
    pub inventorySha256: String,
    #[ts(type = "string")]
    pub sbomSha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentBuilderDescriptorView {
    #[ts(type = "string")]
    pub image: String,
    #[ts(type = "string")]
    pub digest: String,
    #[ts(type = "string")]
    pub platform: String,
    #[ts(type = "string")]
    pub policyRevision: String,
    #[ts(type = "string")]
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentBuildReceiptView {
    #[ts(type = "number")]
    pub schemaVersion: f64,
    #[ts(type = "string")]
    pub receiptId: String,
    #[ts(type = "string")]
    pub specSha256: String,
    #[ts(type = "string")]
    pub platform: String,
    #[ts(type = "string")]
    pub builderImage: String,
    #[ts(type = "string")]
    pub builderImageDigest: String,
    #[ts(type = "string")]
    pub builderPolicyRevision: String,
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub storePath: String,
    #[ts(type = "string")]
    pub outputSha256: String,
    #[ts(type = "string")]
    pub logRef: String,
    #[ts(type = "Record<string, boolean>")]
    pub sandboxAttestation: serde_json::Value,
    #[ts(type = "EnvironmentBlockerView[]")]
    pub blockers: Vec<Box<EnvironmentBlockerView>>,
    #[ts(type = "number")]
    pub durationMs: f64,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentReviewModelCallView {
    #[ts(type = "string")]
    pub mechanism: String,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub reservationId: String,
    #[ts(type = "string")]
    pub requestSha256: String,
    #[ts(type = "number")]
    pub inputTokens: f64,
    #[ts(type = "number")]
    pub outputTokens: f64,
    #[ts(type = "number")]
    pub totalTokens: f64,
    #[ts(type = "number")]
    pub costMicros: f64,
    #[ts(type = "boolean")]
    pub usageKnown: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentPlanReviewView {
    #[ts(type = "number")]
    pub schemaVersion: f64,
    #[ts(type = "string")]
    pub reviewId: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub actionId: String,
    #[ts(type = "string")]
    pub planId: String,
    #[ts(type = "string")]
    pub planSha256: String,
    #[ts(type = "number")]
    pub planRevision: f64,
    #[ts(type = "string")]
    pub riskClass: String,
    #[ts(type = "string")]
    pub reviewerRole: String,
    #[ts(type = "string")]
    pub principalId: String,
    #[ts(type = "string")]
    pub recordedBy: String,
    #[ts(type = "string")]
    pub decision: String,
    #[ts(type = "string")]
    pub rationale: String,
    #[ts(type = "string[]")]
    pub constraints: Vec<String>,
    #[ts(type = "string")]
    pub decidedAt: String,
    #[ts(type = "string[]")]
    pub evidenceRefs: Vec<String>,
    #[ts(type = "EnvironmentReviewModelCallView")]
    pub modelCall: Box<EnvironmentReviewModelCallView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentPlanView {
    #[ts(type = "number")]
    pub schemaVersion: f64,
    #[ts(type = "string")]
    pub planId: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub actionId: String,
    #[ts(type = "string | null")]
    pub campaignId: serde_json::Value,
    #[ts(type = "string")]
    pub baseCommit: String,
    #[ts(type = "string")]
    pub conventionsSha256: String,
    #[ts(type = "EnvironmentConventionsView")]
    pub conventions: Box<EnvironmentConventionsView>,
    #[ts(type = "string")]
    pub riskClass: String,
    #[ts(type = "EnvironmentPlanStatus")]
    pub status: Box<EnvironmentPlanStatus>,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub source: String,
    #[ts(type = "EnvironmentToolchainView[]")]
    pub toolchains: Vec<Box<EnvironmentToolchainView>>,
    #[ts(type = "EnvironmentPackageView[]")]
    pub packages: Vec<Box<EnvironmentPackageView>>,
    #[ts(type = "EnvironmentServiceView[]")]
    pub services: Vec<Box<EnvironmentServiceView>>,
    #[ts(type = "Record<string, EnvironmentCommandView>")]
    pub commands: serde_json::Value,
    #[ts(type = "EnvironmentBrowserView[]")]
    pub browsers: Vec<Box<EnvironmentBrowserView>>,
    #[ts(type = "EnvironmentFileView[]")]
    pub files: Vec<Box<EnvironmentFileView>>,
    #[ts(type = "EnvironmentNixView")]
    pub nix: Box<EnvironmentNixView>,
    #[ts(type = "EnvironmentResourceLimitsView")]
    pub resources: Box<EnvironmentResourceLimitsView>,
    #[ts(type = "EnvironmentNetworkView")]
    pub network: Box<EnvironmentNetworkView>,
    #[ts(type = "EnvironmentLicenseInventoryView")]
    pub licenseInventory: Box<EnvironmentLicenseInventoryView>,
    #[ts(type = "string")]
    pub licenseInventorySha256: String,
    #[ts(type = "EnvironmentBuilderDescriptorView")]
    pub builder: Box<EnvironmentBuilderDescriptorView>,
    #[ts(type = "EnvironmentPlanReviewView | null")]
    pub leadReview: serde_json::Value,
    #[ts(type = "EnvironmentBlockerView[]")]
    pub blockers: Vec<Box<EnvironmentBlockerView>>,
    #[ts(type = "string")]
    pub commandsRationale: String,
    #[ts(type = "string")]
    pub planSha256: String,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentSpecView {
    #[ts(type = "number")]
    pub schemaVersion: f64,
    #[ts(type = "string")]
    pub specId: String,
    #[ts(type = "string")]
    pub specSha256: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub actionId: String,
    #[ts(type = "string | null")]
    pub campaignId: serde_json::Value,
    #[ts(type = "string")]
    pub baseCommit: String,
    #[ts(type = "string")]
    pub planId: String,
    #[ts(type = "string")]
    pub planSha256: String,
    #[ts(type = "string")]
    pub conventionsSha256: String,
    #[ts(type = "string")]
    pub reviewId: String,
    #[ts(type = "string")]
    pub platform: String,
    #[ts(type = "string")]
    pub nixVersion: String,
    #[ts(type = "string")]
    pub devenvVersion: String,
    #[ts(type = "string")]
    pub flakeLockSha256: String,
    #[ts(type = "string")]
    pub devenvLockSha256: String,
    #[ts(type = "string")]
    pub licenseInventorySha256: String,
    #[ts(type = "LicensePolicy")]
    pub licensePolicy: Box<LicensePolicy>,
    #[ts(type = "string")]
    pub licensePolicySha256: String,
    #[ts(type = "string")]
    pub licenseCatalogSha256: String,
    #[ts(type = "string")]
    pub sbomSha256: String,
    #[ts(type = "string")]
    pub builderImage: String,
    #[ts(type = "string")]
    pub builderImageDigest: String,
    #[ts(type = "EnvironmentResourceLimitsView")]
    pub resourcePolicy: Box<EnvironmentResourceLimitsView>,
    #[ts(type = "EnvironmentNetworkView")]
    pub networkPolicy: Box<EnvironmentNetworkView>,
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub frozenAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentStateView {
    #[ts(type = "boolean")]
    pub required: bool,
    #[ts(type = "EnvironmentPlanStatus | string")]
    pub status: serde_json::Value,
    #[ts(type = "EnvironmentPlanView | null")]
    pub plan: serde_json::Value,
    #[ts(type = "string | null")]
    pub planId: serde_json::Value,
    #[ts(type = "string | null")]
    pub planSha256: serde_json::Value,
    #[ts(type = "number | null")]
    pub planRevision: serde_json::Value,
    #[ts(type = "EnvironmentConventionsView | null")]
    pub conventions: serde_json::Value,
    #[ts(type = "EnvironmentPlanReviewView[]")]
    pub reviews: Vec<Box<EnvironmentPlanReviewView>>,
    #[ts(type = "EnvironmentPlanReviewView | null")]
    pub leadApproval: serde_json::Value,
    #[ts(type = "EnvironmentSpecView | null")]
    pub spec: serde_json::Value,
    #[ts(type = "string | null")]
    pub specSha256: serde_json::Value,
    #[ts(
        type = "{descriptor: EnvironmentBuilderDescriptorView | null; receipt: EnvironmentBuildReceiptView | null;}"
    )]
    pub builder: serde_json::Value,
    #[ts(type = "EnvironmentLicenseInventoryView | null")]
    pub licenseInventory: serde_json::Value,
    #[ts(type = "EnvironmentBlockerView[]")]
    pub blockers: Vec<Box<EnvironmentBlockerView>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "EnvironmentHeadView | null")]
    pub environmentHead: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "EnvironmentRevisionView | null")]
    pub activeRevision: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub currentRevisionSha256: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub currentRevisionSequence: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "EnvironmentRevisionView | null")]
    pub revision: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "EnvironmentRevisionView[]")]
    pub revisions: Option<Vec<Box<EnvironmentRevisionView>>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "EnvironmentInstalledToolView[]")]
    pub installedTools: Option<Vec<Box<EnvironmentInstalledToolView>>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DynamicToolsConfig | null")]
    pub dynamicTools: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub staleRevision: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PlanningReadinessView {
    #[ts(type = "PlanningLane")]
    pub lane: Box<PlanningLane>,
    #[ts(type = "PlanningArtifactRecord[]")]
    pub artifacts: Vec<Box<PlanningArtifactRecord>>,
    #[ts(type = "PlanReviewRecord | null")]
    pub review: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "PlanConsistencyReview | null")]
    pub consistencyReview: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "PlanConsistencyReview[]")]
    pub consistencyReviews: Option<Vec<Box<PlanConsistencyReview>>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub consistencyStatus: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub consistencyVerdict: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub consistencyDigest: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub consistencyBlockingCount: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub consistencyReviewCurrent: Option<bool>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub consistencyRequiresOwner: Option<bool>,
    #[ts(type = "boolean")]
    pub reviewCurrent: bool,
    #[ts(type = "number | null")]
    pub reviewRevision: serde_json::Value,
    #[ts(type = "PlanningWorkflowRun | null")]
    pub workflow: serde_json::Value,
    #[ts(type = "string[]")]
    pub missingArtifacts: Vec<String>,
    #[ts(type = "ParticipantPlanReadinessView")]
    pub participantPlan: Box<ParticipantPlanReadinessView>,
    #[ts(type = "string | null")]
    pub reviewStatus: serde_json::Value,
    #[ts(type = "boolean")]
    pub reviewApproved: bool,
    #[ts(type = "boolean")]
    pub materialsReady: bool,
    #[ts(type = "boolean")]
    pub ready: bool,
    #[ts(type = "boolean")]
    pub startReady: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IntakeRequestProjection {
    #[ts(type = "string")]
    pub id: serde_json::Value,
    #[ts(type = "string")]
    pub projectId: serde_json::Value,
    #[ts(type = "string")]
    pub objective: serde_json::Value,
    #[ts(type = "IntakeState")]
    pub state: serde_json::Value,
    #[ts(type = "string | null")]
    pub stateDetail: serde_json::Value,
    #[ts(type = "IntakeProfileReference")]
    pub profile: serde_json::Value,
    #[ts(type = "string")]
    pub actionId: serde_json::Value,
    #[ts(type = "string")]
    pub delegationId: serde_json::Value,
    #[ts(type = "string")]
    pub leadRequestId: serde_json::Value,
    #[ts(type = "string | null")]
    pub campaignId: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub parentRequestId: Option<serde_json::Value>,
    #[ts(type = "IntakeAuthorizationState")]
    pub authorization: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub campaignStatus: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "GateOutcome | null")]
    pub gateOutcome: Option<serde_json::Value>,
    #[ts(type = "string")]
    pub createdAt: serde_json::Value,
    #[ts(type = "string")]
    pub updatedAt: serde_json::Value,
    #[ts(type = "LeadAssessmentView | null")]
    pub assessment: serde_json::Value,
    #[ts(type = "LeadPlanProposalView | null")]
    pub proposal: serde_json::Value,
    #[ts(type = "FrozenLeadPlanRecord | null")]
    pub plan: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "PlanningReadinessView")]
    pub planning: Option<Box<PlanningReadinessView>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "ParticipantPlanReadinessView")]
    pub participantPlan: Option<Box<ParticipantPlanReadinessView>>,
    #[ts(type = "AgenticSpecification[]")]
    pub specifications: Vec<Box<AgenticSpecification>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "EnvironmentStateView | null")]
    pub environment: Option<serde_json::Value>,
    #[ts(type = "CampaignDetail | null")]
    pub campaign: serde_json::Value,
    #[ts(type = "IntakeMessage[]")]
    pub messages: Vec<Box<IntakeMessage>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "IntakeRequestSummary | null")]
    pub followUpRequest: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "IssueLinkProjection[] | null")]
    pub linked_issues: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "AutonomyExceptionRecord[]")]
    pub autonomyExceptions: Option<Vec<Box<AutonomyExceptionRecord>>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RequestEnvironmentConstraints {
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub nixpkgs: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "Array<{id: string; version: string; source?: string; evidence?: string[];}>")]
    pub toolchains: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "Array<{name: string; version: string; license: string; source?: string; attr?: string; sha256?: string; unfree?: boolean; attribution?: string;}>")]
    pub packages: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "Array<{name: string; version: string; ephemeral?: boolean; network?: \"LOOPBACK\"; port?: number | null;}>")]
    pub services: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "Array<{name: string; version: string; source?: string;}>")]
    pub browsers: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "{cpu: number; memoryMib: number; diskMib: number; pids: number; timeoutSecs: number;}")]
    pub resources: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct NewIntakeRequest {
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub objective: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub execution_profile_id: Option<String>,
    #[ts(type = "string")]
    pub idempotency_key: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "{owner: string; repo: string; number: number; role?: \"PRIMARY\" | \"RELATED\";}[]")]
    pub issue_keys: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "RequestEnvironmentConstraints")]
    pub environment_constraints: Option<Box<RequestEnvironmentConstraints>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ApproveIntakeRequest {
    #[ts(type = "string")]
    pub expected_plan_hash: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub expected_profile_revision_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub expected_profile_hash: Option<String>,
    #[ts(type = "string")]
    pub rationale: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub principal_label: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IntakeMessageRequest {
    #[ts(type = "string")]
    pub body: String,
    #[ts(type = "string")]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IntakeRequestFilters {
    #[serde(default)]
    #[ts(optional = nullable, type = "IntakeState")]
    pub state: Option<Box<IntakeState>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub projectId: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub limit: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub offset: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IntakeExecutionPolicyTerms {
    #[ts(type = "string[]")]
    pub objectiveClasses: Vec<String>,
    #[ts(type = "string[]")]
    pub riskClasses: Vec<String>,
    #[ts(type = "boolean")]
    pub autonomousStart: bool,
    #[ts(type = "number")]
    pub validityDays: f64,
    #[ts(type = "number")]
    pub maxParallel: f64,
    #[ts(type = "number")]
    pub maxTimeoutSecs: f64,
    #[ts(type = "ExecutionProgressPolicy")]
    pub progress: Box<ExecutionProgressPolicy>,
    #[ts(type = "ExecutionOperationLimits")]
    pub operations: Box<ExecutionOperationLimits>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IntakeExecutionPolicyScope {
    #[ts(
        type = "{id: string; configHash: string; repository: string; baseCommit: string; allowedPaths: string[]; capabilities: string[]; qualityProfile: QualityProfile; licensePolicy: LicensePolicy;} | null"
    )]
    pub project: serde_json::Value,
    #[ts(
        type = "{id: string; revisionId: string; revision: number; schemaVersion: number; name: string; description: string; category: ExecutionProfileCategory; contentHash: string; operations: ExecutionOperationLimits; progress: ExecutionProgressPolicy; autoStart: ExecutionAutoStartPolicy; reviewPolicy: ExecutionReviewPolicy; grantTerms: IntakeExecutionPolicyTerms | null;} | null"
    )]
    pub profile: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum AgenticRequestKind {
    #[serde(rename = "INFORMATIONAL")]
    INFORMATIONAL,
    #[serde(rename = "AUDIT")]
    AUDIT,
    #[serde(rename = "CHANGE")]
    CHANGE,
    #[serde(rename = "REPAIR")]
    REPAIR,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum AgenticRoute {
    #[serde(rename = "NO_AGENT")]
    NOAGENT,
    #[serde(rename = "DIRECT")]
    DIRECT,
    #[serde(rename = "DELEGATED")]
    DELEGATED,
    #[serde(rename = "FORMAL_SPEC")]
    FORMALSPEC,
    #[serde(rename = "REPAIR")]
    REPAIR,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum AgenticAssurance {
    #[serde(rename = "NONE")]
    NONE,
    #[serde(rename = "STANDARD")]
    STANDARD,
    #[serde(rename = "ELEVATED")]
    ELEVATED,
    #[serde(rename = "CRITICAL")]
    CRITICAL,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticStackProfile {
    #[ts(type = "string[]")]
    pub languages: Vec<String>,
    #[ts(type = "string[]")]
    pub frameworks: Vec<String>,
    #[ts(type = "string[]")]
    pub runtimes: Vec<String>,
    #[ts(type = "string[]")]
    pub packageManagers: Vec<String>,
    #[ts(type = "string[]")]
    pub buildTools: Vec<String>,
    #[ts(type = "string[]")]
    pub data: Vec<String>,
    #[ts(type = "string[]")]
    pub testFrameworks: Vec<String>,
    #[ts(type = "string[]")]
    pub browser: Vec<String>,
    #[ts(type = "string[]")]
    pub infra: Vec<String>,
    #[ts(type = "string[]")]
    pub securitySensitive: Vec<String>,
    #[ts(type = "string[]")]
    pub conventions: Vec<String>,
    #[ts(type = "string[]")]
    pub evidenceRefs: Vec<String>,
    #[ts(type = "string")]
    pub confidence: String,
    #[ts(type = "string[]")]
    pub unknowns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticAssignment {
    #[ts(type = "string")]
    pub role: String,
    #[ts(type = "string")]
    pub specialization: String,
    #[ts(type = "number")]
    pub count: f64,
    #[ts(type = "boolean")]
    pub readOnly: bool,
    #[ts(type = "string[]")]
    pub toolPack: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticContextPolicy {
    #[ts(type = "number")]
    pub compactAtPercent: f64,
    #[ts(type = "number")]
    pub maxConsecutiveCompactions: f64,
    #[ts(type = "boolean")]
    pub handoffAtStableMilestone: bool,
    #[ts(type = "boolean")]
    pub requireProbeAfterHandoff: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticParticipantPlanRecord {
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string | null")]
    pub graphSha256: serde_json::Value,
    #[ts(type = "string")]
    pub route: String,
    #[ts(type = "string")]
    pub assurance: String,
    #[ts(type = "number")]
    pub workUnits: f64,
    #[ts(type = "number")]
    pub reviewerCount: f64,
    #[ts(type = "string")]
    pub planJson: String,
    #[ts(type = "string")]
    pub planSha256: String,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticUnitAssignment {
    #[ts(type = "string")]
    pub unitId: String,
    #[ts(type = "string")]
    pub specialization: String,
    #[ts(type = "string[]")]
    pub paths: Vec<String>,
    #[ts(type = "string | null")]
    pub provider: serde_json::Value,
    #[ts(type = "string | null")]
    pub model: serde_json::Value,
    #[ts(type = "string | null")]
    pub providerMode: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum AgenticReviewerRole {
    #[serde(rename = "FUNCTIONAL")]
    FUNCTIONAL,
    #[serde(rename = "ARCHITECTURE")]
    ARCHITECTURE,
    #[serde(rename = "CODE_QUALITY")]
    CODEQUALITY,
    #[serde(rename = "SECURITY")]
    SECURITY,
    #[serde(rename = "TESTING")]
    TESTING,
    #[serde(rename = "OPERABILITY")]
    OPERABILITY,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticReviewerAssignment {
    #[ts(type = "AgenticReviewerRole")]
    pub role: Box<AgenticReviewerRole>,
    #[ts(type = "string")]
    pub principalId: String,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticReviewerReceipt {
    #[ts(type = "string")]
    pub receiptId: String,
    #[ts(type = "string")]
    pub principalId: String,
    #[ts(type = "AgenticReviewerRole | null")]
    pub role: serde_json::Value,
    #[ts(type = "string")]
    pub result: String,
    #[ts(type = "string")]
    pub evidence: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticReviewerEvidence {
    #[ts(type = "number")]
    pub requiredReviewerCount: f64,
    #[ts(type = "AgenticReviewerRole[]")]
    pub requiredRoles: Vec<Box<AgenticReviewerRole>>,
    #[ts(type = "AgenticReviewerAssignment[]")]
    pub assignedPrincipals: Vec<Box<AgenticReviewerAssignment>>,
    #[ts(type = "number")]
    pub independentReviewerCount: f64,
    #[ts(type = "AgenticReviewerReceipt[]")]
    pub receipts: Vec<Box<AgenticReviewerReceipt>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticParticipantPlan {
    #[ts(type = "AgenticRoute")]
    pub route: Box<AgenticRoute>,
    #[ts(type = "AgenticAssurance")]
    pub assurance: Box<AgenticAssurance>,
    #[ts(type = "AgenticAssignment[]")]
    pub assignments: Vec<Box<AgenticAssignment>>,
    #[ts(type = "AgenticContextPolicy")]
    pub contextPolicy: Box<AgenticContextPolicy>,
    #[ts(type = "string[]")]
    pub reasons: Vec<String>,
    #[ts(type = "AgenticUnitAssignment[]")]
    pub unitAssignments: Vec<Box<AgenticUnitAssignment>>,
    #[ts(type = "number")]
    pub reviewerCount: f64,
    #[ts(type = "AgenticReviewerRole[]")]
    pub reviewerRoles: Vec<Box<AgenticReviewerRole>>,
    #[ts(type = "AgenticReviewerAssignment[]")]
    pub reviewerAssignments: Vec<Box<AgenticReviewerAssignment>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSpecification {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub description: String,
    #[ts(type = "string")]
    pub kind: String,
    #[ts(type = "string[]")]
    pub allowedPaths: Vec<String>,
    #[ts(type = "string[]")]
    pub capabilities: Vec<String>,
    #[ts(type = "string[]")]
    pub dependsOn: Vec<String>,
    #[ts(type = "string")]
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticTriage {
    #[ts(type = "AgenticRequestKind")]
    pub requestKind: Box<AgenticRequestKind>,
    #[ts(type = "AgenticRoute")]
    pub route: Box<AgenticRoute>,
    #[ts(type = "AgenticAssurance")]
    pub assurance: Box<AgenticAssurance>,
    #[ts(type = "string")]
    pub mechanism: String,
    #[ts(type = "string[]")]
    pub reasons: Vec<String>,
    #[ts(type = "string[]")]
    pub unknowns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticPortfolioEntry {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub objective: String,
    #[ts(type = "string")]
    pub state: String,
    #[ts(type = "AgenticRoute")]
    pub route: Box<AgenticRoute>,
    #[ts(type = "AgenticAssurance")]
    pub assurance: Box<AgenticAssurance>,
    #[ts(type = "AgenticRequestKind")]
    pub requestKind: Box<AgenticRequestKind>,
    #[ts(type = "number")]
    pub workUnits: f64,
    #[ts(type = "number")]
    pub participantCount: f64,
    #[serde(default)]
    #[ts(optional = nullable, type = "\"PLANNED\" | \"PLANNED_PENDING\" | \"NOT_REQUIRED\" | \"WORK_GRAPH_NOT_PLANNED\"")]
    pub participantState: Option<serde_json::Value>,
    #[ts(type = "string[]")]
    pub stackLanguages: Vec<String>,
    #[ts(type = "string")]
    pub directorId: String,
    #[ts(type = "string")]
    pub operationManagerId: String,
    #[ts(type = "number")]
    pub priority: f64,
    #[ts(type = "string")]
    pub operationStatus: String,
    #[ts(type = "string")]
    pub worktreePolicy: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RepairCampaignResult {
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub candidateId: String,
    #[ts(type = "string")]
    pub baseCommit: String,
    #[ts(type = "string")]
    pub profileId: String,
    #[ts(type = "string")]
    pub grantDelegationId: String,
    #[ts(type = "boolean")]
    pub replayed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticUsage {
    #[ts(type = "number")]
    pub inputTokens: f64,
    #[ts(type = "number")]
    pub outputTokens: f64,
    #[ts(type = "number")]
    pub totalTokens: f64,
    #[ts(type = "number")]
    pub costMicros: f64,
    #[ts(type = "boolean")]
    pub usageKnown: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSemanticAssessment {
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(
        type = "{inputTokens: number; outputTokens: number; totalTokens: number; costMicros: number; usageKnown: boolean;}"
    )]
    pub usage: serde_json::Value,
    #[ts(
        type = "{requestKind: AgenticRequestKind; route: AgenticRoute; assurance: AgenticAssurance; skillNeeds: string[]; unknowns: string[];}"
    )]
    pub recommendation: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum PlanningLane {
    #[serde(rename = "DIRECT")]
    DIRECT,
    #[serde(rename = "DELEGATED")]
    DELEGATED,
    #[serde(rename = "FORMAL_SPEC")]
    FORMALSPEC,
    #[serde(rename = "REPAIR")]
    REPAIR,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum PlanReviewStatus {
    #[serde(rename = "PENDING")]
    PENDING,
    #[serde(rename = "AUTO_APPROVED")]
    AUTOAPPROVED,
    #[serde(rename = "OWNER_APPROVED")]
    OWNERAPPROVED,
    #[serde(rename = "CHANGES_REQUESTED")]
    CHANGESREQUESTED,
    #[serde(rename = "REJECTED")]
    REJECTED,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PlanningArtifactRecord {
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub kind: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub contentJson: String,
    #[ts(type = "string")]
    pub contentSha256: String,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PlanReviewRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "number")]
    pub planRevision: f64,
    #[ts(type = "string")]
    pub planSha256: String,
    #[ts(type = "PlanReviewStatus")]
    pub status: Box<PlanReviewStatus>,
    #[ts(type = "string")]
    pub principalId: String,
    #[ts(type = "string")]
    pub rationale: String,
    #[ts(type = "number")]
    pub points: f64,
    #[ts(type = "string")]
    pub reviewedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticPlanReviewOutcome {
    #[ts(type = "PlanReviewRecord")]
    pub review: Box<PlanReviewRecord>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub reviewRecorded: Option<bool>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub environmentBlocked: Option<bool>,
    #[ts(type = "PlanningWorkflowRun | null")]
    pub workflow: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RecordedPlanReview {
    #[ts(type = "true")]
    pub reviewRecorded: bool,
    #[ts(type = "boolean")]
    pub environmentBlocked: bool,
    #[ts(type = "number | null")]
    pub reviewRevision: serde_json::Value,
    #[ts(type = "string")]
    pub message: String,
    #[ts(type = "string | null")]
    pub code: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FindingDispositionRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string | null")]
    pub candidateId: serde_json::Value,
    #[ts(type = "string")]
    pub findingId: String,
    #[ts(type = "string")]
    pub route: String,
    #[ts(type = "\"OPEN\" | \"RESOLVED\" | \"REFUTED\"")]
    pub status: serde_json::Value,
    #[ts(type = "string")]
    pub reviewerPrincipal: String,
    #[ts(type = "string")]
    pub resolvedBy: String,
    #[ts(type = "string[]")]
    pub evidenceRefs: Vec<String>,
    #[ts(type = "string | null")]
    pub ownerPrincipal: serde_json::Value,
    #[ts(type = "string | null")]
    pub ownerDecision: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PlanningWorkflowRun {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string | null")]
    pub campaignId: serde_json::Value,
    #[ts(type = "string")]
    pub state: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub planSha256: String,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum WorkflowStateCode {
    #[serde(rename = "SUBMITTED")]
    SUBMITTED,
    #[serde(rename = "ASSESSING")]
    ASSESSING,
    #[serde(rename = "PLANNED")]
    PLANNED,
    #[serde(rename = "PLAN_REVIEW")]
    PLANREVIEW,
    #[serde(rename = "FROZEN")]
    FROZEN,
    #[serde(rename = "EXECUTING")]
    EXECUTING,
    #[serde(rename = "VERIFYING")]
    VERIFYING,
    #[serde(rename = "REVIEWING")]
    REVIEWING,
    #[serde(rename = "GATE")]
    GATE,
    #[serde(rename = "REPAIRING")]
    REPAIRING,
    #[serde(rename = "REPLANNING")]
    REPLANNING,
    #[serde(rename = "CONVERGING")]
    CONVERGING,
    #[serde(rename = "ACCEPTED")]
    ACCEPTED,
    #[serde(rename = "BLOCKED")]
    BLOCKED,
    #[serde(rename = "FAILED")]
    FAILED,
    #[serde(rename = "CANCELLED")]
    CANCELLED,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum WorkflowStepStatusCode {
    #[serde(rename = "PENDING")]
    PENDING,
    #[serde(rename = "RUNNING")]
    RUNNING,
    #[serde(rename = "SUCCEEDED")]
    SUCCEEDED,
    #[serde(rename = "FAILED")]
    FAILED,
    #[serde(rename = "BLOCKED")]
    BLOCKED,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum TraceAlertKind {
    #[serde(rename = "DUPLICATE_SEQUENCE")]
    DUPLICATESEQUENCE,
    #[serde(rename = "MISSING_TRANSITION")]
    MISSINGTRANSITION,
    #[serde(rename = "OPEN_STEP")]
    OPENSTEP,
    #[serde(rename = "TERMINAL_STATE")]
    TERMINALSTATE,
    #[serde(rename = "NON_TERMINAL_STATE")]
    NONTERMINALSTATE,
    #[serde(rename = "TRACE_TRUNCATED")]
    TRACETRUNCATED,
    #[serde(rename = "STEP_TRUNCATED")]
    STEPTRUNCATED,
    #[serde(rename = "REPLAY_REJECTED")]
    REPLAYREJECTED,
    #[serde(rename = "STATE_DIVERGENCE")]
    STATEDIVERGENCE,
    #[serde(rename = "NO_EVENTS")]
    NOEVENTS,
    #[serde(rename = "MALFORMED_EVENT")]
    MALFORMEDEVENT,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum TraceAlertSeverity {
    #[serde(rename = "INFO")]
    INFO,
    #[serde(rename = "WARNING")]
    WARNING,
    #[serde(rename = "CRITICAL")]
    CRITICAL,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TraceAlert {
    #[ts(type = "TraceAlertKind")]
    pub kind: Box<TraceAlertKind>,
    #[ts(type = "TraceAlertSeverity")]
    pub severity: Box<TraceAlertSeverity>,
    #[ts(type = "number | null")]
    pub sequence: serde_json::Value,
    #[ts(type = "string | null")]
    pub stepId: serde_json::Value,
    #[ts(type = "number | null")]
    pub occurrences: serde_json::Value,
    #[ts(type = "WorkflowStateCode | null")]
    pub expectedFrom: serde_json::Value,
    #[ts(type = "WorkflowStateCode | null")]
    pub observedFrom: serde_json::Value,
    #[ts(type = "WorkflowStateCode | null")]
    pub expectedState: serde_json::Value,
    #[ts(type = "WorkflowStateCode | null")]
    pub observedState: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReplayEventView {
    #[ts(type = "number")]
    pub sequence: f64,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub runId: String,
    #[ts(type = "string | null")]
    pub stepId: serde_json::Value,
    #[ts(type = "string")]
    pub kind: String,
    #[ts(type = "WorkflowStateCode | null")]
    pub stateFrom: serde_json::Value,
    #[ts(type = "WorkflowStateCode | null")]
    pub stateTo: serde_json::Value,
    #[ts(type = "string")]
    pub payloadSha256: String,
    #[ts(type = "string")]
    pub recordedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReplayCheckpointView {
    #[ts(type = "number")]
    pub sequence: f64,
    #[ts(type = "string | null")]
    pub stepId: serde_json::Value,
    #[ts(type = "WorkflowStateCode | null")]
    pub state: serde_json::Value,
    #[ts(type = "string")]
    pub payloadSha256: String,
    #[ts(type = "string")]
    pub recordedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct OpenStepView {
    #[ts(type = "string")]
    pub stepId: String,
    #[ts(type = "WorkflowStepStatusCode")]
    pub status: Box<WorkflowStepStatusCode>,
    #[ts(type = "number")]
    pub lastSequence: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DuplicateSequenceView {
    #[ts(type = "number")]
    pub sequence: f64,
    #[ts(type = "number")]
    pub occurrences: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct MissingTransitionView {
    #[ts(type = "number")]
    pub sequence: f64,
    #[ts(type = "WorkflowStateCode")]
    pub expectedFrom: Box<WorkflowStateCode>,
    #[ts(type = "WorkflowStateCode")]
    pub observedFrom: Box<WorkflowStateCode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReplayTraceView {
    #[ts(type = "ReplayEventView[]")]
    pub events: Vec<Box<ReplayEventView>>,
    #[ts(type = "WorkflowStateCode | null")]
    pub finalState: serde_json::Value,
    #[ts(type = "boolean")]
    pub terminal: bool,
    #[ts(type = "ReplayCheckpointView[]")]
    pub checkpoints: Vec<Box<ReplayCheckpointView>>,
    #[ts(type = "OpenStepView[]")]
    pub openSteps: Vec<Box<OpenStepView>>,
    #[ts(type = "DuplicateSequenceView[]")]
    pub duplicateSequences: Vec<Box<DuplicateSequenceView>>,
    #[ts(type = "MissingTransitionView[]")]
    pub missingTransitions: Vec<Box<MissingTransitionView>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TraceEventView {
    #[ts(type = "number")]
    pub sequence: f64,
    #[ts(type = "string | null")]
    pub stepId: serde_json::Value,
    #[ts(type = "string")]
    pub kind: String,
    #[ts(type = "WorkflowStateCode | null")]
    pub stateFrom: serde_json::Value,
    #[ts(type = "WorkflowStateCode | null")]
    pub stateTo: serde_json::Value,
    #[ts(type = "string")]
    pub payloadSha256: String,
    #[ts(type = "string")]
    pub recordedAt: String,
    #[ts(type = "unknown")]
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TraceStepView {
    #[ts(type = "string")]
    pub stepId: String,
    #[ts(type = "string")]
    pub kind: String,
    #[ts(type = "WorkflowStepStatusCode")]
    pub status: Box<WorkflowStepStatusCode>,
    #[ts(type = "number")]
    pub attempt: f64,
    #[ts(type = "string")]
    pub inputSha256: String,
    #[ts(type = "string")]
    pub outputSha256: String,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
    #[ts(type = "boolean")]
    pub open: bool,
    #[ts(type = "number | null")]
    pub lastSequence: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TraceRunView {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string | null")]
    pub campaignId: serde_json::Value,
    #[ts(type = "WorkflowStateCode")]
    pub state: Box<WorkflowStateCode>,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub planSha256: String,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct WorkflowTraceView {
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "TraceRunView | null")]
    pub run: serde_json::Value,
    #[ts(type = "ReplayTraceView | null")]
    pub trace: serde_json::Value,
    #[ts(type = "TraceEventView[]")]
    pub events: Vec<Box<TraceEventView>>,
    #[ts(type = "TraceStepView[]")]
    pub steps: Vec<Box<TraceStepView>>,
    #[ts(type = "TraceAlert[]")]
    pub alerts: Vec<Box<TraceAlert>>,
    #[ts(type = "boolean")]
    pub terminal: bool,
    #[ts(type = "number")]
    pub eventLimit: f64,
    #[ts(type = "boolean")]
    pub truncated: bool,
    #[ts(type = "number")]
    pub stepLimit: f64,
    #[ts(type = "boolean")]
    pub stepsTruncated: bool,
    #[ts(type = "string | null")]
    pub replayError: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticPlanningProjection {
    #[ts(type = "PlanningLane")]
    pub lane: Box<PlanningLane>,
    #[ts(
        type = "{objective: string; greenfield: boolean; large: boolean; missingDocs: boolean; missingStack: boolean; architectureUncertainty: boolean; publicContract: boolean; dataOrSchema: boolean; securityBoundary: boolean; crossModule: boolean; changedFiles: number; expectedUnits: number; explicitRepair: boolean;}"
    )]
    pub signals: serde_json::Value,
    #[ts(type = "PlanningArtifactRecord[]")]
    pub artifacts: Vec<Box<PlanningArtifactRecord>>,
    #[ts(type = "PlanReviewRecord | null")]
    pub review: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "PlanConsistencyReview | null")]
    pub consistencyReview: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "PlanConsistencyReview[]")]
    pub consistencyReviews: Option<Vec<Box<PlanConsistencyReview>>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub consistencyStatus: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub consistencyVerdict: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub consistencyDigest: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub consistencyBlockingCount: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub consistencyReviewCurrent: Option<bool>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub consistencyRequiresOwner: Option<bool>,
    #[ts(type = "boolean")]
    pub reviewCurrent: bool,
    #[ts(type = "number | null")]
    pub reviewRevision: serde_json::Value,
    #[ts(type = "PlanningWorkflowRun | null")]
    pub workflow: serde_json::Value,
    #[ts(type = "string[]")]
    pub missingArtifacts: Vec<String>,
    #[ts(type = "ParticipantPlanReadinessView")]
    pub participantPlan: Box<ParticipantPlanReadinessView>,
    #[ts(type = "string | null")]
    pub reviewStatus: serde_json::Value,
    #[ts(type = "boolean")]
    pub reviewApproved: bool,
    #[ts(type = "boolean")]
    pub materialsReady: bool,
    #[ts(type = "boolean")]
    pub ready: bool,
    #[ts(type = "boolean")]
    pub startReady: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticRequestDetail {
    #[ts(
        type = "{id: string; projectId: string; objective: string; state: string; profile: {id: string; revision: number; name: string;}; createdAt: string; updatedAt: string;}"
    )]
    pub request: serde_json::Value,
    #[ts(type = "{state: string; campaignId: string | null; failureReason: string | null;}")]
    pub lead: serde_json::Value,
    #[ts(type = "boolean")]
    pub assessmentReady: bool,
    #[ts(type = "boolean")]
    pub leadPlanReady: bool,
    #[ts(type = "boolean")]
    pub actionSpecReady: bool,
    #[ts(type = "AgenticTriage")]
    pub triage: Box<AgenticTriage>,
    #[ts(type = "PlanningLane")]
    pub planningLane: Box<PlanningLane>,
    #[ts(
        type = "{artifacts: PlanningArtifactRecord[]; review: PlanReviewRecord | null; consistencyReview?: PlanConsistencyReview | null; consistencyReviews?: PlanConsistencyReview[]; workflow: PlanningWorkflowRun | null;}"
    )]
    pub planning: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "EnvironmentStateView | null")]
    pub environment: Option<serde_json::Value>,
    #[ts(type = "FindingDispositionRecord[]")]
    pub findings: Vec<Box<FindingDispositionRecord>>,
    #[ts(type = "AgenticStackProfile")]
    pub stack: Box<AgenticStackProfile>,
    #[ts(type = "AgenticParticipantPlan | null")]
    pub participants: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "\"PLANNED\" | \"PLANNED_PENDING\" | \"NOT_REQUIRED\" | \"WORK_GRAPH_NOT_PLANNED\"")]
    pub participantState: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "{code: string; message: string;} | null")]
    pub participantProblem: Option<serde_json::Value>,
    #[ts(type = "AgenticReviewerEvidence")]
    pub reviewerEvidence: Box<AgenticReviewerEvidence>,
    #[ts(type = "AgenticSpecification[]")]
    pub specifications: Vec<Box<AgenticSpecification>>,
    #[ts(type = "null | {id: string; planHash: string; configHash: string; createdAt: string;}")]
    pub plan: serde_json::Value,
    #[ts(type = "AgenticOperation | null")]
    pub operation: serde_json::Value,
    #[ts(type = "{handoffs: unknown[]; note: string;}")]
    pub context: serde_json::Value,
    #[ts(type = "AgenticSemanticAssessment | null")]
    pub semantic: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticOperation {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub directorId: String,
    #[ts(type = "string")]
    pub operationManagerId: String,
    #[ts(type = "number")]
    pub priority: f64,
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub worktreePolicy: String,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticWorkUnit {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub title: String,
    #[ts(type = "string")]
    pub objective: String,
    #[ts(type = "string[]")]
    pub dependsOn: Vec<String>,
    #[ts(type = "string[]")]
    pub paths: Vec<String>,
    #[ts(type = "string[]")]
    pub acceptance: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticWorkGraph {
    #[ts(type = "AgenticWorkUnit[]")]
    pub units: Vec<Box<AgenticWorkUnit>>,
    #[ts(type = "string[]")]
    pub assumptions: Vec<String>,
    #[ts(type = "string[]")]
    pub risks: Vec<String>,
    #[ts(type = "string[]")]
    pub topologicalOrder: Vec<String>,
    #[ts(type = "string")]
    pub graphSha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticWorkGraphRecord {
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub graphJson: String,
    #[ts(type = "string")]
    pub graphSha256: String,
    #[ts(type = "string")]
    pub topologicalOrderJson: String,
    #[ts(type = "string")]
    pub plannerProvider: String,
    #[ts(type = "string")]
    pub plannerModel: String,
    #[ts(type = "string")]
    pub schemaSha256: String,
    #[ts(type = "string")]
    pub requestSha256: String,
    #[ts(type = "number")]
    pub inputTokens: f64,
    #[ts(type = "number")]
    pub outputTokens: f64,
    #[ts(type = "number")]
    pub totalTokens: f64,
    #[ts(type = "number")]
    pub costMicros: f64,
    #[ts(type = "boolean")]
    pub usageKnown: bool,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticFrozenAssertion {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "\"ACCEPTANCE\" | \"NEGATIVE\"")]
    pub kind: serde_json::Value,
    #[ts(type = "string")]
    pub statement: String,
    #[ts(type = "string")]
    pub checkId: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticFrozenRequirement {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub statement: String,
    #[ts(type = "AgenticFrozenAssertion[]")]
    pub assertions: Vec<Box<AgenticFrozenAssertion>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticFrozenSpec {
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub summary: String,
    #[ts(type = "AgenticFrozenRequirement[]")]
    pub requirements: Vec<Box<AgenticFrozenRequirement>>,
    #[ts(type = "string[]")]
    pub assumptions: Vec<String>,
    #[ts(type = "string[]")]
    pub risks: Vec<String>,
    #[ts(type = "string")]
    pub specSha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSpecRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "\"DRAFT\" | \"FROZEN\" | \"SUPERSEDED\"")]
    pub state: serde_json::Value,
    #[ts(type = "string")]
    pub draftJson: String,
    #[ts(type = "string | null")]
    pub frozenJson: serde_json::Value,
    #[ts(type = "string | null")]
    pub specSha256: serde_json::Value,
    #[ts(type = "string | null")]
    pub graphJson: serde_json::Value,
    #[ts(type = "string | null")]
    pub graphSha256: serde_json::Value,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub schemaSha256: String,
    #[ts(type = "string")]
    pub requestSha256: String,
    #[ts(type = "number")]
    pub inputTokens: f64,
    #[ts(type = "number")]
    pub outputTokens: f64,
    #[ts(type = "number")]
    pub totalTokens: f64,
    #[ts(type = "number")]
    pub costMicros: f64,
    #[ts(type = "boolean")]
    pub usageKnown: bool,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string | null")]
    pub frozenAt: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSpecPublication {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub specId: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "\"GITHUB\" | \"LOCAL\"")]
    pub provider: serde_json::Value,
    #[ts(type = "string")]
    pub repository: String,
    #[ts(type = "\"PENDING\" | \"PUBLISHED\" | \"FAILED\" | \"LOCAL\"")]
    pub status: serde_json::Value,
    #[ts(type = "\"IN_SYNC\" | \"DRIFTED\" | \"UNKNOWN\"")]
    pub driftStatus: serde_json::Value,
    #[ts(type = "string | null")]
    pub lastError: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSpecIssue {
    #[ts(type = "string")]
    pub specId: String,
    #[ts(type = "string")]
    pub unitId: String,
    #[ts(type = "string")]
    pub marker: String,
    #[ts(type = "number | null")]
    pub externalNumber: serde_json::Value,
    #[ts(type = "string | null")]
    pub externalUrl: serde_json::Value,
    #[ts(type = "string")]
    pub state: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSpecDetail {
    #[ts(type = "{record: AgenticSpecRecord; spec: AgenticFrozenSpec | null;} | null")]
    pub frozen: serde_json::Value,
    #[ts(type = "{record: AgenticSpecRecord; preview: AgenticFrozenSpec | null;} | null")]
    pub draft: serde_json::Value,
    #[ts(type = "AgenticWorkGraphRecord | null")]
    pub graph: serde_json::Value,
    #[ts(type = "AgenticSpecPublication | null")]
    pub publication: serde_json::Value,
    #[ts(type = "AgenticSpecIssue[]")]
    pub issues: Vec<Box<AgenticSpecIssue>>,
    #[ts(type = "boolean")]
    pub githubBound: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSpecBoardCard {
    #[ts(type = "string")]
    pub specId: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub objective: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string | null")]
    pub summary: serde_json::Value,
    #[ts(type = "string | null")]
    pub specSha256: serde_json::Value,
    #[ts(type = "string | null")]
    pub graphSha256: serde_json::Value,
    #[ts(type = "string | null")]
    pub frozenAt: serde_json::Value,
    #[ts(type = "string")]
    pub column: String,
    #[ts(type = "string | null")]
    pub campaignStatus: serde_json::Value,
    #[ts(type = "string | null")]
    pub gateOutcome: serde_json::Value,
    #[ts(type = "AgenticOperation | null")]
    pub operation: serde_json::Value,
    #[ts(type = "AgenticSpecPublication | null")]
    pub publication: serde_json::Value,
    #[ts(type = "AgenticSpecIssue[]")]
    pub issues: Vec<Box<AgenticSpecIssue>>,
    #[ts(type = "AgenticWorkUnit[]")]
    pub units: Vec<Box<AgenticWorkUnit>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticCharterRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub owner: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string[]")]
    pub domains: Vec<String>,
    #[ts(type = "\"R0\" | \"R1\" | \"R2\" | \"R3\"")]
    pub riskAppetite: serde_json::Value,
    #[ts(type = "boolean")]
    pub executionAutonomy: bool,
    #[ts(type = "boolean")]
    pub repairAutonomy: bool,
    #[ts(type = "boolean")]
    pub deliveryAutonomy: bool,
    #[ts(type = "boolean")]
    pub policyAutonomy: bool,
    #[ts(type = "string[]")]
    pub reservedMatters: Vec<String>,
    #[ts(type = "string")]
    pub expiresAt: String,
    #[ts(type = "string | null")]
    pub revokedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub revocationReason: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticOwnerDecision {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string | null")]
    pub requestId: serde_json::Value,
    #[ts(type = "string | null")]
    pub campaignId: serde_json::Value,
    #[ts(type = "string")]
    pub matter: String,
    #[ts(type = "\"R0\" | \"R1\" | \"R2\" | \"R3\"")]
    pub risk: serde_json::Value,
    #[ts(type = "\"PENDING\" | \"APPROVED\" | \"DENIED\" | \"EXPIRED\"")]
    pub status: serde_json::Value,
    #[ts(type = "string[]")]
    pub options: Vec<String>,
    #[ts(type = "unknown")]
    pub evidence: serde_json::Value,
    #[ts(type = "string")]
    pub recommendation: String,
    #[ts(type = "string")]
    pub deadline: String,
    #[ts(type = "string | null")]
    pub selectedOption: serde_json::Value,
    #[ts(type = "string | null")]
    pub rationale: serde_json::Value,
    #[ts(type = "string | null")]
    pub resolvedBy: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
    #[ts(type = "string | null")]
    pub resolvedAt: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LicenseDecisionDocumentation {
    #[ts(type = "string")]
    pub path: String,
    #[ts(type = "string")]
    pub license: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub outputSha256: Option<String>,
    #[ts(type = "string")]
    pub licenseTextSha256: String,
    #[ts(type = "string[]")]
    pub obligations: Vec<String>,
    #[ts(type = "string")]
    pub verdict: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub licenseTextPath: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub licensingFactPath: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub licensingFactSha256: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub modelLicenseTextPath: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub modelLicenseTextSha256: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub derivationRule: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LicenseProvenanceFact {
    #[ts(type = "string")]
    pub atom: String,
    #[ts(type = "string")]
    pub path: String,
    #[ts(type = "string")]
    pub sha256: String,
    #[ts(type = "string")]
    pub license: String,
    #[ts(type = "string")]
    pub purpose: String,
    #[ts(type = "string")]
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LicenseProvenanceText {
    #[ts(type = "string")]
    pub atom: String,
    #[ts(type = "string")]
    pub path: String,
    #[ts(type = "string")]
    pub sha256: String,
    #[ts(type = "string")]
    pub license: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(
    type = "{ [key: string]: unknown; licensingFacts?: LicenseProvenanceFact[]; licenseTexts?: LicenseProvenanceText[]; derivationRule?: string; }"
)]
pub struct LicenseDecisionProvenance {
    #[serde(default)]
    #[ts(optional = nullable, type = "LicenseProvenanceFact[]")]
    pub licensingFacts: Option<Vec<Box<LicenseProvenanceFact>>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "LicenseProvenanceText[]")]
    pub licenseTexts: Option<Vec<Box<LicenseProvenanceText>>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub derivationRule: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LicenseDecisionRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub delegationId: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub leadRequestId: String,
    #[ts(type = "string")]
    pub leadReservationId: String,
    #[ts(type = "string")]
    pub leadActorSha256: String,
    #[ts(type = "string")]
    pub leadRequestSha256: String,
    #[ts(type = "string")]
    pub leadOutputSha256: String,
    #[ts(type = "string")]
    pub leadPrincipal: String,
    #[ts(type = "string")]
    pub delegationMatter: String,
    #[ts(type = "string")]
    pub delegationOption: String,
    #[ts(type = "number")]
    pub delegationRevision: f64,
    #[ts(type = "string")]
    pub delegationPin: String,
    #[ts(type = "string")]
    pub delegationUseContext: String,
    #[ts(type = "string")]
    pub delegationCriterion: String,
    #[ts(type = "string")]
    pub delegationDeadline: String,
    #[ts(type = "Record<string, unknown>")]
    pub identity: serde_json::Value,
    #[ts(type = "string")]
    pub licenseExpression: String,
    #[ts(type = "string")]
    pub selectedBranch: String,
    #[ts(type = "string[]")]
    pub softwareObligations: Vec<String>,
    #[ts(type = "LicenseDecisionDocumentation[]")]
    pub documentation: Vec<Box<LicenseDecisionDocumentation>>,
    #[ts(type = "string[]")]
    pub documentationObligations: Vec<String>,
    #[ts(type = "string")]
    pub softwareVerdict: String,
    #[ts(type = "string")]
    pub evidenceSha256: String,
    #[ts(type = "string")]
    pub identityFactsReceiptDigest: String,
    #[ts(type = "string")]
    pub contentSha256: String,
    #[ts(type = "LicenseDecisionProvenance")]
    pub provenance: Box<LicenseDecisionProvenance>,
    #[ts(type = "string")]
    pub useContext: String,
    #[ts(type = "boolean")]
    pub commercialUse: bool,
    #[ts(type = "boolean")]
    pub paymentRequired: bool,
    #[ts(type = "string")]
    pub catalogSha256: String,
    #[ts(type = "string")]
    pub profileSha256: String,
    #[ts(type = "string")]
    pub policySha256: String,
    #[ts(type = "Record<string, unknown>")]
    pub specArtifact: serde_json::Value,
    #[ts(type = "Record<string, unknown>")]
    pub inventoryArtifact: serde_json::Value,
    #[ts(type = "Record<string, unknown>")]
    pub candidateArtifact: serde_json::Value,
    #[ts(type = "\"ACCEPT\" | \"NEEDS_EVIDENCE\" | \"DENY\"")]
    pub decision: serde_json::Value,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "\"ACTIVE\" | \"REVOKED\"")]
    pub status: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string | null")]
    pub revokedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub revocationReason: serde_json::Value,
    #[ts(type = "string | null")]
    pub revokedBy: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticKnowledgeSource {
    #[ts(type = "string")]
    pub title: String,
    #[ts(type = "string")]
    pub url: String,
    #[ts(type = "string")]
    pub kind: String,
    #[ts(type = "string")]
    pub snippet: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub reputation: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub benchmarkScore: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticKnowledgePack {
    #[ts(type = "string")]
    pub library: String,
    #[ts(type = "string")]
    pub libraryId: String,
    #[ts(type = "string")]
    pub query: String,
    #[ts(type = "AgenticKnowledgeSource[]")]
    pub sources: Vec<Box<AgenticKnowledgeSource>>,
    #[ts(type = "string")]
    pub packSha256: String,
    #[ts(type = "string")]
    pub fetchedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticKnowledgePackRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub library: String,
    #[ts(type = "string")]
    pub libraryId: String,
    #[ts(type = "string")]
    pub query: String,
    #[ts(type = "string")]
    pub packJson: String,
    #[ts(type = "string")]
    pub packSha256: String,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub sourceUrl: String,
    #[ts(type = "string")]
    pub fetchedAt: String,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum SkillScope {
    #[serde(rename = "RUN")]
    RUN,
    #[serde(rename = "PROJECT")]
    PROJECT,
    #[serde(rename = "GLOBAL")]
    GLOBAL,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum SkillRevisionStatus {
    #[serde(rename = "CANDIDATE")]
    CANDIDATE,
    #[serde(rename = "ACTIVE")]
    ACTIVE,
    #[serde(rename = "REVOKED")]
    REVOKED,
    #[serde(rename = "EXPIRED")]
    EXPIRED,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum SkillRevisionSource {
    #[serde(rename = "PROPOSAL")]
    PROPOSAL,
    #[serde(rename = "LEGACY_AGENTIC_SKILL")]
    LEGACYAGENTICSKILL,
    #[serde(rename = "LEGACY_SKILL_PACK")]
    LEGACYSKILLPACK,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillSourceRef {
    #[ts(type = "string")]
    pub sourceRef: String,
    #[ts(type = "string")]
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillCompatibility {
    #[ts(type = "string[]")]
    pub languages: Vec<String>,
    #[ts(type = "string[]")]
    pub frameworks: Vec<String>,
    #[ts(type = "string[]")]
    pub versions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillContentSections {
    #[ts(type = "string")]
    pub purpose: String,
    #[ts(type = "string[]")]
    pub bestPractices: Vec<String>,
    #[ts(type = "string[]")]
    pub antiPatterns: Vec<String>,
    #[ts(type = "string[]")]
    pub securityNotes: Vec<String>,
    #[ts(type = "string[]")]
    pub deprecations: Vec<String>,
    #[ts(type = "string[]")]
    pub verification: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillRevision {
    #[ts(type = "string")]
    pub revisionId: String,
    #[ts(type = "string")]
    pub skillId: String,
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub description: String,
    #[ts(type = "SkillRevisionStatus")]
    pub status: Box<SkillRevisionStatus>,
    #[ts(type = "SkillScope")]
    pub scope: Box<SkillScope>,
    #[ts(type = "string | null")]
    pub projectId: serde_json::Value,
    #[ts(type = "string | null")]
    pub requestId: serde_json::Value,
    #[ts(type = "string")]
    pub capability: String,
    #[ts(type = "string")]
    pub content: String,
    #[ts(type = "string")]
    pub contentSha256: String,
    #[ts(type = "SkillContentSections")]
    pub sections: Box<SkillContentSections>,
    #[ts(type = "SkillSourceRef[]")]
    pub sourceRefs: Vec<Box<SkillSourceRef>>,
    #[ts(type = "string")]
    pub provenance: String,
    #[ts(type = "string")]
    pub license: String,
    #[ts(type = "SkillCompatibility")]
    pub compatibility: Box<SkillCompatibility>,
    #[ts(type = "string")]
    pub reviewAfter: String,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string | null")]
    pub supersedesRevisionId: serde_json::Value,
    #[ts(type = "string | null")]
    pub ownerApprovedBy: serde_json::Value,
    #[ts(type = "string | null")]
    pub licenseReviewedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub licenseReviewedBy: serde_json::Value,
    #[ts(type = "string | null")]
    pub lastReviewedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub expiresAt: serde_json::Value,
    #[ts(type = "SkillRevisionSource")]
    pub sourceKind: Box<SkillRevisionSource>,
    #[ts(type = "string | null")]
    pub legacyId: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillUseRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub revisionId: String,
    #[ts(type = "string")]
    pub contentSha256: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string | null")]
    pub sessionId: serde_json::Value,
    #[ts(type = "string")]
    pub role: String,
    #[ts(type = "string")]
    pub outcome: String,
    #[ts(type = "boolean")]
    pub verified: bool,
    #[ts(type = "string")]
    pub evidence: String,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum SkillGapReason {
    #[serde(rename = "NO_ACTIVE_REVISION")]
    NOACTIVEREVISION,
    #[serde(rename = "STALE")]
    STALE,
    #[serde(rename = "LICENSE_NOT_REVIEWED")]
    LICENSENOTREVIEWED,
    #[serde(rename = "REVOKED")]
    REVOKED,
    #[serde(rename = "EXPIRED")]
    EXPIRED,
    #[serde(rename = "INCOMPATIBLE")]
    INCOMPATIBLE,
    #[serde(rename = "SCOPE_MISMATCH")]
    SCOPEMISMATCH,
    #[serde(rename = "UNLICENSED")]
    UNLICENSED,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillGapRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string | null")]
    pub requestId: serde_json::Value,
    #[ts(type = "string | null")]
    pub workUnitId: serde_json::Value,
    #[ts(type = "string")]
    pub role: String,
    #[ts(type = "string")]
    pub capability: String,
    #[ts(type = "string | null")]
    pub library: serde_json::Value,
    #[ts(type = "SkillGapReason")]
    pub reason: Box<SkillGapReason>,
    #[ts(type = "string[]")]
    pub candidateRevisionIds: Vec<String>,
    #[ts(type = "string[]")]
    pub pinnedLibraries: Vec<String>,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct KnowledgeGapRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string | null")]
    pub requestId: serde_json::Value,
    #[ts(type = "string | null")]
    pub workUnitId: serde_json::Value,
    #[ts(type = "string | null")]
    pub role: serde_json::Value,
    #[ts(type = "string")]
    pub library: String,
    #[ts(type = "string")]
    pub query: String,
    #[ts(type = "string[]")]
    pub reasons: Vec<String>,
    #[ts(type = "string | null")]
    pub manifestVersion: serde_json::Value,
    #[ts(type = "string[]")]
    pub evidenceRefs: Vec<String>,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct KnowledgeGap {
    #[ts(type = "string")]
    pub library: String,
    #[ts(type = "string")]
    pub query: String,
    #[ts(type = "string[]")]
    pub reasons: Vec<String>,
    #[ts(type = "string | null")]
    pub manifestVersion: serde_json::Value,
    #[ts(type = "string[]")]
    pub evidenceRefs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillRefreshRequestRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub target: String,
    #[ts(type = "string | null")]
    pub projectId: serde_json::Value,
    #[ts(type = "string | null")]
    pub supersedesRevisionId: serde_json::Value,
    #[ts(type = "string")]
    pub reason: String,
    #[ts(type = "string")]
    pub status: String,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticKnowledgeRevisionEntry {
    #[ts(type = "SkillRevision")]
    pub revision: Box<SkillRevision>,
    #[ts(type = "boolean")]
    pub stale: bool,
    #[ts(type = "boolean")]
    pub expired: bool,
    #[ts(type = "boolean")]
    pub licenseReviewed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticKnowledgeResponse {
    #[ts(type = "AgenticKnowledgePackRecord | null")]
    pub pack: serde_json::Value,
    #[ts(type = "AgenticKnowledgeRevisionEntry[]")]
    pub revisions: Vec<Box<AgenticKnowledgeRevisionEntry>>,
    #[ts(type = "SkillGapRecord[]")]
    pub skillGaps: Vec<Box<SkillGapRecord>>,
    #[ts(type = "KnowledgeGapRecord[]")]
    pub knowledgeGaps: Vec<Box<KnowledgeGapRecord>>,
    #[ts(
        type = "{manifests: string[]; libraries: {name: string; version: string | null; manifest: string;}[]; evidenceRefs: string[];} | null"
    )]
    pub inventory: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSkillRegistryEntry {
    #[ts(type = "SkillRevision")]
    pub revision: Box<SkillRevision>,
    #[ts(type = "boolean")]
    pub stale: bool,
    #[ts(type = "boolean")]
    pub expired: bool,
    #[ts(type = "boolean")]
    pub licenseReviewed: bool,
    #[ts(type = "SkillUseRecord[]")]
    pub uses: Vec<Box<SkillUseRecord>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSkillRegistryResponse {
    #[ts(type = "AgenticSkillRegistryEntry[]")]
    pub revisions: Vec<Box<AgenticSkillRegistryEntry>>,
    #[ts(type = "SkillGapRecord[]")]
    pub skillGaps: Vec<Box<SkillGapRecord>>,
    #[ts(type = "KnowledgeGapRecord[]")]
    pub knowledgeGaps: Vec<Box<KnowledgeGapRecord>>,
    #[ts(type = "SkillRefreshRequestRecord[]")]
    pub refreshRequests: Vec<Box<SkillRefreshRequestRecord>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSkillPolicyBounds {
    #[ts(type = "number")]
    pub maxPurposeChars: f64,
    #[ts(type = "number")]
    pub maxSectionEntries: f64,
    #[ts(type = "number")]
    pub maxEntryChars: f64,
    #[ts(type = "number")]
    pub maxSourceRefs: f64,
    #[ts(type = "number")]
    pub maxContentBytes: f64,
    #[ts(type = "number")]
    pub maxFreshnessDays: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSkillPolicy {
    #[ts(type = "string")]
    pub schema: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "AgenticSkillPolicyBounds")]
    pub bounds: AgenticSkillPolicyBounds,
    #[ts(type = "string[]")]
    pub allowedSections: Vec<String>,
    #[ts(type = "string[]")]
    pub allowedLicenses: Vec<String>,
    #[ts(type = "string[]")]
    pub deniedLicenses: Vec<String>,
    #[ts(type = "string[]")]
    pub allowedProvenance: Vec<String>,
    #[ts(type = "string[]")]
    pub forbiddenContentMarkers: Vec<String>,
    #[ts(type = "boolean")]
    pub detectSecrets: bool,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(optional = nullable, type = "number")]
    pub supersedesRevision: Option<f64>,
    #[ts(type = "string")]
    pub contentSha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum SkillPackState {
    #[serde(rename = "FRESH")]
    FRESH,
    #[serde(rename = "DUE")]
    DUE,
    #[serde(rename = "REFRESHABLE")]
    REFRESHABLE,
    #[serde(rename = "STALE")]
    STALE,
    #[serde(rename = "MISSING")]
    MISSING,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillRefreshPackStatus {
    #[ts(type = "string")]
    pub technology: String,
    #[ts(type = "SkillPackState")]
    pub state: Box<SkillPackState>,
    #[ts(type = "boolean")]
    pub blocking: bool,
    #[ts(type = "string | null")]
    pub revisionId: serde_json::Value,
    #[ts(type = "string | null")]
    pub skillId: serde_json::Value,
    #[ts(type = "SkillRevisionStatus | null")]
    pub status: serde_json::Value,
    #[ts(type = "SkillScope | null")]
    pub scope: serde_json::Value,
    #[ts(type = "string | null")]
    pub contentSha256: serde_json::Value,
    #[ts(type = "string | null")]
    pub reviewAfter: serde_json::Value,
    #[ts(type = "string | null")]
    pub license: serde_json::Value,
    #[ts(type = "boolean")]
    pub licenseReviewed: bool,
    #[ts(type = "string | null")]
    pub sourceCheckedAt: serde_json::Value,
    #[ts(type = "string")]
    pub reason: String,
    #[ts(type = "string | null")]
    pub supersedesRevisionId: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillRefreshReport {
    #[ts(type = "string")]
    pub startedAt: String,
    #[ts(type = "string")]
    pub finishedAt: String,
    #[ts(type = "number")]
    pub checked: f64,
    #[ts(type = "number")]
    pub projectsChecked: f64,
    #[ts(type = "number")]
    pub projectsSkipped: f64,
    #[ts(type = "number")]
    pub projectTotal: f64,
    #[ts(type = "string[]")]
    pub queued: Vec<String>,
    #[ts(type = "string[]")]
    pub refreshed: Vec<String>,
    #[ts(type = "string[]")]
    pub due: Vec<String>,
    #[ts(type = "string[]")]
    pub blocked: Vec<String>,
    #[ts(type = "string[]")]
    pub failed: Vec<String>,
    #[ts(type = "boolean")]
    pub ok: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillRefreshStatus {
    #[ts(type = "boolean")]
    pub running: bool,
    #[ts(type = "number")]
    pub intervalSeconds: f64,
    #[ts(type = "string | null")]
    pub lastRunAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub nextRunAt: serde_json::Value,
    #[ts(type = "SkillRefreshReport | null")]
    pub lastOutcome: serde_json::Value,
    #[ts(type = "string | null")]
    pub lastError: serde_json::Value,
    #[ts(type = "SkillRefreshPackStatus[]")]
    pub packs: Vec<Box<SkillRefreshPackStatus>>,
    #[ts(type = "number")]
    pub due: f64,
    #[ts(type = "number")]
    pub blocked: f64,
    #[ts(type = "boolean")]
    pub truncated: bool,
    #[ts(type = "number")]
    pub projectOffset: f64,
    #[ts(type = "number")]
    pub projectsChecked: f64,
    #[ts(type = "number")]
    pub projectsSkipped: f64,
    #[ts(type = "number")]
    pub projectTotal: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSpecBoard {
    #[ts(type = "string[]")]
    pub columns: Vec<String>,
    #[ts(type = "AgenticSpecBoardCard[]")]
    pub specs: Vec<Box<AgenticSpecBoardCard>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionPolicyRequest {
    #[ts(type = "string")]
    pub execution_profile_id: String,
    #[ts(type = "number")]
    pub expected_revision: f64,
    #[ts(type = "string")]
    pub expected_revision_hash: String,
    #[ts(type = "string")]
    pub project_config_hash: String,
    #[ts(type = "true")]
    pub acknowledge: bool,
    #[ts(type = "string")]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionPolicyGrant {
    #[ts(type = "string")]
    pub delegation_id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub principal_id: String,
    #[ts(type = "string")]
    pub profile_id: String,
    #[ts(type = "string")]
    pub profile_revision_id: String,
    #[ts(type = "number")]
    pub profile_revision: f64,
    #[ts(type = "string")]
    pub profile_hash: String,
    #[ts(type = "string")]
    pub project_config_hash: String,
    #[ts(type = "boolean")]
    pub acknowledged: bool,
    #[ts(type = "boolean")]
    pub autonomous: bool,
    #[ts(type = "string")]
    pub idempotency_key: String,
    #[ts(type = "string")]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionPolicyResult {
    #[ts(type = "ExecutionPolicyGrant")]
    pub grant: Box<ExecutionPolicyGrant>,
    #[ts(type = "StandingDelegationV2")]
    pub delegation: Box<StandingDelegationV2>,
    #[ts(type = "{delegation_id: string; requests: number; sessions: number; attempts: number;}")]
    pub usage: serde_json::Value,
    #[ts(type = "boolean")]
    pub replayed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct NewCampaignRequest {
    #[ts(type = "string")]
    pub action_id: String,
    #[ts(type = "string")]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct NewCampaignAuthorization {
    #[ts(type = "string")]
    pub authorizationId: String,
    #[ts(type = "string")]
    pub riskClass: String,
    #[ts(type = "string")]
    pub executionMode: String,
    #[ts(type = "string")]
    pub actor: String,
    #[ts(type = "string")]
    pub rationale: String,
    #[ts(type = "string[]")]
    pub authorizedPaths: Vec<String>,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub providerMode: String,
    #[ts(type = "string")]
    pub delegationId: String,
    #[ts(type = "string[]")]
    pub allowedTools: Vec<String>,
    #[ts(type = "ExecutionOperationLimits")]
    pub operations: Box<ExecutionOperationLimits>,
    #[ts(type = "ExecutionProgressPolicy")]
    pub progress: Box<ExecutionProgressPolicy>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct StartLeadCampaignResult {
    #[ts(type = "Campaign")]
    pub campaign: Box<Campaign>,
    #[ts(type = "Run")]
    pub run: Box<Run>,
    #[ts(type = "Attempt")]
    pub attempt: Box<Attempt>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ApproveLeadRequestInput {
    #[ts(type = "string")]
    pub expected_request_hash: String,
    #[ts(type = "string")]
    pub expected_plan_hash: String,
    #[ts(type = "string")]
    pub expected_spec_sha256: String,
    #[ts(type = "string")]
    pub expected_config_hash: String,
    #[ts(type = "string")]
    pub expected_delegation_hash: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub profile_revision_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub profile_hash: Option<String>,
    #[ts(type = "string")]
    pub rationale: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "NewCampaignAuthorization")]
    pub provider_authorization: Option<Box<NewCampaignAuthorization>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ProviderDiscoveryStatus {
    #[serde(rename = "AVAILABLE")]
    AVAILABLE,
    #[serde(rename = "ENDPOINT_UNSUPPORTED")]
    ENDPOINTUNSUPPORTED,
    #[serde(rename = "CREDENTIAL_REJECTED")]
    CREDENTIALREJECTED,
    #[serde(rename = "UNREACHABLE")]
    UNREACHABLE,
    #[serde(rename = "INVALID_RESPONSE")]
    INVALIDRESPONSE,
    #[serde(rename = "UNSUPPORTED")]
    UNSUPPORTED,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(type = "string")]
pub struct ProviderCatalogSource(pub serde_json::Value);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ProviderCredentialSignal {
    #[serde(rename = "NOT_OBSERVED")]
    NOTOBSERVED,
    #[serde(rename = "NOT_PROVIDED")]
    NOTPROVIDED,
    #[serde(rename = "REJECTED")]
    REJECTED,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderCatalogSnapshot {
    #[ts(type = "ProviderCatalogSource")]
    pub source: Box<ProviderCatalogSource>,
    #[ts(type = "string[]")]
    pub models: Vec<String>,
    #[ts(type = "string")]
    pub observedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderModelCatalogEntry {
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "ProviderDiscoveryStatus")]
    pub status: Box<ProviderDiscoveryStatus>,
    #[ts(type = "ProviderCatalogSource")]
    pub source: Box<ProviderCatalogSource>,
    #[ts(type = "string | null")]
    pub catalogUrl: serde_json::Value,
    #[ts(type = "string[]")]
    pub models: Vec<String>,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "string")]
    pub discoveredAt: String,
    #[ts(type = "ProviderCredentialSignal")]
    pub credentialSignal: Box<ProviderCredentialSignal>,
    #[ts(type = "ProviderCatalogSnapshot | null")]
    pub lastKnown: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderCredentialObservation {
    #[ts(type = "\"CONFIGURED\" | \"NOT_CONFIGURED\"")]
    pub presence: serde_json::Value,
    #[ts(type = "\"NOT_OBSERVED\" | \"NOT_PROVIDED\" | \"REJECTED\"")]
    pub validation: serde_json::Value,
    #[ts(type = "string")]
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderInferenceObservation {
    #[ts(type = "\"NOT_TESTED\"")]
    pub status: String,
    #[ts(type = "string")]
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderModelDiscovery {
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "ProviderDiscoveryStatus")]
    pub status: Box<ProviderDiscoveryStatus>,
    #[ts(type = "ProviderCatalogSource")]
    pub source: Box<ProviderCatalogSource>,
    #[ts(type = "string | null")]
    pub catalogUrl: serde_json::Value,
    #[ts(type = "string[]")]
    pub models: Vec<String>,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "string")]
    pub discoveredAt: String,
    #[ts(type = "ProviderCredentialSignal")]
    pub credentialSignal: Box<ProviderCredentialSignal>,
    #[ts(type = "ProviderCatalogSnapshot | null")]
    pub lastKnown: serde_json::Value,
    #[ts(type = "string")]
    pub adapter: String,
    #[ts(type = "ProviderCredentialObservation")]
    pub credential: Box<ProviderCredentialObservation>,
    #[ts(type = "ProviderInferenceObservation")]
    pub inference: Box<ProviderInferenceObservation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderView {
    #[ts(type = "string")]
    pub provider: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub adapter: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub kind: Option<String>,
    #[ts(type = "string")]
    pub displayName: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub defaultModel: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub defaultBaseUrl: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub authModes: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub chatgptOauth: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub status: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub note: Option<String>,
    #[ts(type = "boolean")]
    pub configured: bool,
    #[ts(type = "boolean")]
    pub enabled: bool,
    #[ts(type = "boolean")]
    pub isDefault: bool,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub baseUrl: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub credentialFingerprint: Option<String>,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub updatedAt: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "ProviderModelCatalogEntry | null")]
    pub modelDiscovery: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub maxInputTokens: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub maxOutputTokens: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub leadOutputTokens: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub leadRetryOutputTokens: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct UpdateProviderRequest {
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub baseUrl: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub credential: Option<String>,
    #[ts(type = "boolean")]
    pub enabled: bool,
    #[ts(type = "boolean")]
    pub isDefault: bool,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub maxInputTokens: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub maxOutputTokens: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderTestResult {
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "ProviderDiscoveryStatus")]
    pub status: Box<ProviderDiscoveryStatus>,
    #[ts(type = "ProviderCatalogSource")]
    pub source: Box<ProviderCatalogSource>,
    #[ts(type = "string | null")]
    pub catalogUrl: serde_json::Value,
    #[ts(type = "string[]")]
    pub models: Vec<String>,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "string")]
    pub discoveredAt: String,
    #[ts(type = "ProviderCredentialSignal")]
    pub credentialSignal: Box<ProviderCredentialSignal>,
    #[ts(type = "ProviderCatalogSnapshot | null")]
    pub lastKnown: serde_json::Value,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "boolean")]
    pub modelAvailable: bool,
    #[ts(type = "ProviderCredentialObservation")]
    pub credential: Box<ProviderCredentialObservation>,
    #[ts(type = "ProviderInferenceObservation")]
    pub inference: Box<ProviderInferenceObservation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderAudit {
    #[ts(type = "string")]
    pub auditId: String,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub action: String,
    #[ts(type = "string")]
    pub actor: String,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ExecutionProfileCategory {
    #[serde(rename = "BUDGET")]
    BUDGET,
    #[serde(rename = "BALANCED")]
    BALANCED,
    #[serde(rename = "QUALITY")]
    QUALITY,
    #[serde(rename = "CUSTOM")]
    CUSTOM,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionReviewPolicy {
    #[ts(type = "ReviewerMode")]
    pub minimumMode: serde_json::Value,
    #[ts(type = "ReviewerSpecialization[]")]
    pub requiredSpecializations: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ExecutionRiskClass {
    #[serde(rename = "R0")]
    R0,
    #[serde(rename = "R1")]
    R1,
    #[serde(rename = "R2")]
    R2,
    #[serde(rename = "R3")]
    R3,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionOperationLimits {
    #[ts(type = "number")]
    pub modelRequestTimeoutSecs: f64,
    #[ts(type = "number")]
    pub toolCallTimeoutSecs: f64,
    #[ts(type = "number")]
    pub maxRequestBytes: f64,
    #[ts(type = "number")]
    pub maxResponseBytes: f64,
    #[ts(type = "number")]
    pub maxGenerationTokens: f64,
    #[ts(type = "number")]
    pub maxInFlightOperations: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionAutonomyPolicy {
    #[ts(type = "boolean")]
    pub enabled: bool,
    #[ts(type = "[number, number, number, number]")]
    pub repairPointBudgets: serde_json::Value,
    #[ts(type = "[number, number, number, number]")]
    pub repairCycleBudgets: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionProgressPolicy {
    #[ts(type = "boolean")]
    pub enabled: bool,
    #[ts(type = "number")]
    pub identicalFailureThreshold: f64,
    #[ts(type = "number")]
    pub noDeltaThreshold: f64,
    #[ts(type = "ExecutionProgressAction")]
    pub action: Box<ExecutionProgressAction>,
    #[serde(default)]
    #[ts(optional = nullable, type = "ExecutionAutonomyPolicy")]
    pub autonomy: Option<Box<ExecutionAutonomyPolicy>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionAutoStartPolicy {
    #[ts(type = "boolean")]
    pub enabled: bool,
    #[ts(type = "ExecutionRiskClass[]")]
    pub riskClasses: Vec<Box<ExecutionRiskClass>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionProfile {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub revisionId: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub schemaVersion: Option<f64>,
    #[ts(type = "string")]
    pub contentHash: String,
    #[ts(type = "boolean")]
    pub globalDefault: bool,
    #[ts(type = "string[]")]
    pub projectDefaults: Vec<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub executable: Option<bool>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub warnings: Option<Vec<String>>,
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub description: String,
    #[ts(type = "ExecutionProfileCategory")]
    pub category: Box<ExecutionProfileCategory>,
    #[ts(type = "ExecutionOperationLimits")]
    pub operations: Box<ExecutionOperationLimits>,
    #[ts(type = "ExecutionProgressPolicy")]
    pub progress: Box<ExecutionProgressPolicy>,
    #[ts(type = "ExecutionAutoStartPolicy")]
    pub autoStart: Box<ExecutionAutoStartPolicy>,
    #[serde(default)]
    #[ts(optional = nullable, type = "ExecutionReviewPolicy | null")]
    pub reviewPolicy: Option<serde_json::Value>,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionProfileList {
    #[ts(type = "ExecutionProfile[]")]
    pub profiles: Vec<Box<ExecutionProfile>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionProfileWrite {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub description: String,
    #[ts(type = "ExecutionProfileCategory")]
    pub category: Box<ExecutionProfileCategory>,
    #[ts(type = "ExecutionOperationLimits")]
    pub operations: Box<ExecutionOperationLimits>,
    #[ts(type = "ExecutionProgressPolicy")]
    pub progress: Box<ExecutionProgressPolicy>,
    #[ts(type = "{enabled: boolean; risk_classes: ExecutionRiskClass[];}")]
    pub auto_start: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "ExecutionReviewPolicy")]
    pub review_policy: Option<Box<ExecutionReviewPolicy>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct UpdateExecutionProfileRequest {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub description: String,
    #[ts(type = "ExecutionProfileCategory")]
    pub category: Box<ExecutionProfileCategory>,
    #[ts(type = "ExecutionOperationLimits")]
    pub operations: Box<ExecutionOperationLimits>,
    #[ts(type = "ExecutionProgressPolicy")]
    pub progress: Box<ExecutionProgressPolicy>,
    #[ts(type = "{enabled: boolean; risk_classes: ExecutionRiskClass[];}")]
    pub auto_start: serde_json::Value,
    #[ts(type = "number")]
    pub expected_revision: f64,
    #[serde(default)]
    #[ts(optional = nullable, type = "ExecutionReviewPolicy")]
    pub review_policy: Option<Box<ExecutionReviewPolicy>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionProfileDefaultRequest {
    #[ts(type = "\"global\" | \"project\"")]
    pub scope: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub project_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ExecutionProfileDefaultBinding {
    #[ts(type = "string")]
    pub profileId: String,
    #[ts(type = "\"global\" | \"project\"")]
    pub scope: serde_json::Value,
    #[ts(type = "string | null")]
    pub projectId: serde_json::Value,
    #[ts(type = "string")]
    pub revisionId: String,
    #[ts(type = "number")]
    pub revision: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ResolvedExecutionProfile {
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string")]
    pub profileId: String,
    #[ts(type = "string")]
    pub revisionId: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub contentHash: String,
    #[ts(type = "\"PROJECT_DEFAULT\" | \"GLOBAL_DEFAULT\"")]
    pub source: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct NewDelegationRequest {
    #[ts(
        type = "{id: string; principalId: string; auditId: string; projectId: string; revision: number; contentHash: string; objectiveClasses: string[]; allowedPaths: string[]; capabilities: string[]; riskClasses: string[]; autonomousStart: boolean; autonomousRiskClasses: string[]; route: ProviderRoute; maxAttempts: number; maxTimeoutSecs: number; maxRepairCycles: number; maxWallClockSecs: number; maxParallel: number; maxSessions: number; maxRequests: number; maxCumulativeSessions: number; maxCumulativeAttempts: number; expiresAt: string;}"
    )]
    pub delegation: serde_json::Value,
    #[ts(type = "string")]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DelegationDetail {
    #[ts(type = "StandingDelegation | StandingDelegationV2")]
    pub delegation: serde_json::Value,
    #[ts(type = "DelegationUsage")]
    pub usage: Box<DelegationUsage>,
    #[ts(type = "1 | 2")]
    pub schemaVersion: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "true")]
    pub historical: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubConnection {
    #[ts(type = "boolean")]
    pub configured: bool,
    #[ts(type = "boolean")]
    pub enabled: bool,
    #[ts(type = "string | null")]
    pub login: serde_json::Value,
    #[ts(type = "string[]")]
    pub scopes: Vec<String>,
    #[ts(type = "boolean")]
    pub scopes_reported: bool,
    #[ts(type = "string")]
    pub credential_fingerprint: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string | null")]
    pub verified_at: serde_json::Value,
    #[ts(type = "string | null")]
    pub revoked_at: serde_json::Value,
    #[ts(type = "string | null")]
    pub updated_at: serde_json::Value,
    #[ts(type = "string")]
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubConnectionAuditEntry {
    #[ts(type = "string")]
    pub audit_id: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub action: String,
    #[ts(type = "string")]
    pub actor: String,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "string")]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubConnectionState {
    #[ts(type = "GitHubConnection")]
    pub connection: Box<GitHubConnection>,
    #[ts(type = "GitHubConnectionAuditEntry[]")]
    pub audit: Vec<Box<GitHubConnectionAuditEntry>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubRepository {
    #[ts(type = "number | null")]
    pub id: serde_json::Value,
    #[ts(type = "string")]
    pub full_name: String,
    #[ts(type = "boolean")]
    pub private: bool,
    #[ts(type = "string")]
    pub default_branch: String,
    #[ts(type = "string")]
    pub html_url: String,
    #[ts(type = "string | null")]
    pub pushed_at: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "GitHubRepositoryPermissions | null")]
    pub permissions: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubRepositoryList {
    #[ts(type = "GitHubRepository[]")]
    pub repositories: Vec<Box<GitHubRepository>>,
    #[ts(type = "string")]
    pub fetched_at: String,
    #[ts(type = "boolean")]
    pub rate_limited: bool,
    #[ts(type = "string | null")]
    pub next_allowed_at: serde_json::Value,
    #[ts(type = "string")]
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectGitHubBinding {
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub owner: String,
    #[ts(type = "string")]
    pub repo: String,
    #[ts(type = "string")]
    pub repo_full_name: String,
    #[ts(type = "string")]
    pub default_branch: String,
    #[ts(type = "number | null")]
    pub repository_github_id: serde_json::Value,
    #[ts(type = "string")]
    pub bound_at: String,
    #[ts(type = "string")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubSyncState {
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub repo_full_name: String,
    #[ts(
        type = "\"NEVER_SYNCED\" | \"OK\" | \"STALE\" | \"RATE_LIMITED\" | \"DENIED\" | \"NOT_FOUND\" | \"ERROR\" | \"REVOKED\""
    )]
    pub status: serde_json::Value,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "string | null")]
    pub etag: serde_json::Value,
    #[ts(type = "string | null")]
    pub last_synced_at: serde_json::Value,
    #[ts(type = "string | null")]
    pub last_attempt_at: serde_json::Value,
    #[ts(type = "string | null")]
    pub next_allowed_at: serde_json::Value,
    #[ts(type = "number | null")]
    pub last_status_code: serde_json::Value,
    #[ts(type = "number")]
    pub fetched: f64,
    #[ts(type = "number")]
    pub created: f64,
    #[ts(type = "number")]
    pub updated: f64,
    #[ts(type = "number")]
    pub removed: f64,
    #[ts(type = "number")]
    pub total_known: f64,
    #[ts(type = "boolean")]
    pub truncated: bool,
    #[ts(type = "boolean")]
    pub stale: bool,
    #[ts(type = "string")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubLabel {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string | null")]
    pub color: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubIssueSummary {
    #[ts(type = "number")]
    pub number: f64,
    #[ts(type = "number")]
    pub github_id: f64,
    #[ts(type = "string")]
    pub title: String,
    #[ts(type = "\"open\" | \"closed\"")]
    pub state: serde_json::Value,
    #[ts(type = "string | null")]
    pub state_reason: serde_json::Value,
    #[ts(type = "GitHubLabel[]")]
    pub labels: Vec<Box<GitHubLabel>>,
    #[ts(type = "string | null")]
    pub author: serde_json::Value,
    #[ts(type = "number | null")]
    pub author_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub author_association: serde_json::Value,
    #[ts(type = "string")]
    pub html_url: String,
    #[ts(type = "number")]
    pub comments: f64,
    #[ts(type = "string")]
    pub created_at: String,
    #[ts(type = "string")]
    pub updated_at: String,
    #[ts(type = "string | null")]
    pub closed_at: serde_json::Value,
    #[ts(type = "string")]
    pub synced_at: String,
    #[ts(type = "string")]
    pub content_hash: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "IssueLinkSummary | null")]
    pub issueLink: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubIssueDetail {
    #[ts(type = "number")]
    pub number: f64,
    #[ts(type = "number")]
    pub github_id: f64,
    #[ts(type = "string")]
    pub title: String,
    #[ts(type = "\"open\" | \"closed\"")]
    pub state: serde_json::Value,
    #[ts(type = "string | null")]
    pub state_reason: serde_json::Value,
    #[ts(type = "GitHubLabel[]")]
    pub labels: Vec<Box<GitHubLabel>>,
    #[ts(type = "string | null")]
    pub author: serde_json::Value,
    #[ts(type = "number | null")]
    pub author_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub author_association: serde_json::Value,
    #[ts(type = "string")]
    pub html_url: String,
    #[ts(type = "number")]
    pub comments: f64,
    #[ts(type = "string")]
    pub created_at: String,
    #[ts(type = "string")]
    pub updated_at: String,
    #[ts(type = "string | null")]
    pub closed_at: serde_json::Value,
    #[ts(type = "string")]
    pub synced_at: String,
    #[ts(type = "string")]
    pub content_hash: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "IssueLinkSummary | null")]
    pub issueLink: Option<serde_json::Value>,
    #[ts(type = "string")]
    pub body: String,
    #[ts(type = "boolean")]
    pub body_truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubIssueList {
    #[ts(type = "GitHubIssueSummary[]")]
    pub items: Vec<Box<GitHubIssueSummary>>,
    #[ts(type = "number")]
    pub total: f64,
    #[ts(type = "number")]
    pub limit: f64,
    #[ts(type = "number")]
    pub offset: f64,
    #[ts(type = "string | null")]
    pub synced_at: serde_json::Value,
    #[ts(type = "boolean")]
    pub stale: bool,
    #[ts(type = "\"UNBOUND\" | GitHubSyncState[\"status\"]")]
    pub sync_status: serde_json::Value,
    #[ts(type = "string | null")]
    pub last_error: serde_json::Value,
    #[ts(type = "string | null")]
    pub next_allowed_at: serde_json::Value,
    #[ts(type = "boolean")]
    pub truncated: bool,
    #[ts(type = "ProjectGitHubBinding | null")]
    pub binding: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GitHubIssueFilters {
    #[serde(default)]
    #[ts(optional = nullable, type = "\"all\" | \"open\" | \"closed\"")]
    pub state: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub label: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub query: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub limit: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub offset: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectGitHubBindingResult {
    #[ts(type = "ProjectGitHubBinding")]
    pub binding: Box<ProjectGitHubBinding>,
    #[ts(type = "GitHubSyncState | null")]
    pub sync_state: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueIntakePolicy {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "boolean")]
    pub enabled: bool,
    #[ts(type = "string")]
    pub repository_full_name: String,
    #[ts(type = "number | null")]
    pub repository_github_id: serde_json::Value,
    #[ts(type = "number")]
    pub connection_revision: f64,
    #[ts(type = "string[]")]
    pub required_labels: Vec<String>,
    #[ts(type = "string[]")]
    pub excluded_labels: Vec<String>,
    #[ts(type = "number[]")]
    pub author_ids: Vec<f64>,
    #[ts(type = "string[]")]
    pub author_associations: Vec<String>,
    #[ts(type = "string")]
    pub profile_id: String,
    #[ts(type = "string")]
    pub profile_revision_id: String,
    #[ts(type = "number")]
    pub profile_revision: f64,
    #[ts(type = "string")]
    pub profile_hash: String,
    #[ts(type = "string")]
    pub project_config_hash: String,
    #[ts(type = "string[]")]
    pub allowed_paths: Vec<String>,
    #[ts(type = "string[]")]
    pub capabilities: Vec<String>,
    #[ts(type = "\"R0\"")]
    pub max_risk_class: String,
    #[ts(type = "number")]
    pub max_issues: f64,
    #[ts(type = "number")]
    pub max_concurrent: f64,
    #[ts(type = "number")]
    pub max_cost_micros_per_issue: f64,
    #[ts(type = "number")]
    pub max_total_cost_micros: f64,
    #[ts(type = "number")]
    pub max_attempts: f64,
    #[ts(type = "number")]
    pub max_sessions: f64,
    #[ts(type = "number")]
    pub max_turns: f64,
    #[ts(type = "number")]
    pub max_wall_clock_secs: f64,
    #[ts(type = "string")]
    pub expires_at: String,
    #[ts(type = "boolean")]
    pub acknowledged: bool,
    #[ts(type = "string")]
    pub principal_id: String,
    #[ts(type = "string | null")]
    pub principal_label: serde_json::Value,
    #[ts(type = "string")]
    pub reason: String,
    #[ts(type = "string")]
    pub content_hash: String,
    #[ts(type = "string")]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueIntakeEligibility {
    #[ts(type = "boolean")]
    pub eligible: bool,
    #[ts(type = "string[]")]
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueIntakeBatchItem {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub batch_id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub repository_full_name: String,
    #[ts(type = "number")]
    pub repository_github_id: f64,
    #[ts(type = "number")]
    pub issue_number: f64,
    #[ts(type = "number")]
    pub github_issue_id: f64,
    #[ts(type = "string")]
    pub content_hash: String,
    #[ts(type = "string")]
    pub issue_updated_at: String,
    #[ts(type = "string | null")]
    pub author_login: serde_json::Value,
    #[ts(type = "number | null")]
    pub author_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub author_association: serde_json::Value,
    #[ts(type = "string[]")]
    pub labels: Vec<String>,
    #[ts(type = "\"PENDING\" | \"RECONCILED\" | \"INELIGIBLE\" | \"STALE\" | \"REVOKED\"")]
    pub state: serde_json::Value,
    #[ts(type = "string[]")]
    pub eligibility_reasons: Vec<String>,
    #[ts(type = "number")]
    pub reserved_cost_micros: f64,
    #[ts(type = "string | null")]
    pub intake_request_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub queue_item_id: serde_json::Value,
    #[ts(type = "string")]
    pub created_at: String,
    #[ts(type = "string")]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueIntakeBatch {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub policy_id: String,
    #[ts(type = "number")]
    pub policy_revision: f64,
    #[ts(type = "string")]
    pub policy_hash: String,
    #[ts(type = "string")]
    pub delegation_id: String,
    #[ts(type = "string")]
    pub repository_full_name: String,
    #[ts(type = "number")]
    pub repository_github_id: f64,
    #[ts(type = "number")]
    pub connection_revision: f64,
    #[ts(type = "string")]
    pub profile_id: String,
    #[ts(type = "string")]
    pub profile_revision_id: String,
    #[ts(type = "number")]
    pub profile_revision: f64,
    #[ts(type = "string")]
    pub profile_hash: String,
    #[ts(type = "string")]
    pub project_config_hash: String,
    #[ts(type = "number")]
    pub max_issues: f64,
    #[ts(type = "number")]
    pub max_concurrent: f64,
    #[ts(type = "number")]
    pub max_cost_micros_per_issue: f64,
    #[ts(type = "number")]
    pub max_total_cost_micros: f64,
    #[ts(type = "number")]
    pub reserved_cost_micros: f64,
    #[ts(type = "number")]
    pub reserved_issues: f64,
    #[ts(type = "\"ACTIVE\" | \"REVOKED\" | \"EXPIRED\" | \"EXHAUSTED\"")]
    pub status: serde_json::Value,
    #[ts(type = "boolean")]
    pub acknowledged: bool,
    #[ts(type = "string")]
    pub principal_id: String,
    #[ts(type = "string | null")]
    pub principal_label: serde_json::Value,
    #[ts(type = "string")]
    pub reason: String,
    #[ts(type = "string")]
    pub idempotency_key: String,
    #[ts(type = "string")]
    pub batch_hash: String,
    #[ts(type = "string")]
    pub expires_at: String,
    #[ts(type = "string")]
    pub created_at: String,
    #[ts(type = "string")]
    pub updated_at: String,
    #[ts(type = "string | null")]
    pub revoked_at: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueIntakeQueueItem {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string")]
    pub batch_id: String,
    #[ts(type = "string")]
    pub batch_item_id: String,
    #[ts(type = "string")]
    pub repository_full_name: String,
    #[ts(type = "number")]
    pub repository_github_id: f64,
    #[ts(type = "number")]
    pub issue_number: f64,
    #[ts(type = "number")]
    pub github_issue_id: f64,
    #[ts(type = "string")]
    pub content_hash: String,
    #[ts(type = "number")]
    pub connection_revision: f64,
    #[ts(type = "number")]
    pub policy_revision: f64,
    #[ts(
        type = "\"PENDING\" | \"LEASED\" | \"RECONCILED\" | \"BLOCKED\" | \"STALE\" | \"INELIGIBLE\" | \"REVOKED\""
    )]
    pub status: serde_json::Value,
    #[ts(type = "string | null")]
    pub lease_token: serde_json::Value,
    #[ts(type = "string | null")]
    pub lease_expires_at: serde_json::Value,
    #[ts(type = "number")]
    pub attempts: f64,
    #[ts(type = "number")]
    pub max_attempts: f64,
    #[ts(type = "string | null")]
    pub next_attempt_at: serde_json::Value,
    #[ts(type = "string | null")]
    pub reason: serde_json::Value,
    #[ts(type = "string[]")]
    pub reasons: Vec<String>,
    #[ts(type = "string | null")]
    pub intake_request_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub lead_request_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub action_id: serde_json::Value,
    #[ts(type = "string")]
    pub created_at: String,
    #[ts(type = "string")]
    pub updated_at: String,
    #[ts(type = "string | null")]
    pub completed_at: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueIntakeBatchState {
    #[ts(type = "IssueIntakeBatch")]
    pub batch: Box<IssueIntakeBatch>,
    #[ts(
        type = "Array<{item: IssueIntakeBatchItem; current_eligibility: IssueIntakeEligibility | null;}>"
    )]
    pub items: Vec<serde_json::Value>,
    #[ts(type = "number")]
    pub remaining_issues: f64,
    #[ts(type = "number")]
    pub remaining_cost_micros: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueIntakeDispatchResult {
    #[ts(
        type = "\"RECONCILED\" | \"STALE\" | \"INELIGIBLE\" | \"BLOCKED\" | \"REVOKED\" | \"EXPIRED\" | \"IDLE\""
    )]
    pub status: serde_json::Value,
    #[ts(type = "string[]")]
    pub reasons: Vec<String>,
    #[ts(type = "IssueIntakeQueueItem")]
    pub queue: Box<IssueIntakeQueueItem>,
    #[ts(
        type = "{id: string; lead_request_id: string; action_id: string; objective: string;} | null"
    )]
    pub intake: serde_json::Value,
    #[ts(type = "false")]
    pub campaign_started: bool,
    #[ts(type = "0")]
    pub provider_calls: f64,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueIntakeAuditEntry {
    #[ts(type = "string")]
    pub audit_id: String,
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "string | null")]
    pub policy_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub batch_id: serde_json::Value,
    #[ts(type = "string | null")]
    pub queue_item_id: serde_json::Value,
    #[ts(type = "string")]
    pub action: String,
    #[ts(type = "string")]
    pub actor: String,
    #[ts(type = "string")]
    pub principal_id: String,
    #[ts(type = "string")]
    pub reason: String,
    #[ts(type = "string")]
    pub detail: String,
    #[ts(type = "string")]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueIntakeState {
    #[ts(type = "string")]
    pub project_id: String,
    #[ts(type = "boolean")]
    pub enabled: bool,
    #[ts(type = "IssueIntakePolicy | null")]
    pub policy: serde_json::Value,
    #[ts(type = "IssueIntakePolicy[]")]
    pub policy_history: Vec<Box<IssueIntakePolicy>>,
    #[ts(type = "IssueIntakeBatchState[]")]
    pub batches: Vec<Box<IssueIntakeBatchState>>,
    #[ts(type = "IssueIntakeQueueItem[]")]
    pub queue: Vec<Box<IssueIntakeQueueItem>>,
    #[ts(type = "IssueIntakeAuditEntry[]")]
    pub audit: Vec<Box<IssueIntakeAuditEntry>>,
    #[ts(type = "ProjectGitHubBinding | null")]
    pub binding: serde_json::Value,
    #[ts(type = "boolean")]
    pub connection_enabled: bool,
    #[ts(type = "number | null")]
    pub connection_revision: serde_json::Value,
    #[ts(
        type = "{max_batch_issues: number; max_concurrent: number; max_queue_attempts: number; queue_lease_seconds: number; autonomous_start: false; campaign_start: false; provider_calls: false;}"
    )]
    pub limits: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueIntakePolicyRequest {
    #[ts(type = "string")]
    pub repository_full_name: String,
    #[ts(type = "number")]
    pub repository_github_id: f64,
    #[ts(type = "string[]")]
    pub required_labels: Vec<String>,
    #[ts(type = "string[]")]
    pub excluded_labels: Vec<String>,
    #[ts(type = "number[]")]
    pub author_ids: Vec<f64>,
    #[ts(type = "string[]")]
    pub author_associations: Vec<String>,
    #[ts(type = "string")]
    pub execution_profile_id: String,
    #[ts(type = "string")]
    pub profile_revision_id: String,
    #[ts(type = "number")]
    pub profile_revision: f64,
    #[ts(type = "string")]
    pub profile_hash: String,
    #[ts(type = "string")]
    pub project_config_hash: String,
    #[ts(type = "string[]")]
    pub allowed_paths: Vec<String>,
    #[ts(type = "string[]")]
    pub capabilities: Vec<String>,
    #[ts(type = "number")]
    pub max_issues: f64,
    #[ts(type = "number")]
    pub max_concurrent: f64,
    #[ts(type = "string")]
    pub expires_at: String,
    #[ts(type = "boolean")]
    pub acknowledge: bool,
    #[ts(type = "string")]
    pub reason: String,
    #[ts(type = "string")]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct IssueIntakeBatchRequest {
    #[ts(type = "string")]
    pub policy_id: String,
    #[ts(type = "number")]
    pub expected_policy_revision: f64,
    #[ts(type = "string")]
    pub expected_policy_hash: String,
    #[ts(
        type = "Array<{number: number; github_issue_id: number; content_hash: string; updated_at: string;}>"
    )]
    pub items: Vec<serde_json::Value>,
    #[ts(type = "string")]
    pub expires_at: String,
    #[ts(type = "boolean")]
    pub acknowledge: bool,
    #[ts(type = "string")]
    pub reason: String,
    #[ts(type = "string")]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgentCapabilityProbeAuthorization {
    #[ts(type = "string")]
    pub authorizationId: String,
    #[ts(type = "number")]
    pub maxCalls: f64,
    #[ts(type = "number")]
    pub maxInputTokens: f64,
    #[ts(type = "number")]
    pub maxOutputTokens: f64,
    #[ts(type = "number")]
    pub maxCostMicros: f64,
    #[ts(type = "string")]
    pub issuedAt: String,
    #[ts(type = "string")]
    pub expiresAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgentCapabilityProbeResult {
    #[ts(type = "AgentCapabilityProbeView")]
    pub probe: serde_json::Value,
    #[ts(type = "AgentModelCapabilities")]
    pub capability: serde_json::Value,
    #[ts(type = "AgentCapabilityProbeAuthorization")]
    pub authorization: Box<AgentCapabilityProbeAuthorization>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AccessStatus {
    #[ts(type = "{status: string;}")]
    pub local: serde_json::Value,
    #[ts(
        type = "{enabled: boolean; status: string; httpsEndpoint: string | null; error: string | null;}"
    )]
    pub tailscale: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSkillAdoption {
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub skillId: String,
    #[ts(type = "string")]
    pub role: String,
    #[ts(type = "string")]
    pub adoptedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AgenticSkillRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string | null")]
    pub requestId: serde_json::Value,
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "\"RUN\" | \"PROJECT\" | \"GLOBAL\"")]
    pub scope: serde_json::Value,
    #[ts(type = "\"CANDIDATE\" | \"ACTIVE\" | \"PROMOTION_READY\" | \"REVOKED\" | \"EXPIRED\"")]
    pub status: serde_json::Value,
    #[ts(type = "string")]
    pub manifestJson: String,
    #[ts(type = "string")]
    pub manifestSha256: String,
    #[ts(type = "string")]
    pub provenance: String,
    #[ts(type = "string")]
    pub license: String,
    #[ts(type = "string | null")]
    pub licenseReviewedAt: serde_json::Value,
    #[ts(type = "string")]
    pub compatibilityJson: String,
    #[ts(type = "number")]
    pub successCount: f64,
    #[ts(type = "number")]
    pub failureCount: f64,
    #[ts(type = "string | null")]
    pub lastUsedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub promotedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub lastReviewedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub nextReviewAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub revokedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub ownerApprovedBy: serde_json::Value,
    #[ts(type = "string")]
    pub expiresAt: String,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum AutonomyExceptionKind {
    #[serde(rename = "RESERVED_ACTION")]
    RESERVEDACTION,
    #[serde(rename = "EXTERNAL_EFFECT")]
    EXTERNALEFFECT,
    #[serde(rename = "OVER_BUDGET")]
    OVERBUDGET,
    #[serde(rename = "AMBIGUITY")]
    AMBIGUITY,
    #[serde(rename = "POLICY_OUTSIDE_ENVELOPE")]
    POLICYOUTSIDEENVELOPE,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AutonomyExceptionRecord {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string | null")]
    pub requestId: serde_json::Value,
    #[ts(type = "AutonomyExceptionKind")]
    pub kind: Box<AutonomyExceptionKind>,
    #[ts(type = "AutonomyExceptionStatus")]
    pub status: Box<AutonomyExceptionStatus>,
    #[ts(type = "string")]
    pub effect: String,
    #[ts(type = "Record<string, string>")]
    pub parameters: serde_json::Value,
    #[ts(type = "boolean")]
    pub external: bool,
    #[ts(type = "\"R0\" | \"R1\" | \"R2\" | \"R3\"")]
    pub riskClass: serde_json::Value,
    #[ts(type = "number | null")]
    pub estimatedCostMicros: serde_json::Value,
    #[ts(type = "number | null")]
    pub budgetUsedMicros: serde_json::Value,
    #[ts(type = "string")]
    pub draftDigest: String,
    #[ts(type = "string")]
    pub rationale: String,
    #[ts(type = "string")]
    pub createdBy: String,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string | null")]
    pub decidedBy: serde_json::Value,
    #[ts(type = "string | null")]
    pub decidedAt: serde_json::Value,
    #[ts(type = "string | null")]
    pub decisionReason: serde_json::Value,
    #[ts(type = "string | null")]
    pub expiresAt: serde_json::Value,
    #[ts(type = "boolean")]
    pub expired: bool,
    #[ts(type = "boolean")]
    pub forbiddenEffect: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum AutonomyExceptionStatus {
    #[serde(rename = "PENDING")]
    PENDING,
    #[serde(rename = "APPROVED")]
    APPROVED,
    #[serde(rename = "DENIED")]
    DENIED,
    #[serde(rename = "EXPIRED")]
    EXPIRED,
    #[serde(rename = "CANCELLED")]
    CANCELLED,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ConsistencyFindingCategory {
    #[serde(rename = "OBJECTIVE_MISMATCH")]
    OBJECTIVEMISMATCH,
    #[serde(rename = "SUMMARY_MISMATCH")]
    SUMMARYMISMATCH,
    #[serde(rename = "SCOPE")]
    SCOPE,
    #[serde(rename = "VERIFICATION")]
    VERIFICATION,
    #[serde(rename = "RISK")]
    RISK,
    #[serde(rename = "EXTERNAL_EFFECT")]
    EXTERNALEFFECT,
    #[serde(rename = "BUDGET")]
    BUDGET,
    #[serde(rename = "DOCUMENTATION")]
    DOCUMENTATION,
    #[serde(rename = "DEPENDENCY")]
    DEPENDENCY,
    #[serde(rename = "OTHER")]
    OTHER,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ConsistencyFindingSeverity {
    #[serde(rename = "BLOCKING")]
    BLOCKING,
    #[serde(rename = "WARNING")]
    WARNING,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CreateAutonomyExceptionInput {
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub requestId: Option<serde_json::Value>,
    #[ts(type = "AutonomyExceptionKind")]
    pub kind: Box<AutonomyExceptionKind>,
    #[ts(type = "string")]
    pub effect: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "Record<string, string>")]
    pub parameters: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub external: Option<bool>,
    #[ts(type = "\"R0\" | \"R1\" | \"R2\" | \"R3\"")]
    pub riskClass: serde_json::Value,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub estimatedCostMicros: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub budgetUsedMicros: Option<serde_json::Value>,
    #[ts(type = "string")]
    pub rationale: String,
    #[ts(type = "string")]
    pub idempotency_key: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string | null")]
    pub expiresAt: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DecideAutonomyExceptionInput {
    #[ts(type = "string")]
    pub expectedDigest: String,
    #[ts(type = "\"APPROVE\" | \"DENY\"")]
    pub decision: serde_json::Value,
    #[ts(type = "string")]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DependencyPolicy {
    #[ts(type = "\"AUTO\" | \"NIX_PROVIDED\" | \"VENDOR_CACHE\" | \"BROKERED_FETCH\"")]
    pub mode: serde_json::Value,
    #[ts(type = "string[]")]
    pub adapters: Vec<String>,
    #[ts(type = "string[]")]
    pub excludedAdapters: Vec<String>,
    #[ts(type = "string[]")]
    pub manifestPaths: Vec<String>,
    #[ts(type = "string[]")]
    pub ignoredPaths: Vec<String>,
    #[ts(type = "string[]")]
    pub registries: Vec<String>,
    #[ts(type = "string[]")]
    pub egressHosts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(
    type = "\"none\" | \"minimal\" | \"standard\" | {documents: {path: string; purpose?: string;}[];}"
)]
pub struct DocumentationBaseline(pub serde_json::Value);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DynamicToolsConfig {
    #[ts(type = "boolean")]
    pub enabled: bool,
    #[ts(type = "boolean")]
    pub autoInstall: bool,
    #[ts(type = "DynamicToolsLicensePolicy")]
    pub licensePolicy: Box<DynamicToolsLicensePolicy>,
    #[ts(type = "number | null")]
    pub maxToolInstalls: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(type = "\"project\" | {allowed: string[]; denied: string[]; allowUnfree: boolean;}")]
pub struct DynamicToolsLicensePolicy(pub serde_json::Value);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentBuilderSettings {
    #[ts(type = "string")]
    pub defaultPlatform: String,
    #[ts(type = "string[]")]
    pub platforms: Vec<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub defaultNixpkgs: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentHeadView {
    #[ts(type = "string")]
    pub scopeKind: String,
    #[ts(type = "string")]
    pub scopeId: String,
    #[ts(type = "number")]
    pub currentSequence: f64,
    #[ts(type = "string")]
    pub currentRevisionSha256: String,
    #[ts(type = "EnvironmentRevisionView")]
    pub revision: Box<EnvironmentRevisionView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentInstalledToolView {
    #[ts(type = "string")]
    pub name: String,
    #[ts(type = "string")]
    pub attr: String,
    #[ts(type = "string")]
    pub versionConstraint: String,
    #[ts(type = "string")]
    pub version: String,
    #[ts(type = "string")]
    pub license: String,
    #[ts(type = "boolean")]
    pub unfree: bool,
    #[ts(type = "string")]
    pub storePath: String,
    #[ts(type = "string")]
    pub closureSha256: String,
    #[ts(type = "string[]")]
    pub closurePaths: Vec<String>,
    #[ts(type = "string")]
    pub attribution: String,
    #[ts(type = "string")]
    pub requestSha256: String,
    #[ts(
        type = "{nonRoot: boolean; noSecrets: boolean; noHostNetwork: boolean; noHostSocket: boolean; noHostMount: boolean; sandbox: boolean; impure: boolean; boundedResources: boolean;}"
    )]
    pub sandboxAttestation: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct EnvironmentRevisionView {
    #[ts(type = "number")]
    pub schemaVersion: f64,
    #[ts(type = "string")]
    pub revisionId: String,
    #[ts(type = "string")]
    pub revisionSha256: String,
    #[ts(type = "number")]
    pub seq: f64,
    #[ts(type = "string")]
    pub scopeKind: String,
    #[ts(type = "string")]
    pub scopeId: String,
    #[ts(type = "string")]
    pub projectId: String,
    #[ts(type = "string | null")]
    pub requestId: serde_json::Value,
    #[ts(type = "string")]
    pub actionId: String,
    #[ts(type = "string | null")]
    pub campaignId: serde_json::Value,
    #[ts(type = "string")]
    pub parentRevisionSha256: String,
    #[ts(type = "string")]
    pub basePlanSha256: String,
    #[ts(type = "string")]
    pub baseSpecSha256: String,
    #[ts(type = "EnvironmentInstalledToolView[]")]
    pub installedTools: Vec<Box<EnvironmentInstalledToolView>>,
    #[ts(type = "LicensePolicy")]
    pub licensePolicy: Box<LicensePolicy>,
    #[ts(type = "string")]
    pub licensePolicySha256: String,
    #[ts(type = "string")]
    pub licenseCatalogSha256: String,
    #[ts(type = "string")]
    pub platform: String,
    #[ts(type = "string")]
    pub nixVersion: String,
    #[ts(type = "string")]
    pub devenvVersion: String,
    #[ts(type = "string")]
    pub builderImage: String,
    #[ts(type = "string")]
    pub builderImageDigest: String,
    #[ts(type = "string")]
    pub builderPolicyRevision: String,
    #[ts(type = "EnvironmentInstalledToolView[\"sandboxAttestation\"]")]
    pub sandboxAttestation: serde_json::Value,
    #[ts(type = "string")]
    pub createdAt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ExecutionProgressAction {
    #[serde(rename = "DIAGNOSE")]
    DIAGNOSE,
    #[serde(rename = "ESCALATE")]
    ESCALATE,
    #[serde(rename = "PAUSE")]
    PAUSE,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct LicensePolicy {
    #[ts(type = "string[]")]
    pub allowed: Vec<String>,
    #[ts(type = "string[]")]
    pub denied: Vec<String>,
    #[ts(type = "boolean")]
    pub allowUnfree: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct NewProjectConfig {
    #[ts(type = "number")]
    pub expectedRevision: f64,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub allowedPaths: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub excludedPaths: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub capabilities: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "QualityProfile")]
    pub qualityProfile: Option<Box<QualityProfile>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "LicensePolicy")]
    pub licensePolicy: Option<Box<LicensePolicy>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DependencyPolicy")]
    pub dependencies: Option<Box<DependencyPolicy>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "ProjectEnvironmentConfig")]
    pub environment: Option<Box<ProjectEnvironmentConfig>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "DocumentationBaseline")]
    pub documentationBaseline: Option<Box<DocumentationBaseline>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub platforms: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "PlanningWorkflowPolicy")]
    pub planning: Option<Box<PlanningWorkflowPolicy>>,
    #[ts(type = "boolean")]
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PlanConsistencyFinding {
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "ConsistencyFindingSeverity")]
    pub severity: Box<ConsistencyFindingSeverity>,
    #[ts(type = "ConsistencyFindingCategory")]
    pub category: Box<ConsistencyFindingCategory>,
    #[ts(type = "string")]
    pub message: String,
    #[ts(type = "string[]")]
    pub evidenceRefs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PlanConsistencyReview {
    #[ts(type = "number")]
    pub schemaVersion: f64,
    #[ts(type = "string")]
    pub id: String,
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "number")]
    pub planRevision: f64,
    #[ts(type = "string")]
    pub planSha256: String,
    #[ts(type = "string")]
    pub objectiveSha256: String,
    #[ts(type = "string | null")]
    pub summaryDigest: serde_json::Value,
    #[ts(type = "PlanConsistencyReviewStatus")]
    pub status: Box<PlanConsistencyReviewStatus>,
    #[ts(type = "PlanConsistencyVerdict | null")]
    pub verdict: serde_json::Value,
    #[ts(type = "PlanConsistencyFinding[]")]
    pub findings: Vec<Box<PlanConsistencyFinding>>,
    #[ts(type = "number")]
    pub blockingCount: f64,
    #[ts(type = "string")]
    pub summary: String,
    #[ts(type = "\"planner\"")]
    pub role: String,
    #[ts(type = "number")]
    pub routeRevision: f64,
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
    #[ts(type = "string")]
    pub modelRequestSha256: String,
    #[ts(type = "string")]
    pub modelCallId: String,
    #[ts(type = "string")]
    pub inputDigest: String,
    #[ts(type = "string")]
    pub createdAt: String,
    #[ts(type = "string")]
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum PlanConsistencyReviewStatus {
    #[serde(rename = "COMPLETED")]
    COMPLETED,
    #[serde(rename = "MODEL_FAILED")]
    MODELFAILED,
    #[serde(rename = "OUTPUT_INVALID")]
    OUTPUTINVALID,
    #[serde(rename = "NOT_TESTED")]
    NOTTESTED,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum PlanConsistencyVerdict {
    #[serde(rename = "CONSISTENT")]
    CONSISTENT,
    #[serde(rename = "CHANGES_REQUIRED")]
    CHANGESREQUIRED,
    #[serde(rename = "REJECTED")]
    REJECTED,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum PlanningArtifactKind {
    #[serde(rename = "SPEC")]
    SPEC,
    #[serde(rename = "STACK")]
    STACK,
    #[serde(rename = "ARCHITECTURE")]
    ARCHITECTURE,
    #[serde(rename = "DOCUMENTATION")]
    DOCUMENTATION,
    #[serde(rename = "SKILLS")]
    SKILLS,
    #[serde(rename = "WORK_GRAPH")]
    WORKGRAPH,
    #[serde(rename = "DOD")]
    DOD,
    #[serde(rename = "OPEN_SPEC")]
    OPENSPEC,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PlanningWorkflowPolicy {
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub openspecRequired: Option<bool>,
    #[serde(default)]
    #[ts(optional = nullable, type = "PlanningArtifactKind[]")]
    pub requiredArtifacts: Option<Vec<Box<PlanningArtifactKind>>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "ReviewerRole[]")]
    pub requiredReviewers: Option<Vec<Box<ReviewerRole>>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub maxPlanRepairAttempts: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OpenSpecProjectionHashes {
    #[ts(type = "string")]
    pub proposalSha256: String,
    #[ts(type = "string")]
    pub specsSha256: String,
    #[ts(type = "string")]
    pub designSha256: String,
    #[ts(type = "string")]
    pub tasksSha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OpenSpecArtifactHash {
    #[ts(type = "string")]
    pub path: String,
    #[ts(type = "string")]
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OpenSpecManifest {
    #[ts(type = "string")]
    pub changeId: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "OpenSpecArtifactHash[]")]
    pub artifacts: Vec<Box<OpenSpecArtifactHash>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OpenSpecRenderedFile {
    #[ts(type = "string")]
    pub path: String,
    #[ts(type = "string")]
    pub sha256: String,
    #[ts(type = "string")]
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OpenSpecReadModel {
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub changeId: String,
    #[ts(type = "string")]
    pub changePath: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "boolean")]
    pub validated: bool,
    #[ts(type = "boolean")]
    pub archived: bool,
    #[ts(type = "string")]
    pub artifactContentSha256: String,
    #[ts(type = "OpenSpecProjectionHashes")]
    pub hashes: Box<OpenSpecProjectionHashes>,
    #[ts(type = "OpenSpecManifest")]
    pub manifest: Box<OpenSpecManifest>,
    #[ts(type = "OpenSpecRenderedFile[]")]
    pub files: Vec<Box<OpenSpecRenderedFile>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OpenSpecArchiveRequest {
    #[ts(type = "string")]
    pub changeId: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub artifactContentSha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OpenSpecArchiveOutcome {
    #[ts(type = "string")]
    pub requestId: String,
    #[ts(type = "string")]
    pub changeId: String,
    #[ts(type = "number")]
    pub revision: f64,
    #[ts(type = "string")]
    pub archivePath: String,
    #[ts(type = "boolean")]
    pub archived: bool,
    #[ts(type = "boolean")]
    pub alreadyArchived: bool,
    #[ts(type = "string")]
    pub artifactContentSha256: String,
    #[ts(type = "OpenSpecProjectionHashes")]
    pub hashes: Box<OpenSpecProjectionHashes>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProjectEnvironmentConfig {
    #[ts(type = "DynamicToolsConfig")]
    pub dynamicTools: Box<DynamicToolsConfig>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProviderFundingStatusView {
    #[ts(type = "string")]
    pub provider: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub scope: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub requestScoped: Option<bool>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub kind: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub route: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub configured: Option<bool>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub enabled: Option<bool>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub model: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number")]
    pub settingsRevision: Option<f64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub authenticationClass: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub coreVerifiable: Option<bool>,
    #[serde(default)]
    #[ts(optional = nullable, type = "boolean")]
    pub admissible: Option<bool>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub entitlement: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub extraUsage: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub balanceFallback: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub noChargeRoute: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "{state: string; reason: string;}")]
    pub quota: Option<serde_json::Value>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string[]")]
    pub missingEvidence: Option<Vec<String>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "string")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct QualityProfile {
    #[ts(type = "string[]")]
    pub requiredKinds: Vec<String>,
    #[ts(type = "string[]")]
    pub requiredTags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum ReviewerRole {
    #[serde(rename = "FUNCTIONAL")]
    FUNCTIONAL,
    #[serde(rename = "ARCHITECTURE")]
    ARCHITECTURE,
    #[serde(rename = "CODE_QUALITY")]
    CODEQUALITY,
    #[serde(rename = "SECURITY")]
    SECURITY,
    #[serde(rename = "TESTING")]
    TESTING,
    #[serde(rename = "OPERABILITY")]
    OPERABILITY,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillPackStatus {
    #[ts(type = "string")]
    pub technology: String,
    #[ts(type = "SkillPackState")]
    pub state: Box<SkillPackState>,
    #[ts(type = "boolean")]
    pub blocking: bool,
    #[ts(type = "SkillPackSummary | null")]
    pub persisted: serde_json::Value,
    #[ts(type = "SkillPackSummary | null")]
    pub builtin: serde_json::Value,
    #[ts(type = "string")]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SkillPackSummary {
    #[ts(type = "string")]
    pub version: String,
    #[ts(type = "string")]
    pub contentSha256: String,
    #[ts(type = "string")]
    pub sourceCheckedAt: String,
    #[ts(type = "string")]
    pub contentReviewedAt: String,
    #[ts(type = "SkillReviewBasis")]
    pub reviewBasis: Box<SkillReviewBasis>,
    #[ts(type = "string")]
    pub reviewAfter: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub enum SkillReviewBasis {
    #[serde(rename = "SOURCE_AVAILABILITY_ONLY")]
    SOURCEAVAILABILITYONLY,
    #[serde(rename = "CONTENT_REVIEWED")]
    CONTENTREVIEWED,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct StoragePolicy {
    #[ts(type = "number")]
    pub eventPageSize: f64,
    #[ts(type = "number")]
    pub projectTreePageSize: f64,
    #[ts(type = "number")]
    pub projectRefPageSize: f64,
    #[ts(type = "number")]
    pub traceEventLimit: f64,
    #[ts(type = "number")]
    pub stageTelemetryLimit: f64,
    #[ts(type = "number")]
    pub maxPayloadBytes: f64,
    #[ts(type = "number | null")]
    pub retentionDays: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SupportedExecutionRoute {
    #[ts(type = "string")]
    pub provider: String,
    #[ts(type = "string")]
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FactorySettings {
    #[ts(type = "number")]
    pub officePort: f64,
    #[ts(type = "StoragePolicy")]
    pub storage: Box<StoragePolicy>,
    #[ts(type = "ExecutionProgressPolicy")]
    pub progress: Box<ExecutionProgressPolicy>,
    #[ts(type = "EnvironmentBuilderSettings")]
    pub environmentBuilder: Box<EnvironmentBuilderSettings>,
    #[ts(type = "string")]
    pub updatedAt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct UpdateFactorySettings {
    #[serde(default)]
    #[ts(optional = nullable, type = "StoragePolicy")]
    pub storage: Option<Box<StoragePolicy>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "ExecutionProgressPolicy")]
    pub progress: Option<Box<ExecutionProgressPolicy>>,
    #[serde(default)]
    #[ts(optional = nullable, type = "EnvironmentBuilderSettings")]
    pub environmentBuilder: Option<Box<EnvironmentBuilderSettings>>,
}

#[cfg(test)]
mod bindings {
    use super::*;
    use ts_rs::{Config, TS};

    #[test]
    fn export_office_api_bindings() {
        let directory = match std::env::var_os("TS_RS_EXPORT_DIR") {
            Some(dir) => std::path::PathBuf::from(dir),
            None => std::env::temp_dir().join(format!(
                "factory-office-api-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            )),
        };
        std::fs::create_dir_all(&directory).expect("office api generated directory");
        let cfg = Config::default();
        let mut output = String::from(
            "// @generated by the repository ts-rs codegen test from\n// native/src/office_api.rs. Do not edit.\n// Regenerate with scripts/ci/check-office-api-generated.sh.\n\n",
        );
        output.push_str("import type { AgentCapabilityProbeView, AgentModelCapabilities, AgentThinking, ReviewerSpecialization } from \"./agentRoles\";\n");
        output.push_str("import type { ReviewerMode } from \"./agentRuntime\";\n");
        output.push_str("import type { DeliveryPolicy } from \"./deliveryPolicy\";\n");

        output.push_str("export ");
        output.push_str(&<ReviewerRouteOverrideInput as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SpecCheck as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ActionSpec as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<Project as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectImportOptions as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubProjectImportRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubRepositoryPermissions as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubRepositoryDetail as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubProjectImportResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectCampaignSummary as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectToolchainSummary as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectDiscoveryTooling as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DiscoveredToolchain as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectDiscovery as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectDiscoveryRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectDiscoveryView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectSummary as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectTreeEntryKind as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectRevision as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectTreeEntry as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectTreeProjection as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectContentOmission as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectFileProjection as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectRef as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectRefsProjection as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<Action as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<Campaign as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<Run as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<Attempt as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<WorkerSummary as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderSession as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidateFinalSource as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<Candidate as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GateOutcome as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<RepairAuthorization as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<Gate as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CheapOpsReport as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<FactoryEvent as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadTask as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ParticipantRole as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ParticipantObservation as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ParticipantRoute as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ParticipantUsage as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ParticipantSession as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ParticipantEvidence as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ParticipantRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ParticipantPageInfo as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ParticipantSource as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ParticipantPage as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ParticipantFilters as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderSessionContext as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderToolEventView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderToolEventProjection as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidateFileStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidateDiffOmission as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidateFileDiff as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidateDiffCandidateIdentity as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidateGateIdentity as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidateDiffSummary as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidateCheckRun as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidateStatusContext as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequestChecks as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequestComment as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequestCommentList as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequestDiff as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequestStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequestDiffResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequestCommentsResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequestCommentResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequestReviewResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequestMergeResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequestBindingResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidatePullRequestOpenResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryRisk as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryAttemptState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryAuthorization as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidateSalvageEvidenceRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryIncidentState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryBlock as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryAttempt as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryDecisionRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryCheckReceipt as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryPostMergeCheck as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryIncident as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryRevertRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryIssueReceipt as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryProjection as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryProtection as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryRunResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CandidateDeliveryOpenResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DeliveryRevertResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueRole as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueLinkState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueDeliveryState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueDeliveryAction as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueLinkResolution as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueDeliveryEventStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueDeliveryFailure as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueDeliveryEvent as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueLink as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueLinkProjection as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueLinkSummary as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueDeliveryOutcome as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CampaignDetail as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProgressHoldResolution as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProgressHoldRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProgressWorkItemState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CampaignProgress as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionPolicyV2 as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LegacyCampaignAuthorizationCaps as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CampaignAuthorization as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ReceiptResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EvidenceKind as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<QualityRole as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ReviewMechanism as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<FindingSeverity as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<FindingCategory as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ReviewFinding as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<QualityReceipt as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ModelCallRole as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ModelCallRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ObservabilityStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ToolGatewayServer as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ToolGatewayTool as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ToolGatewayCall as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ToolGatewayStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<Health as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<OverviewCounts as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<OverviewBudget as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<OverviewRuntime as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<RecentAcceptedCandidate as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecisionActionKind as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecisionAction as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecisionProject as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecisionCampaign as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecisionChange as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecisionRisk as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecisionBudget as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecisionPermissions as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecisionImpact as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecisionEvidence as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecisionItem as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<OfficeOverview as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecisionList as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<NewProjectRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<NewActionRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectConfig as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<UpdateProjectConfig as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectSyncState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectSyncStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectConfigureResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AutonomyBudgets as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AutonomyCharter as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SaveAutonomyCharterInput as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadQuestionKind as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadQuestionStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadQuestion as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadQuestionInput as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanSummary as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SavePlanSummaryQuestionInput as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SavePlanSummaryInput as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderRoute as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<StandingDelegation as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<StandingDelegationV2 as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DelegationUsage as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DelegationProjection as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadRequestRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadWithdrawalRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadAssessmentRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadProposalRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<FrozenLeadPlanRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadRequestProjection as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadStartBinding as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EffortEstimateView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadAssessmentView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadWorkUnitView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LeadPlanProposalView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<NewLeadRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IntakeMode as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IntakeState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IntakeProfileReference as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IntakeAuthorizationState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IntakeMessage as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IntakeRequestSummary as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ParticipantPlanReadinessView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentPlanStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentBlockerView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentConventionPinView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentConventionFileView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentConventionCommandView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentConventionConflictView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentConventionsView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentToolchainView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentPackageView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentServiceView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentCommandView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentBrowserView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentFileView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentNixView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentResourceLimitsView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentNetworkView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentLicenseEntryView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentUnfreeOverrideView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentLicenseInventoryView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentBuilderDescriptorView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentBuildReceiptView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentReviewModelCallView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentPlanReviewView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentPlanView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentSpecView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentStateView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanningReadinessView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IntakeRequestProjection as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<RequestEnvironmentConstraints as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<NewIntakeRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ApproveIntakeRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IntakeMessageRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IntakeRequestFilters as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IntakeExecutionPolicyTerms as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IntakeExecutionPolicyScope as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticRequestKind as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticRoute as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticAssurance as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticStackProfile as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticAssignment as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticContextPolicy as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticParticipantPlanRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticUnitAssignment as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticReviewerRole as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticReviewerAssignment as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticReviewerReceipt as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticReviewerEvidence as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticParticipantPlan as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSpecification as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticTriage as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticPortfolioEntry as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<RepairCampaignResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticUsage as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSemanticAssessment as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanningLane as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanReviewStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanningArtifactRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanReviewRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticPlanReviewOutcome as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<RecordedPlanReview as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<FindingDispositionRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanningWorkflowRun as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<WorkflowStateCode as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<WorkflowStepStatusCode as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<TraceAlertKind as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<TraceAlertSeverity as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<TraceAlert as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ReplayEventView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ReplayCheckpointView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<OpenStepView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DuplicateSequenceView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<MissingTransitionView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ReplayTraceView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<TraceEventView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<TraceStepView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<TraceRunView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<WorkflowTraceView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticPlanningProjection as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticRequestDetail as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticOperation as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticWorkUnit as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticWorkGraph as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticWorkGraphRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticFrozenAssertion as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticFrozenRequirement as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticFrozenSpec as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSpecRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSpecPublication as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSpecIssue as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSpecDetail as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSpecBoardCard as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticCharterRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticOwnerDecision as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LicenseDecisionDocumentation as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LicenseProvenanceFact as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LicenseProvenanceText as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LicenseDecisionProvenance as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LicenseDecisionRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticKnowledgeSource as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticKnowledgePack as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticKnowledgePackRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillScope as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillRevisionStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillRevisionSource as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillSourceRef as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillCompatibility as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillContentSections as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillRevision as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillUseRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillGapReason as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillGapRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<KnowledgeGapRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<KnowledgeGap as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillRefreshRequestRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticKnowledgeRevisionEntry as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticKnowledgeResponse as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSkillRegistryEntry as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSkillRegistryResponse as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSkillPolicyBounds as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSkillPolicy as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillPackState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillRefreshPackStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillRefreshReport as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillRefreshStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSpecBoard as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionPolicyRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionPolicyGrant as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionPolicyResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<NewCampaignRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<NewCampaignAuthorization as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<StartLeadCampaignResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ApproveLeadRequestInput as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderDiscoveryStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderCatalogSource as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderCredentialSignal as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderCatalogSnapshot as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderModelCatalogEntry as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderCredentialObservation as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderInferenceObservation as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderModelDiscovery as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<UpdateProviderRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderTestResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderAudit as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionProfileCategory as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionReviewPolicy as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionRiskClass as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionOperationLimits as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionAutonomyPolicy as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionProgressPolicy as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionAutoStartPolicy as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionProfile as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionProfileList as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionProfileWrite as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<UpdateExecutionProfileRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionProfileDefaultRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionProfileDefaultBinding as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ResolvedExecutionProfile as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<NewDelegationRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DelegationDetail as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubConnection as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubConnectionAuditEntry as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubConnectionState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubRepository as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubRepositoryList as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectGitHubBinding as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubSyncState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubLabel as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubIssueSummary as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubIssueDetail as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubIssueList as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<GitHubIssueFilters as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectGitHubBindingResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueIntakePolicy as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueIntakeEligibility as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueIntakeBatchItem as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueIntakeBatch as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueIntakeQueueItem as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueIntakeBatchState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueIntakeDispatchResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueIntakeAuditEntry as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueIntakeState as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueIntakePolicyRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<IssueIntakeBatchRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgentCapabilityProbeAuthorization as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgentCapabilityProbeResult as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AccessStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSkillAdoption as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AgenticSkillRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AutonomyExceptionKind as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AutonomyExceptionRecord as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<AutonomyExceptionStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ConsistencyFindingCategory as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ConsistencyFindingSeverity as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<CreateAutonomyExceptionInput as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DecideAutonomyExceptionInput as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DependencyPolicy as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DocumentationBaseline as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DynamicToolsConfig as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<DynamicToolsLicensePolicy as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentBuilderSettings as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentHeadView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentInstalledToolView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<EnvironmentRevisionView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ExecutionProgressAction as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<LicensePolicy as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<NewProjectConfig as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanConsistencyFinding as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanConsistencyReview as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanConsistencyReviewStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanConsistencyVerdict as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanningArtifactKind as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<PlanningWorkflowPolicy as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<OpenSpecProjectionHashes as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<OpenSpecArtifactHash as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<OpenSpecManifest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<OpenSpecRenderedFile as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<OpenSpecReadModel as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<OpenSpecArchiveRequest as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<OpenSpecArchiveOutcome as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProjectEnvironmentConfig as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ProviderFundingStatusView as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<QualityProfile as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<ReviewerRole as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillPackStatus as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillPackSummary as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SkillReviewBasis as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<StoragePolicy as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<SupportedExecutionRoute as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<FactorySettings as TS>::decl(&cfg));
        output.push_str("\n\n");
        output.push_str("export ");
        output.push_str(&<UpdateFactorySettings as TS>::decl(&cfg));
        output.push_str("\n\n");
        std::fs::write(directory.join("officeApi.ts"), output).expect("write officeApi.ts");
    }
}
