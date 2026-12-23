import type {
  AgentCapabilityProbeView,
  AgentConfigAuditEntry,
  AgentModelCapabilities,
  AgentRoleConfigView,
  AgentRoleRouteInput,
  AgentRuntimePolicy,
  AgentRuntimePolicyView,
  AgentSupervisorPolicy,
  AgentSupervisorPolicyView,
  AgentThinking,
  ReviewerRouteOverride,
  ReviewerSpecialization,
} from "./generated/agentRoles";
import type {
  AgentHandoffDetailDto,
  AgentHandoffSummaryDto,
  AgentRuntimeStatusDto,
  AgentSupervisionDto,
  ReviewerMode,
} from "./generated/agentRuntime";
import type {
  AgentToolAcquisitionPolicy,
  AgentToolCatalogEntry,
  AgentToolCatalogSource,
  AgentToolGrant,
  AgentToolGrantPolicyView,
  AgentToolOwnerRequestRecord,
  AgentToolPolicyAuditEntry,
  AgentToolRequestInput,
  AgentToolRequestRecord,
  AgentToolRequestResolution,
  AgentToolSourceRegisterRequest,
} from "./generated/agentTools";
import type { CampaignStageTelemetry } from "./generated/stageTelemetry";

export type {
  AgentCapabilityProbeView,
  AgentCapabilityVerificationState,
  AgentConcurrencyLimitSource,
  AgentConfigAuditEntry,
  AgentFallbackMode,
  AgentModelCapabilities,
  AgentRoleConfigView,
  AgentRoleDefinition,
  AgentRoleFieldSources,
  AgentRoleRoute,
  AgentRoleRouteInput,
  AgentRuntimePolicy,
  AgentRuntimePolicyView,
  AgentSupervisorPolicy,
  AgentSupervisorPolicyView,
  AgentThinking,
  AgentValueSource,
  ReviewerRouteOverride,
  ReviewerSpecialization,
  SupervisorInterventionMode,
} from "./generated/agentRoles";
export type {
  AgentDecisionDto,
  AgentFactsDto,
  AgentFindingDto,
  AgentHandoffDetailDto,
  AgentHandoffReceiptDto,
  AgentHandoffSummaryDto,
  AgentLeaseDto,
  AgentProposalDto,
  AgentRoleUsageDto,
  AgentRuntimeStateDto,
  AgentRuntimeStatusDto,
  AgentSchedulerPolicyDto,
  AgentSessionDto,
  AgentSupervisionDto,
  FrozenSkillRevision,
  ReviewerMode,
} from "./generated/agentRuntime";
export type {
  AgentToolAcquisitionPolicy,
  AgentToolCatalogEntry,
  AgentToolCatalogSource,
  AgentToolCatalogSourceKind,
  AgentToolGrant,
  AgentToolGrantPolicyView,
  AgentToolGrantState,
  AgentToolOwnerRequestRecord,
  AgentToolPolicyAuditEntry,
  AgentToolRequestRecord,
  AgentToolRequestState,
  AgentToolSourceRegisterRequest,
  MissingToolAction,
  ToolCapabilityClass,
  ToolGrantScope,
} from "./generated/agentTools";
export type { CampaignStageTelemetry } from "./generated/stageTelemetry";

export interface ReviewerRouteOverrideInput {
  expectedRevision: number | null;
  provider: string;
  model: string;
  thinking: AgentThinking;
}

export type CheckKind =
  | "format"
  | "lint"
  | "build"
  | "test"
  | "functional"
  | "negative"
  | "browser";

export interface SpecCheck {
  id: string;
  kind: CheckKind;
  description: string;
  command: string[];
  expectExit: number;
  timeoutSecs: number;
}

export interface ActionSpec {
  schema_version: number;
  project_id: string;
  repository: string;
  base_commit: string;
  objective: string;
  objective_sha256: string;
  provider: string;
  model: string;
  allowed_paths: string[];
  checks: SpecCheck[];
}

export interface Project {
  id: string;
  repository: string;
  base_commit: string;
  created_at: string;
  identity?: string;
  name?: string;
  source_kind?: "local" | "git" | "github";
  source_url?: string;
  source_key?: string;
  source_visibility?: "" | "public" | "private";
  default_branch?: string;
  remote_origin?: string;
}

export interface ProjectImportOptions {
  github: {
    connected: boolean;
    enabled: boolean;
    login: string | null;
    scopes: string[];
    scopes_reported: boolean;
    revision: number;
    verified_at: string | null;
    revoked_at: string | null;
    detail: string;
    fine_grained_detail: string;
    app_oauth_available: boolean;
  };
  local: {
    enabled: boolean;
    managed_root: string | null;
    detail: string;
  };
  managed_storage_required: boolean;
}

export interface GitHubProjectImportRequest {
  owner: string;
  repo: string;
  name?: string;
  default_branch?: string;
  idempotency_key: string;
}

export interface GitHubRepositoryPermissions {
  admin: boolean;
  maintain: boolean;
  push: boolean;
  triage: boolean;
  pull: boolean;
}

export interface GitHubRepositoryDetail extends GitHubRepository {
  permissions: GitHubRepositoryPermissions | null;
}

export interface GitHubProjectImportResult {
  project: Project;
  repository: GitHubRepositoryDetail;
  binding: ProjectGitHubBinding | null;
  binding_error: string | null;
  sync_state: GitHubSyncState | null;
  connection: GitHubConnection;
}

export interface ProjectCampaignSummary {
  id: string;
  actionId: string;
  objective: string;
  /** Raw durable Campaign state, retained for history. */
  status: string;
  /** Terminal Campaign status, active Run state or latest Gate outcome. */
  effectiveStatus: string;
  createdAt: string;
}

export interface ProjectToolchainSummary {
  id: string;
  label: string;
  manifests: string[];
  evidence: string[];
}

export interface ProjectDiscoveryTooling {
  base_commit: string;
  scanned_at: string;
  stale: boolean;
  toolchains: ProjectToolchainSummary[];
  suggested_capabilities: string[];
  suggested_checks: SpecCheck[];
  truncated: boolean;
  provenance: string;
}

export interface DiscoveredToolchain extends ProjectToolchainSummary {
  suggestedCapability: string | null;
  suggestedChecks: SpecCheck[];
}

export interface ProjectDiscovery {
  baseCommit: string;
  toolchains: DiscoveredToolchain[];
  suggestedCapabilities: string[];
  suggestedChecks: SpecCheck[];
  scannedManifests: string[];
  truncated: boolean;
  skippedEntries: number;
  provenance: string;
  scannedAt: string;
}

export interface ProjectDiscoveryRecord {
  projectId: string;
  baseCommit: string;
  scannedAt: string;
  discovery: ProjectDiscovery;
}

export interface ProjectDiscoveryView {
  discovery: ProjectDiscoveryRecord | null;
  current_base_commit: string;
  stale: boolean;
}

export interface ProjectSummary {
  as_of: string;
  project: {
    id: string;
    name: string;
    source_kind: "local" | "git" | "github";
    source_url: string;
    source_visibility: "" | "public" | "private";
    default_branch: string;
    base_commit: string;
    created_at: string;
    last_activity_at: string | null;
    remote_origin: string;
    technical: {
      id: string;
      repository_path: string;
      identity: string;
      source_key: string;
      remote_origin: string;
    };
  };
  github: {
    health: "NOT_APPLICABLE" | "NOT_CONNECTED" | "REVOKED" | "CONNECTED";
    connection: GitHubConnection;
    binding: ProjectGitHubBinding | null;
    sync_state: GitHubSyncState | null;
  };
  config: {
    revision: number;
    config_hash: string;
    allowed_paths: string[];
    excluded_paths?: string[];
    capabilities: string[];
    quality_profile: string;
    active: boolean;
    updated_at: string;
  };
  campaigns: {
    active: ProjectCampaignSummary[];
    active_count: number;
    recent: ProjectCampaignSummary[];
    total: number;
  };
  pending_decisions: DecisionItem[];
  pending_decision_count: number;
  tooling: ProjectDiscoveryTooling | null;
}

export type ProjectTreeEntryKind =
  | "FILE"
  | "DIRECTORY"
  | "SYMLINK"
  | "SUBMODULE";

export interface ProjectRevision {
  commit: string;
  tree: string;
}

export interface ProjectTreeEntry {
  name: string;
  path: string;
  kind: ProjectTreeEntryKind;
  mode: string;
  objectId: string;
  size: number | null;
}

export interface ProjectTreeProjection {
  projectId: string;
  revision: ProjectRevision;
  path: string;
  entries: ProjectTreeEntry[];
  truncated: boolean;
  skippedEntries: number;
  provenance: string;
}

export type ProjectContentOmission = "BINARY" | "TOO_LARGE" | "NOT_A_FILE";

export interface ProjectFileProjection {
  projectId: string;
  revision: ProjectRevision;
  path: string;
  name: string;
  kind: ProjectTreeEntryKind;
  mode: string;
  objectId: string;
  size: number | null;
  content: string | null;
  omitted: ProjectContentOmission | null;
  lineCount?: number;
  provenance: string;
}

export interface ProjectRef {
  name: string;
  kind: "BRANCH";
  commit: string;
}

export interface ProjectRefsProjection {
  projectId: string;
  baseCommit: string;
  head: string | null;
  refs: ProjectRef[];
  truncated: boolean;
  provenance: string;
}

export interface Action {
  id: string;
  project_id: string;
  objective: string;
  provider: string;
  model: string;
  risk: string;
  status: string;
  objective_sha256: string;
  created_at: string;
  spec: ActionSpec;
  spec_sha256: string;
}

export interface Campaign {
  id: string;
  action_id: string;
  status: string;
  created_at: string;
  objective?: string | null;
  project_id?: string | null;
  effective_status?: string;
}

export interface Run {
  id: string;
  campaign_id: string;
  status: string;
  created_at: string;
}

export interface Attempt {
  id: string;
  run_id: string;
  status: string;
  created_at: string;
}

export interface WorkerSummary {
  worker_id: string;
  updated_at: string;
}

export interface ProviderSession {
  session_record_id: string;
  attempt_id: string;
  worker_id: string;
  generation: number;
  provider: string;
  model: string;
  provider_mode: string;
  state: string;
  provider_session_id: string;
  provider_directory: string;
  turn_id: string;
  input_tokens: number;
  output_tokens: number;
  total_tokens: number;
  cost_micros: number;
  usage_known: boolean;
  cleanup?: string;
  cleanup_receipt: string;
  error: string;
  created_at: string;
  updated_at: string;
}

export type CandidateFinalSource = "MODEL_FINAL" | "STAGNATION_SALVAGE";

export interface Candidate {
  id: string;
  attempt_id: string;
  action_spec_sha256: string;
  commit_sha: string;
  tree_sha: string;
  implementer_id: string;
  created_at: string;
  final_source: CandidateFinalSource;
}

export type GateOutcome =
  | "ACCEPTED"
  | "REPAIR_REQUIRED"
  | "BLOCKED"
  | "HUMAN_REQUIRED"
  | "NOT_TESTED";

export interface RepairAuthorization {
  repair_id: string;
  campaign_id: string;
  candidate_id: string;
  work_item_id: string;
  repair_trigger: string;
  risk_class: string;
  total_points: number;
  critical_count: number;
  blocking_count: number;
  warning_count: number;
  info_count: number;
  cycle_index: number;
  decision: "AUTHORIZED" | "DENIED" | "HUMAN_REQUIRED";
  reason_code: string;
  reason: string;
  policy_sha256: string;
  reviewer_receipt_id: string;
  created_at: string;
}

export interface Gate {
  candidate_id: string;
  outcome: GateOutcome;
  reasons: string[];
  decided_at: string;
  reviewerReceiptIds?: string[];
  repair_authorization?: RepairAuthorization | null;
  final_source?: CandidateFinalSource;
}

export interface CheapOpsReport {
  authority: string;
  summary: string;
  passed: number;
  failed: number;
  notTested: number;
  reviewerCount: number;
  verifierPresent: boolean;
  gateOutcome: string | null;
  gateReasons: string[];
  notes: string[];
}

export interface FactoryEvent {
  sequence: number;
  subject_id: string;
  kind: string;
  detail: string;
  recorded_at: string;
}

export interface LeadTask {
  task_id: string;
  campaign_id: string;
  request_id: string;
  unit_id: string;
  sequence: number;
  status: string;
  base_commit: string;
  depends_on: string[];
  run_id: string | null;
  attempt_id: string | null;
  candidate_id: string | null;
  candidate_commit: string | null;
  candidate_tree: string | null;
  updated_at: string;
}

export type ParticipantRole =
  | "IMPLEMENTER"
  | "LEAD"
  | "VERIFIER"
  | "REVIEWER"
  | "WORKER";

export type ParticipantObservation =
  | "CURRENT"
  | "STALE"
  | "FINAL"
  | "NOT_EXPOSED"
  | "UNKNOWN";

export interface ParticipantRoute {
  provider: string;
  model: string;
  mode: string | null;
}

export interface ParticipantUsage {
  input_tokens: number;
  output_tokens: number;
  total_tokens: number;
  cost_micros: number;
  usage_known: boolean;
}

export interface ParticipantSession {
  session_record_id: string;
  attempt_id: string;
  worker_id: string;
  generation: number;
  provider: string;
  model: string;
  provider_mode: string;
  state: string;
  provider_session_id: string | null;
  input_tokens: number;
  output_tokens: number;
  total_tokens: number;
  cost_micros: number;
  usage_known: boolean;
  cleanup: string;
  cleanup_receipt: string | null;
  error: string | null;
  created_at: string;
  updated_at: string;
}

export interface ParticipantEvidence {
  candidate_id: string | null;
  candidate_commit: string | null;
  candidate_tree: string | null;
  gate_outcome: string | null;
  gate_decided_at: string | null;
  verifier_receipt_id: string | null;
  reviewer_receipt_id: string | null;
}

export interface ParticipantRecord {
  participant_id: string;
  role: ParticipantRole;
  identity_kind: string;
  identity_id: string;
  principal_id: string | null;
  project_id: string | null;
  action_id: string | null;
  campaign_id: string | null;
  request_id: string | null;
  work_unit_id: string | null;
  run_id: string | null;
  attempt_id: string | null;
  attempt_generation: number | null;
  worker_id: string | null;
  requested_route: ParticipantRoute | null;
  observed_route: ParticipantRoute | null;
  route_provenance: string;
  session: ParticipantSession | null;
  status: string;
  status_source: string;
  lease_state: string;
  observation: ParticipantObservation;
  failure_reason: string | null;
  usage: ParticipantUsage | null;
  usage_provenance: string;
  evidence: ParticipantEvidence | null;
  model_call_count: number | null;
  model_call_state: string | null;
  observation_note: string;
  recorded_at: string;
  last_observed_at: string;
}

export interface ParticipantPageInfo {
  limit: number;
  offset: number;
  returned: number;
  has_more: boolean;
  order: string;
  as_of: string;
}

export interface ParticipantSource {
  role: ParticipantRole;
  source: string;
  note: string;
}

export interface ParticipantPage {
  participants: ParticipantRecord[];
  page: ParticipantPageInfo;
  sources: ParticipantSource[];
}

export interface ParticipantFilters {
  role?: string;
  provider?: string;
  status?: string;
  campaignId?: string;
  projectId?: string;
  participantId?: string;
  limit?: number;
  offset?: number;
}

export interface ProviderSessionContext {
  participant_id: string;
  session_record_id: string;
  attempt_id: string;
  run_id: string;
  campaign_id: string;
  worker_id: string;
  generation: number;
  provider: string;
  model: string;
  provider_mode: string;
  state: string;
  lease_state: string;
  cleanup: string;
  updated_at: string;
}

export interface ProviderToolEventView {
  sequence: number;
  call_ref: string;
  tool: string;
  tool_digest: string;
  decision: string;
  detail: string | null;
  detail_state: string;
  recorded_at: string;
  provenance: string;
}

export interface ProviderToolEventProjection {
  session: ProviderSessionContext;
  events: ProviderToolEventView[];
  after_sequence: number;
  limit: number;
  returned: number;
  next_sequence: number | null;
  has_more: boolean;
  discarded: number;
  source: string;
  note: string;
}

export type CandidateFileStatus = "ADDED" | "MODIFIED" | "DELETED";
export type CandidateDiffOmission =
  | "BINARY"
  | "TOO_LARGE"
  | "NOT_A_FILE"
  | "NON_UTF8"
  | "BUDGET";

export interface CandidateFileDiff {
  path: string;
  status: CandidateFileStatus;
  oldMode: string;
  newMode: string;
  additions: number;
  deletions: number;
  binary: boolean;
  omitted: CandidateDiffOmission | null;
  patch?: string;
  patchTruncated: boolean;
  patchBytes: number;
}

export interface CandidateDiffCandidateIdentity {
  id: string;
  attempt_id: string;
  action_spec_sha256: string;
  commit_sha: string;
  tree_sha: string;
  implementer_id: string;
  created_at: string;
  integration: boolean;
  lineage: string[];
}

export interface CandidateGateIdentity {
  candidate_id: string;
  outcome: string;
  reasons: string[];
  decided_at: string;
}

export interface CandidateDiffSummary {
  candidate_id: string;
  candidate: CandidateDiffCandidateIdentity;
  gate: CandidateGateIdentity | null;
  project_id: string;
  campaign_id: string;
  commit_sha: string;
  tree_sha: string;
  base_commit: string;
  base_tree_sha: string;
  changed_paths: string[];
  changed_paths_truncated: boolean;
  diff_stat: string;
  files: CandidateFileDiff[];
  returned_files: number;
  files_truncated: boolean;
  total_additions: number;
  total_deletions: number;
  patch_bytes: number;
  patch_truncated: boolean;
  source: string;
}

export interface CandidatePullRequest {
  number: number;
  title: string;
  state: "open" | "closed";
  draft: boolean;
  merged: boolean;
  mergeable: boolean | null;
  mergeableState: string;
  headRef: string;
  headSha: string;
  baseRef: string;
  baseSha: string;
  author: string | null;
  htmlUrl: string;
  changedFiles: number;
  additions: number;
  deletions: number;
  comments: number;
  createdAt: string;
  updatedAt: string;
}

export interface CandidateCheckRun {
  id: number;
  name: string;
  status: string;
  conclusion: string;
  app: string | null;
  detailsUrl: string;
  startedAt: string | null;
  completedAt: string | null;
}

export interface CandidateStatusContext {
  context: string;
  state: string;
  description: string;
  targetUrl: string;
}

export interface CandidatePullRequestChecks {
  headSha: string;
  state: "SUCCESS" | "PENDING" | "FAILURE" | "NO_CHECKS" | string;
  detail: string;
  ready: boolean;
  checkRuns: CandidateCheckRun[];
  checkRunsTruncated: boolean;
  combinedStatus: string;
  statuses: CandidateStatusContext[];
  statusesTruncated: boolean;
  fetchedAt: string;
}

export interface CandidatePullRequestComment {
  id: number;
  kind: "issue" | "review" | string;
  author: string | null;
  body: string;
  bodyTruncated: boolean;
  path: string | null;
  line: number | null;
  htmlUrl: string;
  createdAt: string;
}

export interface CandidatePullRequestCommentList {
  comments: CandidatePullRequestComment[];
  truncated: boolean;
  fetchedAt: string;
}

export interface CandidatePullRequestDiff {
  patch: string;
  bytes: number;
  truncated: boolean;
  fetchedAt: string;
}

export interface CandidatePullRequestStatus {
  campaign_id: string;
  candidate_id: string;
  candidate_commit_sha: string;
  candidate_tree_sha: string;
  project_id: string;
  gate: CandidateGateIdentity | null;
  binding: ProjectGitHubBinding;
  pull_request: CandidatePullRequest;
  checks: CandidatePullRequestChecks;
  head_matches_candidate: boolean;
  merge_ready: boolean;
  merge_blocked_reasons: string[];
  checked_at: string;
  source: string;
}

export interface CandidatePullRequestDiffResult {
  campaign_id: string;
  candidate_id: string;
  candidate_commit_sha: string;
  project_id: string;
  binding: ProjectGitHubBinding;
  pull_request: CandidatePullRequest;
  diff: CandidatePullRequestDiff;
  head_matches_candidate: boolean;
  source: string;
}

export interface CandidatePullRequestCommentsResult {
  campaign_id: string;
  candidate_id: string;
  project_id: string;
  binding: ProjectGitHubBinding;
  pull_request_number: number;
  comments: CandidatePullRequestCommentList;
  source: string;
}

export interface CandidatePullRequestCommentResult {
  campaign_id: string;
  candidate_id: string;
  project_id: string;
  pull_request_number: number;
  comment: CandidatePullRequestComment;
  recorded_at: string;
  source: string;
}

export interface CandidatePullRequestReviewResult {
  campaign_id: string;
  candidate_id: string;
  project_id: string;
  pull_request_number: number;
  reviewers: string[];
  requested_at: string;
  source: string;
}

export interface CandidatePullRequestMergeResult {
  campaign_id: string;
  candidate_id: string;
  project_id: string;
  pull_request_number: number;
  expected_head_sha: string;
  merged: boolean;
  merge_commit_sha: string;
  message: string;
  merged_at: string;
  source: string;
}

export interface CandidatePullRequestBindingResult {
  binding: ProjectGitHubBinding | null;
  sync_state: GitHubSyncState | null;
}

export interface CandidatePullRequestOpenResult {
  campaign_id: string;
  candidate_id: string;
  candidate_commit_sha: string;
  project_id: string;
  gate: CandidateGateIdentity | null;
  binding: ProjectGitHubBinding;
  pull_request: CandidatePullRequest;
  head_sha: string;
  base: string;
  opened_at: string;
  source: string;
}

export type DeliveryMode = "MANUAL" | "RISK_TIERED";
export type DeliveryRisk = "R0" | "R1" | "R2" | "R3" | "UNKNOWN";
export type DeliveryAttemptState =
  | "PENDING"
  | "AUTHORIZED"
  | "MERGING"
  | "MERGED"
  | "BLOCKED"
  | "NEEDS_ATTENTION"
  | "REVERTED";
export type DeliveryAuthorization = "POLICY_R0" | "CHARTER_R1" | "OWNER_MANUAL";
export interface CandidateSalvageEvidenceRecord {
  candidateId: string;
  commitSha: string;
  attemptId: string;
  workItemId: string;
  frozenChecks: number;
  passedChecks: number;
  written: boolean;
  decision: string;
  changedPaths: string[];
  checkReceiptIds: string[];
}

export type DeliveryIncidentState =
  | "OPEN"
  | "ACKNOWLEDGED"
  | "REVERT_PENDING"
  | "REVERTED"
  | "CLOSED";

export interface DeliveryPolicy {
  schemaVersion: number;
  projectId: string;
  revision: number;
  policySha256: string;
  mode: DeliveryMode;
  r1Enabled: boolean;
  autoMergeBaseBranch: string;
  manualBaseBranches: string[];
  requiredChecks: string[];
  mergeMethod: string;
  postMergeCheckRequired: boolean;
  postMergeCheckId: string;
  postMergeTimeoutSecs: number;
  killSwitch: boolean;
  createdBy: string;
  createdAt: string;
  expiresAt: string | null;
}

export interface DeliveryBlock {
  code: string;
  detail: string;
}

export interface DeliveryAttempt {
  attemptId: string;
  idempotencyKey: string;
  schemaVersion: number;
  operation: string;
  projectId: string;
  campaignId: string;
  candidateId: string;
  candidateSha: string;
  candidateTreeSha: string;
  contentDigest: string;
  gateRevision: string;
  gateOutcome: string;
  policyRevision: number;
  policySha256: string;
  riskClass: DeliveryRisk;
  authorization: DeliveryAuthorization | null;
  charterGrantId: string | null;
  pullRequestNumber: number | null;
  baseBranch: string;
  expectedHeadSha: string;
  observedHeadSha: string | null;
  observedBaseSha: string | null;
  mergeMethod: string;
  state: DeliveryAttemptState;
  mergeCommitSha: string | null;
  incidentId: string | null;
  postMergeCheckId: string | null;
  blockerCode: string | null;
  blockerDetail: string | null;
  createdAt: string;
  updatedAt: string;
  mergedAt: string | null;
}

export interface DeliveryDecisionRecord {
  decisionId: string;
  attemptId: string;
  candidateId: string;
  candidateSha: string;
  gateRevision: string;
  gateOutcome: string;
  policyRevision: number;
  policySha256: string;
  charterGrantId: string | null;
  riskClass: DeliveryRisk;
  expectedHeadSha: string;
  baseBranch: string;
  checksReadAt: string;
  branchProtectionReadAt: string;
  decision: "ALLOW" | "DENY";
  reasons: DeliveryBlock[];
  decidedAt: string;
}

export interface DeliveryCheckReceipt {
  attemptId: string;
  checkName: string;
  headSha: string;
  state: string;
  conclusion: string;
  requiredByProtection: boolean;
  observedAt: string;
}

export interface DeliveryPostMergeCheck {
  attemptId: string;
  checkId: string;
  mergeCommitSha: string;
  status: "PENDING" | "PASSED" | "FAILED" | "MISSING";
  detail: string;
  observedAt: string;
}

export interface DeliveryIncident {
  incidentId: string;
  projectId: string;
  attemptId: string;
  candidateId: string;
  mergeCommitSha: string;
  kind: string;
  state: DeliveryIncidentState;
  detail: string;
  createdAt: string;
  updatedAt: string;
  acknowledgedBy: string | null;
  acknowledgedAt: string | null;
  resolvedAt: string | null;
}

export interface DeliveryRevertRecord {
  revertId: string;
  incidentId: string;
  revertPrNumber: number;
  revertMergeSha: string;
  actor: string;
  rationale: string;
  createdAt: string;
}

export interface DeliveryIssueReceipt {
  receiptId: string;
  attemptId: string;
  issueLinkId: string | null;
  action: string;
  state: string;
  externalId: string | null;
  detail: string | null;
  recordedAt: string;
}

export interface DeliveryProjection {
  policy: DeliveryPolicy | null;
  attempts: DeliveryAttempt[];
  decisions: DeliveryDecisionRecord[];
  checkReceipts: DeliveryCheckReceipt[];
  postMergeChecks: DeliveryPostMergeCheck[];
  incidents: DeliveryIncident[];
  reverts: DeliveryRevertRecord[];
  issueReceipts: DeliveryIssueReceipt[];
}

export interface DeliveryProtection {
  protected: boolean;
  requiredStatusChecksStrict: boolean;
  requiredChecks: string[];
  requiredPullRequestReviews: boolean;
  requiredApprovingReviewCount: number;
  enforceAdmins: boolean;
  allowForcePushes: boolean;
  allowDeletions: boolean;
  requiredConversationResolution: boolean;
  fetchedAt: string;
}

export interface DeliveryStatus {
  campaignId: string;
  candidateId: string;
  candidateSha: string;
  projectId: string;
  riskClass: DeliveryRisk;
  finalSource: CandidateFinalSource;
  salvageRequiresHumanReview: boolean;
  salvageEvidence: CandidateSalvageEvidenceRecord | null;
  salvageError: string | null;
  gateOutcome: string | null;
  gateRevision: string | null;
  policy: DeliveryPolicy | null;
  binding: ProjectGitHubBinding | null;
  projection: DeliveryProjection;
  pullRequest: CandidatePullRequest | null;
  checks: CandidatePullRequestChecks | null;
  protection: DeliveryProtection | null;
  eligibility: {
    decision: "ALLOW" | "DENY";
    authorization: DeliveryAuthorization | null;
    reasons: DeliveryBlock[];
  } | null;
  liveError: string | null;
}

export interface DeliveryRunResult {
  attempt: DeliveryAttempt;
  policy: DeliveryPolicy;
  decision: DeliveryDecisionRecord;
  pullRequest: CandidatePullRequest | null;
  checks: CandidatePullRequestChecks | null;
  protection: DeliveryProtection | null;
  issueOutcome: IssueDeliveryOutcome | null;
  replayed: boolean;
}

export interface CandidateDeliveryOpenResult {
  campaign_id: string;
  candidate_id: string;
  operation: "OPEN_PR";
  pull_request: CandidatePullRequest;
  created: boolean;
  issue_delivery: IssueDeliveryOutcome | null;
  source: string;
}

export interface ProjectDeliveryPolicyView {
  policy: DeliveryPolicy | null;
  revisions: DeliveryPolicy[];
  binding: ProjectGitHubBinding | null;
  default_branch: string | null;
  merge_method: string;
  source: string;
}

export interface DeliveryPolicyWrite {
  enabled: boolean;
  r1_enabled: boolean;
  merge_method: "squash";
  required_checks: string[];
  post_merge_check_id: string;
  post_merge_timeout_secs: number;
  kill_switch: boolean;
  expires_at: string | null;
  manual_base_branches?: string[];
}

export interface DeliveryRevertResult {
  revert: DeliveryRevertRecord;
  source: string;
}

export type IssueRole = "PRIMARY" | "RELATED";
export type IssueLinkState =
  | "READY"
  | "QUEUED"
  | "IN_PROGRESS"
  | "NEEDS_ATTENTION"
  | "IN_REVIEW"
  | "DONE";
export type IssueDeliveryState =
  | "NONE"
  | "PENDING"
  | "COMMENTED"
  | "CLOSED"
  | "PARTIAL"
  | "FAILED"
  | "BLOCKED";
export type IssueDeliveryAction = "COMMENT" | "LABEL" | "CLOSE" | "FAILURE";
export type IssueLinkResolution = "UNRESOLVED" | "RESOLVED" | "PARTIAL";
export type IssueDeliveryEventStatus =
  | "PENDING"
  | "APPLIED"
  | "FAILED"
  | "BLOCKED";

export interface IssueDeliveryFailure {
  kind: string;
  detail: string;
  retryable: boolean;
}

export interface IssueDeliveryEvent {
  id: string;
  issueLinkId: string;
  campaignId: string | null;
  candidateId: string | null;
  action: IssueDeliveryAction;
  eventKey: string;
  marker: string | null;
  body: string | null;
  labelName: string | null;
  status: IssueDeliveryEventStatus;
  attempts: number;
  externalId: string | null;
  errorKind: string | null;
  errorDetail: string | null;
  lastAttemptAt: string | null;
  appliedAt: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface IssueLink {
  id: string;
  projectId: string;
  requestId: string;
  campaignId: string | null;
  candidateId: string | null;
  repositoryOwner: string;
  repositoryName: string;
  repositoryFullName: string;
  issueNumber: number;
  githubIssueId: number | null;
  issueTitle: string;
  role: IssueRole;
  state: IssueLinkState;
  deliveryState: IssueDeliveryState;
  resolution: IssueLinkResolution;
  workUnitId: string | null;
  pullRequestNumber: number | null;
  pullRequestUrl: string | null;
  mergeSha: string | null;
  mergedAt: string | null;
  createdAt: string;
  updatedAt: string;
  latestError: IssueDeliveryFailure | null;
}

export interface IssueLinkProjection extends IssueLink {
  events: IssueDeliveryEvent[];
}

export interface IssueLinkSummary {
  id: string;
  requestId: string;
  campaignId: string | null;
  candidateId: string | null;
  role: IssueRole;
  state: IssueLinkState;
  deliveryState: IssueDeliveryState;
  resolution: IssueLinkResolution;
  pullRequestNumber: number | null;
  pullRequestUrl: string | null;
  mergeSha: string | null;
  mergedAt: string | null;
  latestErrorKind: string | null;
  latestErrorDetail: string | null;
  latestErrorEventId: string | null;
}

export interface IssueDeliveryOutcome {
  campaignId: string;
  candidateId: string;
  attempted: number;
  applied: number;
  partial: number;
  failed: number;
  failures: IssueDeliveryFailure[];
  links: IssueLinkProjection[];
}

export interface CampaignDetail {
  campaign: Campaign;
  authorization: CampaignAuthorization | null;
  environment?: EnvironmentStateView | null;
  tasks: LeadTask[];
  runs: Run[];
  attempts: Attempt[];
  candidates: Candidate[];
  events: FactoryEvent[];
  linked_issues?: IssueLinkProjection[] | null;
}

export type ProgressHoldResolution =
  | "OPERATOR"
  | "VERIFIED_CHANGE"
  | "CANCELLED";

export interface ProgressHoldRecord {
  holdId: string;
  campaignId: string;
  workItemId: string;
  state: string;
  reason: string;
  checkpointId: string | null;
  createdAt: string;
  resolvedAt: string | null;
  resolution: ProgressHoldResolution | null;
  resolvedBy: string | null;
}

export interface ProgressWorkItemState {
  workItemId: string;
  stagnantCheckpoints: number;
  unsuccessfulReplans: number;
  verifiedAdvances: number;
  lastSequence: number;
}

export interface CampaignProgress {
  campaignId: string;
  state: {
    schemaVersion: number;
    workItems: Record<string, ProgressWorkItemState>;
  } | null;
  openHolds: ProgressHoldRecord[];
}

export interface ExecutionPolicyV2 {
  policyId: string;
  authorizationId: string;
  monetaryEnvelopeId: string;
  scopeSha256: string;
  progress: ExecutionProgressPolicy;
  operations: ExecutionOperationLimits;
}

/** Historical V1 caps. Readable provenance only; never current authority. */
export interface LegacyCampaignAuthorizationCaps {
  maxAttempts: number;
  maxSessions: number;
  maxTurns: number;
  maxInputTokens: number;
  maxOutputTokens: number;
  maxCostMicros: number;
  deadlineSecs: number;
}

export interface CampaignAuthorization {
  campaignId: string;
  authorizationId: string;
  riskClass: string;
  executionMode: string;
  actor: string;
  rationale: string;
  authorizedPaths: string[];
  provider: string;
  model: string;
  providerMode: string;
  delegationId: string;
  allowedTools: string[];
  schemaVersion: 1 | 2;
  /** Present for V2 revisions; never synthesized for a legacy V1 row. */
  policy: ExecutionPolicyV2 | null;
  /** Present only for historical V1 rows. */
  legacy: LegacyCampaignAuthorizationCaps | null;
  createdAt: string;
}

export type ReceiptResult =
  | "PASS"
  | "FAIL"
  | "CHANGES_REQUESTED"
  | "NOT_TESTED";
export type EvidenceKind = "EXECUTED" | "MOCKED" | "UNKNOWN";
export type QualityRole = "verifier" | "reviewer";

export type ReviewMechanism = "DETERMINISTIC" | "MODEL" | "CODEX_APP_SERVER";
export type FindingSeverity = "critical" | "blocking" | "warning" | "info";
export type FindingCategory =
  | "functional"
  | "architecture"
  | "security"
  | "testing"
  | "scope"
  | "other";

export interface ReviewFinding {
  id: string;
  severity: FindingSeverity;
  category: FindingCategory;
  message: string;
  points: number;
  rationale: string;
  evidenceRefs: string[];
}

export interface QualityReceipt {
  receipt_id: string;
  candidate_id: string;
  role: QualityRole;
  principal_id: string;
  action_spec_sha256: string;
  commit_sha: string;
  tree_sha: string;
  result: ReceiptResult;
  evidence: EvidenceKind;
  findings: ReviewFinding[];
  mechanism: ReviewMechanism;
  model_provider: string;
  model_name: string;
  model_reservation_id: string;
  model_request_sha256: string;
  input_tokens: number;
  output_tokens: number;
  total_tokens: number;
  cost_micros: number;
  usage_known: boolean;
  received_at: string;
}

export type ModelCallRole =
  | "lead"
  | "triage"
  | "planner"
  | "spec_manager"
  | "explorer"
  | "librarian"
  | "implementer"
  | "repairer"
  | "reviewer"
  | "operation_manager"
  | "evaluation";

export interface ModelCallRecord {
  reservation_id: string;
  role: ModelCallRole;
  principal_id: string;
  project_id: string;
  objective_id: string;
  scope_id: string;
  provider: string;
  model: string;
  purpose: string;
  request_sha256: string;
  input_tokens: number;
  output_tokens: number;
  total_tokens: number;
  cost_micros: number;
  max_cost_micros: number;
  usage_known: boolean;
  state: string;
  error: string;
  created_at: string;
  updated_at: string;
}

export interface ObservabilityStatus {
  enabled: boolean;
  cursor: number;
  exported: number;
  dropped: number;
  failed_attempts: number;
  pending: number;
  last_error: string | null;
}

interface ToolGatewayServer {
  id: string;
  transport: string;
}

interface ToolGatewayTool {
  id: string;
  server: string;
  readOnly: boolean;
  hint: string;
}

interface ToolGatewayCall {
  callId: string;
  workerId: string;
  attemptId: string;
  generation: number;
  role: string;
  tool: string;
  argsSha256: string;
  decision: "ALLOW" | "DENY";
  responseBytes: number;
  durationMs: number;
  error: string | null;
  createdAt: string;
}

export interface ToolGatewayStatus {
  enabled: boolean;
  servers: ToolGatewayServer[];
  tools: ToolGatewayTool[];
  maxCallsPerMinute: number;
  recentCalls: ToolGatewayCall[];
}

export interface Health {
  healthy: boolean;
  version: string;
}

export interface OverviewCounts {
  projects: number;
  actions: number;
  campaigns: number;
  runs: number;
  attempts: number;
  candidates: number;
  workers: number;
  lead_requests: number;
  authorized_campaigns: number;
  campaigns_awaiting_authorization: number;
  active_agents: number;
  unresolved_sessions: number;
  unresolved_model_calls: number;
  pending_decisions: number;
  blocked_signals: number;
}

export interface OverviewBudget {
  measured_session_cost_micros: number;
  measured_session_tokens: number;
  measured_model_cost_micros: number;
  measured_model_tokens: number;
  unmeasured_sessions: number;
  unmeasured_model_calls: number;
  unmeasured_bound_cost_micros: number;
  model_calls_sampled: number;
  note: string;
}

export interface OverviewRuntime {
  core_healthy: boolean;
  workers: number;
  active_agents: number;
  unresolved_sessions: number;
  unresolved_model_calls: number;
  observability: ObservabilityStatus;
}

export interface RecentAcceptedCandidate {
  candidate_id: string;
  campaign_id: string;
  commit_sha: string;
  decided_at: string;
  outcome: GateOutcome;
}

export type DecisionActionKind =
  | "resolve_model_call"
  | "approve_intake_plan"
  | "cancel_intake"
  | "withdraw_lead"
  | "cancel_campaign";

/**
 * A quick action exposed by Core's actionable decision projection. The browser
 * never invents an action: each `kind` maps to an existing authenticated Core
 * operation, and the exact identity fields are revalidated by Core.
 */
export interface DecisionAction {
  kind: DecisionActionKind | string;
  label: string;
  model_call_id?: string;
  intake_id?: string;
  lead_request_id?: string;
  campaign_id?: string;
  expected_plan_hash?: string;
  expected_profile_revision_id?: string;
  expected_profile_hash?: string;
}

export interface DecisionProject {
  id: string;
  name?: string | null;
  repository?: string | null;
  identity?: string | null;
}

export interface DecisionCampaign {
  id: string;
  status: string;
  effective_status?: string;
  objective?: string | null;
  project_id?: string | null;
  target: string;
}

export interface DecisionChange {
  summary: string;
  work_units?: number;
  paths?: string[];
  acceptance_criteria?: number;
  negative_cases?: number;
}

export interface DecisionRisk {
  class?: string | null;
  summary: string;
}

export interface DecisionBudget {
  max_attempts?: number;
  max_sessions?: number;
  max_turns?: number;
  max_input_tokens?: number;
  max_output_tokens?: number;
  max_cost_micros?: number;
  deadline_secs?: number;
  max_repair_cycles?: number;
  max_parallel?: number;
  max_wall_clock_secs?: number;
  timeout_secs?: number;
  cost_micros?: number;
  usage_known?: boolean;
  note?: string;
}

export interface DecisionPermissions {
  execution_mode?: string | null;
  allowed_paths?: string[];
  allowed_tools?: string[];
  delegation_id?: string | null;
  route?: ProviderRoute;
}

export interface DecisionImpact {
  budget?: DecisionBudget | null;
  permissions?: DecisionPermissions | null;
  note?: string | null;
}

export interface DecisionEvidence {
  label: string;
  value: string;
  reference?: string | null;
}

export interface DecisionItem {
  id: string;
  kind: string;
  severity: "critical" | "attention" | "info";
  actionable: boolean;
  title: string;
  detail: string;
  target: string;
  subject_id: string;
  updated_at: string;
  /** Exact Core projection revision used for optimistic concurrency checks. */
  revision?: string;
  project?: DecisionProject | null;
  campaign?: DecisionCampaign | null;
  change?: DecisionChange | null;
  risk?: DecisionRisk | null;
  impact?: DecisionImpact | null;
  evidence?: DecisionEvidence[];
  actions?: DecisionAction[];
  blocked_reason?: string | null;
  /** Legacy single-action projection retained for older fixtures. */
  action?: DecisionAction;
}

export interface OfficeOverview {
  as_of: string;
  source: string;
  counts: OverviewCounts;
  actions_by_status: Record<string, number>;
  campaigns_by_status: Record<string, number>;
  runs_by_status: Record<string, number>;
  gate_outcomes: Record<string, number>;
  budget: OverviewBudget;
  runtime: OverviewRuntime;
  recent_accepted: RecentAcceptedCandidate[];
  recent_decisions: DecisionItem[];
  recent_events: FactoryEvent[];
}

export interface DecisionList {
  items: DecisionItem[];
  as_of: string;
}

export interface NewProjectRequest {
  repository: string;
  idempotency_key: string;
  name?: string;
  default_branch?: string;
}

export interface NewActionRequest {
  project_id: string;
  objective: string;
  provider: string;
  model: string;
  idempotency_key: string;
  allowed_paths: string[];
  checks: SpecCheck[];
}

export interface ProjectConfig {
  projectId: string;
  revision: number;
  configHash: string;
  repository: string;
  baseCommit: string;
  allowedPaths: string[];
  excludedPaths?: string[];
  capabilities: string[];
  qualityProfile: string;
  active: boolean;
  updatedAt: string;
}

export interface UpdateProjectConfig {
  expectedRevision: number;
  allowedPaths: string[];
  excludedPaths?: string[];
  capabilities: string[];
  qualityProfile: string;
  active: boolean;
}

export type ProjectSyncState =
  | "UP_TO_DATE"
  | "BEHIND"
  | "DIVERGED"
  | "LOCAL_ONLY"
  | "FETCH_ERROR"
  | "UNKNOWN";

export interface ProjectSyncStatus {
  projectId: string;
  remoteUrl: string;
  branch: string;
  localBaseCommit: string;
  remoteCommit: string | null;
  state: ProjectSyncState;
  lastFetchedAt: string | null;
  lastError: string | null;
}

export interface ProjectConfigureResult {
  project: Project;
  config: ProjectConfig;
  discovery: unknown;
  summary: string;
}

export interface AutonomyBudgets {
  maxCostMicros: number;
  maxWallClockSecs: number;
  maxRepairCycles: number;
  maxToolInstalls: number;
}

export interface AutonomyCharter {
  schemaVersion: number;
  projectId: string;
  revision: number;
  scopeSummary: string;
  excludedPaths: string[];
  budgets: AutonomyBudgets;
  allowedExternalEffects: string[];
  reservedActions: string[];
  active: boolean;
  contentHash: string;
  createdAt: string;
}

export interface SaveAutonomyCharterInput {
  scopeSummary?: string;
  excludedPaths?: string[];
  budgets?: AutonomyBudgets;
  allowedExternalEffects?: string[];
  reservedActions?: string[];
}

export type LeadQuestionKind = "CHOICE" | "FREE_TEXT";

export type LeadQuestionStatus = "ASKED" | "ANSWERED" | "CANCELLED";

export interface LeadQuestion {
  questionId: string;
  kind: LeadQuestionKind;
  prompt: string;
  options: string[];
  required: boolean;
  status: LeadQuestionStatus;
  answer: string | null;
}

export interface LeadQuestionInput {
  prompt: string;
  kind: LeadQuestionKind;
  options?: string[];
  required?: boolean;
}

export interface PlanSummary {
  schemaVersion: number;
  requestId: string | null;
  what: string;
  changes: string[];
  toolsToInstall: string[];
  verificationSummary: string;
  riskSummary: string;
  externalEffects: string[];
  budgetSummary: string;
  questions: LeadQuestion[];
  digest: string;
}

export interface SavePlanSummaryQuestionInput {
  question_id: string;
  kind: LeadQuestionKind;
  prompt: string;
  options: string[];
  required: boolean;
  answer?: string | null;
  status?: LeadQuestionStatus;
}

/** Core accepts snake_case fields on the PlanSummary write route. */
export interface SavePlanSummaryInput {
  what?: string;
  changes?: string[];
  tools_to_install?: string[];
  verification_summary?: string;
  risk_summary?: string;
  external_effects?: string[];
  budget_summary?: string;
  questions?: SavePlanSummaryQuestionInput[];
}

export interface ProviderRoute {
  provider: string;
  model: string;
  mode: string;
}

export interface StandingDelegation {
  id: string;
  principalId: string;
  auditId: string;
  projectId: string;
  revision: number;
  contentHash: string;
  objectiveClasses: string[];
  allowedPaths: string[];
  capabilities: string[];
  riskClasses: string[];
  autonomousStart: boolean;
  autonomousRiskClasses: string[];
  route: ProviderRoute;
  maxAttempts: number;
  maxTimeoutSecs: number;
  maxRepairCycles: number;
  maxWallClockSecs: number;
  maxParallel: number;
  maxSessions: number;
  maxRequests: number;
  maxCumulativeSessions: number;
  maxCumulativeAttempts: number;
  expiresAt: string;
  revokedAt?: string;
}

export interface StandingDelegationV2 {
  id: string;
  principalId: string;
  auditId: string;
  projectId: string;
  revision: number;
  contentHash: string;
  objectiveClasses: string[];
  allowedPaths: string[];
  capabilities: string[];
  riskClasses: string[];
  autonomousStart: boolean;
  autonomousRiskClasses: string[];
  route: ProviderRoute;
  maxTimeoutSecs: number;
  maxParallel: number;
  operations: ExecutionOperationLimits;
  progress: ExecutionProgressPolicy;
  expiresAt: string;
  revokedAt?: string;
}

export interface DelegationUsage {
  delegation_id: string;
  requests: number;
  sessions: number;
  attempts: number;
}

export type DelegationProjection =
  | {
      schemaVersion: 2;
      delegation: StandingDelegationV2;
      usage: DelegationUsage | null;
    }
  | {
      schemaVersion: 1;
      historical: true;
      delegation: StandingDelegation;
      usage: DelegationUsage | null;
    };

export interface LeadRequestRecord {
  id: string;
  project_id: string;
  action_id: string;
  delegation_id: string;
  objective: string;
  request_hash: string;
  project_config_hash: string;
  state: string;
  assessment_mechanism: string | null;
  failure_reason: string | null;
  campaign_id: string | null;
  created_at: string;
  updated_at: string;
}

export interface LeadWithdrawalRecord {
  request_id: string;
  principal_id: string;
  principal_label: string | null;
  reason: string;
  created_at: string;
}

export interface LeadAssessmentRecord {
  id: string;
  request_id: string;
  mechanism: string;
  assessment_json: string;
  schema_sha256: string;
  created_at: string;
}

export interface LeadProposalRecord {
  id: string;
  request_id: string;
  assessment_id: string;
  proposal_json: string;
  proposal_hash: string;
  created_at: string;
}

export interface FrozenLeadPlanRecord {
  id: string;
  request_id: string;
  proposal_id: string;
  plan_hash: string;
  config_hash: string;
  delegation_hash: string;
  created_at: string;
}

export interface LeadRequestProjection {
  request: LeadRequestRecord;
  assessment: LeadAssessmentRecord | null;
  proposal: LeadProposalRecord | null;
  plan: FrozenLeadPlanRecord | null;
  start_binding: LeadStartBinding | null;
  model_calls: ModelCallRecord[];
}

export interface LeadStartBinding {
  request_hash: string;
  plan_hash: string;
  spec_sha256: string;
  config_hash: string;
  delegation_hash: string;
  profile_revision_id: string | null;
  profile_hash: string | null;
}

export interface EffortEstimateView {
  status: string;
  unit: string;
  minPersonHours: number;
  maxPersonHours: number;
  assumptions: string[];
  unknownReason: string;
}

export interface LeadAssessmentView {
  schemaRevision: number;
  projectId: string;
  actionId: string;
  requestId: string;
  evidenceRefs: string[];
  intent: string;
  complexity: string;
  effortEstimate: EffortEstimateView;
  knowledgeGaps: string[];
  changeImpact: string[];
  validationNeeds: string[];
  assumptions: string[];
  uncertainty: string[];
  suggestedNextAction: string;
}

export interface LeadWorkUnitView {
  id: string;
  kind: string;
  description: string;
  dependsOn: string[];
  allowedPaths: string[];
  capabilities: string[];
  acceptanceCriteria: SpecCheck[];
  negativeCases: SpecCheck[];
}

export interface LeadPlanProposalView {
  projectId: string;
  actionId: string;
  baseRevision: string;
  projectConfigHash: string;
  objective: string;
  class: string;
  assumptions: string[];
  risks: string[];
  acceptanceCriteria: SpecCheck[];
  negativeCases: SpecCheck[];
  qualityProfile: string;
  riskClass: string;
  budget: { maxAttempts: number; timeoutSecs: number };
  route: ProviderRoute;
  maxRepairCycles: number;
  maxWallClockSecs: number;
  maxParallel: number;
  maxSessions: number;
  workUnits: LeadWorkUnitView[];
}

export interface NewLeadRequest {
  project_id: string;
  action_id: string;
  delegation_id: string;
  objective: string;
  project_config_hash: string;
  idempotency_key: string;
}

export type IntakeMode = "REVIEW_PLAN" | "AUTONOMOUS";

export type IntakeState =
  | "SUBMITTED"
  | "ASSESSING"
  | "PLAN_READY"
  | "AWAITING_APPROVAL"
  | "EXECUTING"
  | "BLOCKED"
  | "FAILED"
  | "COMPLETED"
  | "CANCELLED"
  | "ASSESSED";

export interface IntakeProfileReference {
  id: string;
  revisionId: string;
  revision: number;
  name: string;
  contentHash: string;
}

export interface IntakeAuthorizationState {
  required: boolean;
  available: boolean;
  reason: string | null;
}

export interface IntakeMessage {
  id: string;
  role: string;
  body: string;
  createdAt: string;
  /** Present when this message started a follow-up request. */
  followUpRequestId?: string | null;
}

export interface IntakeRequestSummary {
  id: string;
  projectId: string;
  objective: string;
  mode: IntakeMode;
  state: IntakeState;
  stateDetail: string | null;
  profile: IntakeProfileReference;
  actionId: string;
  delegationId: string;
  leadRequestId: string;
  campaignId: string | null;
  /** Present when this request was started by an operator follow-up message. */
  parentRequestId?: string | null;
  authorization: IntakeAuthorizationState;
  campaignStatus?: string | null;
  gateOutcome?: GateOutcome | null;
  createdAt: string;
  updatedAt: string;
}

export interface ParticipantPlanReadinessView {
  required: boolean;
  present: boolean;
  ready: boolean;
  workGraphState:
    | "PLANNED"
    | "PLANNED_PENDING"
    | "WORK_GRAPH_NOT_PLANNED"
    | "NOT_REQUIRED";
  reviewerCount: number;
  requiredReviewerCount: number;
  reviewerRoles: AgenticReviewerRole[];
  requiredRoles: AgenticReviewerRole[];
  missingRoles: AgenticReviewerRole[];
  unexpectedRoles: AgenticReviewerRole[];
  missingAssignments: AgenticReviewerRole[];
  graphStale: boolean;
  problems: string[];
}

export type EnvironmentPlanStatus =
  | "DRAFT"
  | "CORE_VALIDATED"
  | "LEAD_APPROVED"
  | "FROZEN"
  | "REJECTED"
  | "BLOCKED"
  | "MISSING";

export interface EnvironmentBlockerView {
  code: string;
  message: string;
}

export interface EnvironmentConventionPinView {
  name: string;
  value: string;
  source: string;
}

export interface EnvironmentConventionFileView {
  path: string;
  kind: string;
  sha256: string;
  precedence: string;
  pins: EnvironmentConventionPinView[];
}

export interface EnvironmentConventionCommandView {
  name: string;
  argv: string[];
  cwd: string;
  source: string;
}

export interface EnvironmentConventionConflictView {
  name: string;
  detail: string;
  sources: string[];
  values: string[];
}

export interface EnvironmentConventionsView {
  schemaVersion: number;
  projectId: string;
  baseCommit: string;
  conventionsSha256: string;
  scannedAt: string;
  files: EnvironmentConventionFileView[];
  commands: EnvironmentConventionCommandView[];
  conflicts: EnvironmentConventionConflictView[];
  truncated: boolean;
  skippedEntries: number;
  provenance: string;
  existingEnvironment: string;
}

export interface EnvironmentToolchainView {
  id: string;
  version: string;
  source: string;
  evidence: string[];
}

export interface EnvironmentPackageView {
  name: string;
  version: string;
  license: string;
  source: string;
  attr: string;
  sha256: string;
  unfree: boolean;
  attribution: string;
}

export interface EnvironmentServiceView {
  name: string;
  version: string;
  ephemeral: boolean;
  network: string;
  port: number | null;
}

export interface EnvironmentCommandView {
  argv: string[];
  cwd: string;
  timeoutSecs: number;
  expectExit: number;
}

export interface EnvironmentBrowserView {
  name: string;
  version: string;
  source: string;
}

export interface EnvironmentFileView {
  path: string;
  sha256: string;
  origin: string;
  content?: string;
}

export interface EnvironmentNixView {
  nixpkgs: string;
  inputs: Array<{ name: string; url: string; sha256: string }>;
  allowUnfree: boolean;
  sandbox: {
    sandbox: boolean;
    impure: boolean;
    hostMounts: string[];
    privileged: boolean;
    hostNetwork: boolean;
    hostSockets: string[];
  };
}

export interface EnvironmentResourceLimitsView {
  cpu: number;
  memoryMiB: number;
  diskMiB: number;
  pids: number;
  timeoutSecs: number;
}

export interface EnvironmentNetworkView {
  build: string;
  fetch: string;
  fetchAllowlist: string[];
}

export interface EnvironmentLicenseEntryView {
  name: string;
  version: string;
  license: string;
  source: string;
  sha256: string;
  unfree: boolean;
  ownerOverrideId: string | null;
  attribution: string;
}

export interface EnvironmentUnfreeOverrideView {
  id: string;
  package: string;
  version: string;
  license: string;
  planSha256: string;
  reason: string;
  decisionId: string;
  expiresAt: string;
}

export interface EnvironmentLicenseInventoryView {
  schemaVersion: number;
  policyRevision: string;
  allowUnfree: boolean;
  entries: EnvironmentLicenseEntryView[];
  overrides: EnvironmentUnfreeOverrideView[];
  blockers: EnvironmentBlockerView[];
  inventorySha256: string;
  sbomSha256: string;
}

export interface EnvironmentBuilderDescriptorView {
  image: string;
  digest: string;
  platform: string;
  policyRevision: string;
  status: string;
}

export interface EnvironmentBuildReceiptView {
  schemaVersion: number;
  receiptId: string;
  specSha256: string;
  platform: string;
  builderImage: string;
  builderImageDigest: string;
  builderPolicyRevision: string;
  status: string;
  storePath: string;
  outputSha256: string;
  logRef: string;
  sandboxAttestation: Record<string, boolean>;
  blockers: EnvironmentBlockerView[];
  durationMs: number;
  createdAt: string;
}

export interface EnvironmentReviewModelCallView {
  mechanism: string;
  provider: string;
  model: string;
  reservationId: string;
  requestSha256: string;
  inputTokens: number;
  outputTokens: number;
  totalTokens: number;
  costMicros: number;
  usageKnown: boolean;
}

export interface EnvironmentPlanReviewView {
  schemaVersion: number;
  reviewId: string;
  requestId: string;
  actionId: string;
  planId: string;
  planSha256: string;
  planRevision: number;
  riskClass: string;
  reviewerRole: string;
  principalId: string;
  recordedBy: string;
  decision: string;
  rationale: string;
  constraints: string[];
  decidedAt: string;
  evidenceRefs: string[];
  modelCall: EnvironmentReviewModelCallView;
}

export interface EnvironmentPlanView {
  schemaVersion: number;
  planId: string;
  projectId: string;
  requestId: string;
  actionId: string;
  campaignId: string | null;
  baseCommit: string;
  conventionsSha256: string;
  conventions: EnvironmentConventionsView;
  riskClass: string;
  status: EnvironmentPlanStatus;
  revision: number;
  source: string;
  toolchains: EnvironmentToolchainView[];
  packages: EnvironmentPackageView[];
  services: EnvironmentServiceView[];
  commands: Record<string, EnvironmentCommandView>;
  browsers: EnvironmentBrowserView[];
  files: EnvironmentFileView[];
  nix: EnvironmentNixView;
  resources: EnvironmentResourceLimitsView;
  network: EnvironmentNetworkView;
  licenseInventory: EnvironmentLicenseInventoryView;
  licenseInventorySha256: string;
  builder: EnvironmentBuilderDescriptorView;
  leadReview: EnvironmentPlanReviewView | null;
  blockers: EnvironmentBlockerView[];
  commandsRationale: string;
  planSha256: string;
  createdAt: string;
}

export interface EnvironmentSpecView {
  schemaVersion: number;
  specId: string;
  specSha256: string;
  projectId: string;
  requestId: string;
  actionId: string;
  campaignId: string | null;
  baseCommit: string;
  planId: string;
  planSha256: string;
  conventionsSha256: string;
  reviewId: string;
  platform: string;
  nixVersion: string;
  devenvVersion: string;
  flakeLockSha256: string;
  devenvLockSha256: string;
  licenseInventorySha256: string;
  sbomSha256: string;
  builderImage: string;
  builderImageDigest: string;
  resourcePolicy: EnvironmentResourceLimitsView;
  networkPolicy: EnvironmentNetworkView;
  status: string;
  frozenAt: string;
}

export interface EnvironmentStateView {
  required: boolean;
  status: EnvironmentPlanStatus | string;
  plan: EnvironmentPlanView | null;
  planId: string | null;
  planSha256: string | null;
  planRevision: number | null;
  conventions: EnvironmentConventionsView | null;
  reviews: EnvironmentPlanReviewView[];
  leadApproval: EnvironmentPlanReviewView | null;
  spec: EnvironmentSpecView | null;
  specSha256: string | null;
  builder: {
    descriptor: EnvironmentBuilderDescriptorView | null;
    receipt: EnvironmentBuildReceiptView | null;
  };
  licenseInventory: EnvironmentLicenseInventoryView | null;
  blockers: EnvironmentBlockerView[];
}

export interface PlanningReadinessView {
  lane: PlanningLane;
  artifacts: PlanningArtifactRecord[];
  review: PlanReviewRecord | null;
  reviewCurrent: boolean;
  reviewRevision: number | null;
  workflow: PlanningWorkflowRun | null;
  missingArtifacts: string[];
  participantPlan: ParticipantPlanReadinessView;
  reviewStatus: string | null;
  reviewApproved: boolean;
  materialsReady: boolean;
  ready: boolean;
  startReady: boolean;
}

export interface IntakeRequestProjection extends IntakeRequestSummary {
  assessment: LeadAssessmentView | null;
  proposal: LeadPlanProposalView | null;
  plan: FrozenLeadPlanRecord | null;
  planning?: PlanningReadinessView;
  participantPlan?: ParticipantPlanReadinessView;
  specifications: AgenticSpecification[];
  environment?: EnvironmentStateView | null;
  campaign: CampaignDetail | null;
  messages: IntakeMessage[];
  /** The single follow-up request started from this terminal request. */
  followUpRequest?: IntakeRequestSummary | null;
  linked_issues?: IssueLinkProjection[] | null;
}

export type RequestFundingVerdict =
  | "ADMITTED_FOR_REQUEST"
  | "SCOPE_REQUIRED"
  | "ADMISSION_MISSING"
  | "ADMISSION_INACTIVE"
  | "ADMISSION_EXPIRED"
  | "OWNER_ASSUMPTION_INVALID"
  | "PROVIDER_NOT_CONFIGURED"
  | "PROVIDER_DISABLED"
  | "SCOPE_MISMATCH"
  | "ROUTE_MISMATCH"
  | "SETTINGS_REVISION_MISMATCH"
  | "NON_CANONICAL_ROUTE"
  | "ROUTE_NOT_ADMITTED"
  | "EXTRA_USAGE_NOT_DISABLED"
  | "BINDING_REQUIRED";

export interface RequestFundingScope {
  intakeRequestId: string;
  leadRequestId: string;
  complete: boolean;
}

export interface RequestFundingRouteView {
  role: string;
  provider: string;
  model: string;
  settingsRevision: string;
  transport: string;
  valid: boolean;
}

export interface RequestFundingDeclarationView {
  declarationId: string;
  role: string;
  provider: string;
  model: string;
  settingsRevision: string;
}

export interface RequestFundingAdmissionView {
  admissionId: string;
  state: string;
  provider: string;
  model: string;
  settingsRevision: string;
  validUntilMs: number;
  campaignId: string | null;
  extraUsage: "DISABLED" | "UNKNOWN";
  confirmedBy: string;
  statement: string;
  ownerExtraUsageDeclarations: RequestFundingDeclarationView[];
  routes: RequestFundingRouteView[];
  receiptSha256: string;
}

export interface RequestFundingStatus {
  schemaVersion: number;
  scope: RequestFundingScope;
  provider: string;
  model: string;
  requestScoped: boolean;
  coreVerifiable: boolean;
  requestScopedAdmissible: boolean;
  verdict: RequestFundingVerdict;
  admission: RequestFundingAdmissionView | null;
  missingEvidence: string[];
  recovery: string;
  provenance: string[];
  note: string;
}

export type SubscriptionFundingStatus = {
  scope: "UNSCOPED_PROVIDER_STATUS";
  requestScoped: false;
  provider: string;
  kind: string;
  route: string;
  configured: boolean;
  enabled: boolean;
  model: string;
  settingsRevision: number;
  authenticationClass: string;
  coreVerifiable: false;
  admissible: false;
  entitlement: string;
  extraUsage: string;
  balanceFallback: string;
  noChargeRoute: string;
  quota: { state: string; reason: string };
  missingEvidence: string[];
  note: string;
};

export interface RequestEnvironmentConstraints {
  nixpkgs?: string;
  toolchains?: Array<{
    id: string;
    version: string;
    source?: string;
    evidence?: string[];
  }>;
  packages?: Array<{
    name: string;
    version: string;
    license: string;
    source?: string;
    attr?: string;
    sha256?: string;
    unfree?: boolean;
    attribution?: string;
  }>;
  services?: Array<{
    name: string;
    version: string;
    ephemeral?: boolean;
    network?: "LOOPBACK";
    port?: number | null;
  }>;
  browsers?: Array<{ name: string; version: string; source?: string }>;
  resources?: {
    cpu: number;
    memoryMib: number;
    diskMib: number;
    pids: number;
    timeoutSecs: number;
  };
}

export interface NewIntakeRequest {
  project_id: string;
  objective: string;
  execution_profile_id?: string;
  mode: IntakeMode;
  idempotency_key: string;
  issue_keys?: {
    owner: string;
    repo: string;
    number: number;
    role?: "PRIMARY" | "RELATED";
  }[];
  environment_constraints?: RequestEnvironmentConstraints;
}

export interface ApproveIntakeRequest {
  expected_plan_hash: string;
  /** Exact frozen profile revision guard; Core rejects a stale revision. */
  expected_profile_revision_id?: string;
  expected_profile_hash?: string;
  rationale: string;
  principal_label?: string;
  idempotency_key?: string;
  subscription_admission_id?: string;
}

export interface IntakeMessageRequest {
  body: string;
  idempotency_key: string;
}

export interface IntakeRequestFilters {
  state?: IntakeState;
  projectId?: string;
  limit?: number;
  offset?: number;
}

export interface IntakeExecutionPolicyTerms {
  objectiveClasses: string[];
  riskClasses: string[];
  autonomousStart: boolean;
  validityDays: number;
  /** Bounded concurrent implementation capacity, not lifetime work. */
  maxParallel: number;
  /** Per-operation timeout, not a universal Campaign deadline. */
  maxTimeoutSecs: number;
  progress: ExecutionProgressPolicy;
  operations: ExecutionOperationLimits;
}

export interface IntakeExecutionPolicyScope {
  project: {
    id: string;
    configHash: string;
    repository: string;
    baseCommit: string;
    allowedPaths: string[];
    capabilities: string[];
    qualityProfile: string;
  } | null;
  profile: {
    id: string;
    revisionId: string;
    revision: number;
    name: string | null;
    contentHash: string;
    executable?: boolean;
    warnings?: string[];
    operations: ExecutionOperationLimits | null;
    progress: ExecutionProgressPolicy | null;
    autoStart: { enabled: boolean; riskClasses: ExecutionRiskClass[] } | null;
    reviewPolicy?: ExecutionReviewPolicy | null;
    grantTerms: IntakeExecutionPolicyTerms | null;
  } | null;
}

export type AgenticRequestKind =
  | "INFORMATIONAL"
  | "AUDIT"
  | "CHANGE"
  | "REPAIR";
export type AgenticRoute =
  | "NO_AGENT"
  | "DIRECT"
  | "DELEGATED"
  | "FORMAL_SPEC"
  | "REPAIR";
export type AgenticAssurance = "NONE" | "STANDARD" | "ELEVATED" | "CRITICAL";

export interface AgenticStackProfile {
  languages: string[];
  frameworks: string[];
  runtimes: string[];
  packageManagers: string[];
  buildTools: string[];
  data: string[];
  testFrameworks: string[];
  browser: string[];
  infra: string[];
  securitySensitive: string[];
  conventions: string[];
  evidenceRefs: string[];
  confidence: string;
  unknowns: string[];
}

export interface AgenticAssignment {
  role: string;
  specialization: string;
  count: number;
  readOnly: boolean;
  toolPack: string[];
}

export interface AgenticContextPolicy {
  compactAtPercent: number;
  maxConsecutiveCompactions: number;
  handoffAtStableMilestone: boolean;
  requireProbeAfterHandoff: boolean;
}

export interface AgenticParticipantPlanRecord {
  requestId: string;
  graphSha256: string | null;
  route: string;
  assurance: string;
  workUnits: number;
  reviewerCount: number;
  planJson: string;
  planSha256: string;
  createdAt: string;
  updatedAt: string;
}

export interface AgenticUnitAssignment {
  unitId: string;
  specialization: string;
  paths: string[];
  provider: string | null;
  model: string | null;
  providerMode: string | null;
}

export type AgenticReviewerRole =
  | "FUNCTIONAL"
  | "ARCHITECTURE"
  | "CODE_QUALITY"
  | "SECURITY"
  | "TESTING"
  | "OPERABILITY";

export interface AgenticReviewerAssignment {
  role: AgenticReviewerRole;
  principalId: string;
  provider: string;
  model: string;
}

export interface AgenticReviewerReceipt {
  receiptId: string;
  principalId: string;
  role: AgenticReviewerRole | null;
  result: string;
  evidence: string;
}

export interface AgenticReviewerEvidence {
  requiredReviewerCount: number;
  requiredRoles: AgenticReviewerRole[];
  assignedPrincipals: AgenticReviewerAssignment[];
  independentReviewerCount: number;
  receipts: AgenticReviewerReceipt[];
}

export interface AgenticParticipantPlan {
  route: AgenticRoute;
  assurance: AgenticAssurance;
  assignments: AgenticAssignment[];
  contextPolicy: AgenticContextPolicy;
  reasons: string[];
  unitAssignments: AgenticUnitAssignment[];
  reviewerCount: number;
  reviewerRoles: AgenticReviewerRole[];
  reviewerAssignments: AgenticReviewerAssignment[];
}

export interface AgenticSpecification {
  id: string;
  description: string;
  kind: string;
  allowedPaths: string[];
  capabilities: string[];
  dependsOn: string[];
  status: string;
}

export interface AgenticTriage {
  requestKind: AgenticRequestKind;
  route: AgenticRoute;
  assurance: AgenticAssurance;
  mechanism: string;
  reasons: string[];
  unknowns: string[];
}

export interface AgenticPortfolioEntry {
  id: string;
  projectId: string;
  objective: string;
  mode: string;
  state: string;
  route: AgenticRoute;
  assurance: AgenticAssurance;
  requestKind: AgenticRequestKind;
  workUnits: number;
  participantCount: number;
  participantState?:
    | "PLANNED"
    | "PLANNED_PENDING"
    | "NOT_REQUIRED"
    | "WORK_GRAPH_NOT_PLANNED";
  stackLanguages: string[];
  directorId: string;
  operationManagerId: string;
  priority: number;
  operationStatus: string;
  worktreePolicy: string;
  updatedAt: string;
}

export interface RepairCampaignResult {
  requestId: string;
  projectId: string;
  candidateId: string;
  baseCommit: string;
  profileId: string;
  mode: string;
  grantDelegationId: string;
  replayed: boolean;
}

export interface AgenticUsage {
  inputTokens: number;
  outputTokens: number;
  totalTokens: number;
  costMicros: number;
  usageKnown: boolean;
}

export interface AgenticSemanticAssessment {
  provider: string;
  model: string;
  createdAt: string;
  usage: {
    inputTokens: number;
    outputTokens: number;
    totalTokens: number;
    costMicros: number;
    usageKnown: boolean;
  };
  recommendation: {
    requestKind: AgenticRequestKind;
    route: AgenticRoute;
    assurance: AgenticAssurance;
    skillNeeds: string[];
    unknowns: string[];
  };
}

export type PlanningLane = "DIRECT" | "DELEGATED" | "FORMAL_SPEC" | "REPAIR";

export type PlanReviewStatus =
  | "PENDING"
  | "AUTO_APPROVED"
  | "OWNER_APPROVED"
  | "CHANGES_REQUESTED"
  | "REJECTED";

export interface PlanningArtifactRecord {
  requestId: string;
  kind: string;
  revision: number;
  contentJson: string;
  contentSha256: string;
  createdAt: string;
}

export interface PlanReviewRecord {
  id: string;
  requestId: string;
  planRevision: number;
  planSha256: string;
  status: PlanReviewStatus;
  principalId: string;
  rationale: string;
  points: number;
  reviewedAt: string;
}

/**
 * Core records an owner plan decision before it prepares the environment, so
 * the response carries the durable decision (`reviewRecorded`) and whether the
 * Lead rejected the prepared environment (`environmentBlocked`). Both are
 * optional on the wire: absence means Core did not report the fact, and Office
 * must not infer it from the HTTP status.
 */
export interface AgenticPlanReviewOutcome {
  review: PlanReviewRecord;
  reviewRecorded?: boolean;
  environmentBlocked?: boolean;
  workflow: PlanningWorkflowRun | null;
}

/**
 * A decision Core confirms as recorded even when the later environment phase
 * failed. This is the only proof Office accepts: the real `reviewRecorded`
 * field of a real error body. It grants no recovery or execution authority.
 */
export interface RecordedPlanReview {
  reviewRecorded: true;
  environmentBlocked: boolean;
  /** PLAN revision the recorded review binds; null when absent or malformed. */
  reviewRevision: number | null;
  message: string;
  code: string | null;
}

export interface FindingDispositionRecord {
  id: string;
  requestId: string;
  candidateId: string | null;
  findingId: string;
  route: string;
  status: "OPEN" | "RESOLVED" | "REFUTED";
  reviewerPrincipal: string;
  resolvedBy: string;
  evidenceRefs: string[];
  ownerPrincipal: string | null;
  ownerDecision: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface PlanningWorkflowRun {
  id: string;
  requestId: string;
  campaignId: string | null;
  state: string;
  revision: number;
  planSha256: string;
  createdAt: string;
  updatedAt: string;
}

export type WorkflowStateCode =
  | "SUBMITTED"
  | "ASSESSING"
  | "PLANNED"
  | "PLAN_REVIEW"
  | "FROZEN"
  | "EXECUTING"
  | "VERIFYING"
  | "REVIEWING"
  | "GATE"
  | "REPAIRING"
  | "REPLANNING"
  | "CONVERGING"
  | "ACCEPTED"
  | "BLOCKED"
  | "FAILED"
  | "CANCELLED";

export type WorkflowStepStatusCode =
  | "PENDING"
  | "RUNNING"
  | "SUCCEEDED"
  | "FAILED"
  | "BLOCKED";

export type TraceAlertKind =
  | "DUPLICATE_SEQUENCE"
  | "MISSING_TRANSITION"
  | "OPEN_STEP"
  | "TERMINAL_STATE"
  | "NON_TERMINAL_STATE"
  | "TRACE_TRUNCATED"
  | "STEP_TRUNCATED"
  | "REPLAY_REJECTED"
  | "STATE_DIVERGENCE"
  | "NO_EVENTS"
  | "MALFORMED_EVENT";

export type TraceAlertSeverity = "INFO" | "WARNING" | "CRITICAL";

export interface TraceAlert {
  kind: TraceAlertKind;
  severity: TraceAlertSeverity;
  sequence: number | null;
  stepId: string | null;
  occurrences: number | null;
  expectedFrom: WorkflowStateCode | null;
  observedFrom: WorkflowStateCode | null;
  expectedState: WorkflowStateCode | null;
  observedState: WorkflowStateCode | null;
}

export interface ReplayEventView {
  sequence: number;
  requestId: string;
  runId: string;
  stepId: string | null;
  kind: string;
  stateFrom: WorkflowStateCode | null;
  stateTo: WorkflowStateCode | null;
  payloadSha256: string;
  recordedAt: string;
}

export interface ReplayCheckpointView {
  sequence: number;
  stepId: string | null;
  state: WorkflowStateCode | null;
  payloadSha256: string;
  recordedAt: string;
}

export interface OpenStepView {
  stepId: string;
  status: WorkflowStepStatusCode;
  lastSequence: number;
}

export interface DuplicateSequenceView {
  sequence: number;
  occurrences: number;
}

export interface MissingTransitionView {
  sequence: number;
  expectedFrom: WorkflowStateCode;
  observedFrom: WorkflowStateCode;
}

export interface ReplayTraceView {
  events: ReplayEventView[];
  finalState: WorkflowStateCode | null;
  terminal: boolean;
  checkpoints: ReplayCheckpointView[];
  openSteps: OpenStepView[];
  duplicateSequences: DuplicateSequenceView[];
  missingTransitions: MissingTransitionView[];
}

export interface TraceEventView {
  sequence: number;
  stepId: string | null;
  kind: string;
  stateFrom: WorkflowStateCode | null;
  stateTo: WorkflowStateCode | null;
  payloadSha256: string;
  recordedAt: string;
  payload: unknown;
}

export interface TraceStepView {
  stepId: string;
  kind: string;
  status: WorkflowStepStatusCode;
  attempt: number;
  inputSha256: string;
  outputSha256: string;
  createdAt: string;
  updatedAt: string;
  open: boolean;
  lastSequence: number | null;
}

export interface TraceRunView {
  id: string;
  requestId: string;
  campaignId: string | null;
  state: WorkflowStateCode;
  revision: number;
  planSha256: string;
  createdAt: string;
  updatedAt: string;
}

export interface WorkflowTraceView {
  requestId: string;
  run: TraceRunView | null;
  trace: ReplayTraceView | null;
  events: TraceEventView[];
  steps: TraceStepView[];
  alerts: TraceAlert[];
  terminal: boolean;
  eventLimit: number;
  truncated: boolean;
  stepLimit: number;
  stepsTruncated: boolean;
  replayError: string | null;
}

export interface AgenticPlanningProjection {
  lane: PlanningLane;
  signals: {
    objective: string;
    greenfield: boolean;
    large: boolean;
    missingDocs: boolean;
    missingStack: boolean;
    architectureUncertainty: boolean;
    publicContract: boolean;
    dataOrSchema: boolean;
    securityBoundary: boolean;
    crossModule: boolean;
    changedFiles: number;
    expectedUnits: number;
    explicitRepair: boolean;
  };
  artifacts: PlanningArtifactRecord[];
  review: PlanReviewRecord | null;
  reviewCurrent: boolean;
  reviewRevision: number | null;
  workflow: PlanningWorkflowRun | null;
  missingArtifacts: string[];
  participantPlan: ParticipantPlanReadinessView;
  reviewStatus: string | null;
  reviewApproved: boolean;
  materialsReady: boolean;
  ready: boolean;
  startReady: boolean;
}

export interface AgenticRequestDetail {
  request: {
    id: string;
    projectId: string;
    objective: string;
    mode: string;
    state: string;
    profile: { id: string; revision: number; name: string };
    createdAt: string;
    updatedAt: string;
  };
  lead: {
    state: string;
    campaignId: string | null;
    failureReason: string | null;
  };
  assessmentReady: boolean;
  leadPlanReady: boolean;
  actionSpecReady: boolean;
  triage: AgenticTriage;
  planningLane: PlanningLane;
  planning: {
    artifacts: PlanningArtifactRecord[];
    review: PlanReviewRecord | null;
    workflow: PlanningWorkflowRun | null;
  };
  environment?: EnvironmentStateView | null;
  findings: FindingDispositionRecord[];
  stack: AgenticStackProfile;
  participants: AgenticParticipantPlan | null;
  participantState?:
    | "PLANNED"
    | "PLANNED_PENDING"
    | "NOT_REQUIRED"
    | "WORK_GRAPH_NOT_PLANNED";
  participantProblem?: { code: string; message: string } | null;
  reviewerEvidence: AgenticReviewerEvidence;
  specifications: AgenticSpecification[];
  plan: null | {
    id: string;
    planHash: string;
    configHash: string;
    createdAt: string;
  };
  operation: AgenticOperation | null;
  context: {
    handoffs: unknown[];
    note: string;
  };
  semantic: AgenticSemanticAssessment | null;
}

export interface AgenticOperation {
  id: string;
  requestId: string;
  projectId: string;
  directorId: string;
  operationManagerId: string;
  priority: number;
  status: string;
  worktreePolicy: string;
  createdAt: string;
  updatedAt: string;
}

export interface AgenticWorkUnit {
  id: string;
  title: string;
  objective: string;
  dependsOn: string[];
  paths: string[];
  acceptance: string[];
}

export interface AgenticWorkGraph {
  units: AgenticWorkUnit[];
  assumptions: string[];
  risks: string[];
  topologicalOrder: string[];
  graphSha256: string;
}

export interface AgenticWorkGraphRecord {
  requestId: string;
  graphJson: string;
  graphSha256: string;
  topologicalOrderJson: string;
  plannerProvider: string;
  plannerModel: string;
  schemaSha256: string;
  requestSha256: string;
  inputTokens: number;
  outputTokens: number;
  totalTokens: number;
  costMicros: number;
  usageKnown: boolean;
  createdAt: string;
}

export interface AgenticFrozenAssertion {
  id: string;
  kind: "ACCEPTANCE" | "NEGATIVE";
  statement: string;
  checkId: string;
}

export interface AgenticFrozenRequirement {
  id: string;
  statement: string;
  assertions: AgenticFrozenAssertion[];
}

export interface AgenticFrozenSpec {
  revision: number;
  summary: string;
  requirements: AgenticFrozenRequirement[];
  assumptions: string[];
  risks: string[];
  specSha256: string;
}

export interface AgenticSpecRecord {
  id: string;
  requestId: string;
  revision: number;
  state: "DRAFT" | "FROZEN" | "SUPERSEDED";
  draftJson: string;
  frozenJson: string | null;
  specSha256: string | null;
  graphJson: string | null;
  graphSha256: string | null;
  provider: string;
  model: string;
  schemaSha256: string;
  requestSha256: string;
  inputTokens: number;
  outputTokens: number;
  totalTokens: number;
  costMicros: number;
  usageKnown: boolean;
  createdAt: string;
  frozenAt: string | null;
}

export interface AgenticSpecPublication {
  id: string;
  specId: string;
  projectId: string;
  provider: "GITHUB" | "LOCAL";
  repository: string;
  status: "PENDING" | "PUBLISHED" | "FAILED" | "LOCAL";
  driftStatus: "IN_SYNC" | "DRIFTED" | "UNKNOWN";
  lastError: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface AgenticSpecIssue {
  specId: string;
  unitId: string;
  marker: string;
  externalNumber: number | null;
  externalUrl: string | null;
  state: string;
  updatedAt: string;
}

export interface AgenticSpecDetail {
  frozen: { record: AgenticSpecRecord; spec: AgenticFrozenSpec | null } | null;
  draft: {
    record: AgenticSpecRecord;
    preview: AgenticFrozenSpec | null;
  } | null;
  graph: AgenticWorkGraphRecord | null;
  publication: AgenticSpecPublication | null;
  issues: AgenticSpecIssue[];
  githubBound: boolean;
}

export interface AgenticSpecBoardCard {
  specId: string;
  requestId: string;
  projectId: string;
  objective: string;
  revision: number;
  summary: string | null;
  specSha256: string | null;
  graphSha256: string | null;
  frozenAt: string | null;
  column: string;
  campaignStatus: string | null;
  gateOutcome: string | null;
  operation: AgenticOperation | null;
  publication: AgenticSpecPublication | null;
  issues: AgenticSpecIssue[];
  units: AgenticWorkUnit[];
}

export interface AgenticCharterRecord {
  id: string;
  owner: string;
  projectId: string;
  domains: string[];
  riskAppetite: "R0" | "R1" | "R2" | "R3";
  executionAutonomy: boolean;
  repairAutonomy: boolean;
  deliveryAutonomy: boolean;
  policyAutonomy: boolean;
  reservedMatters: string[];
  expiresAt: string;
  revokedAt: string | null;
  revocationReason: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface AgenticOwnerDecision {
  id: string;
  projectId: string;
  requestId: string | null;
  campaignId: string | null;
  matter: string;
  risk: "R0" | "R1" | "R2" | "R3";
  status: "PENDING" | "APPROVED" | "DENIED" | "EXPIRED";
  options: string[];
  evidence: unknown;
  recommendation: string;
  deadline: string;
  selectedOption: string | null;
  rationale: string | null;
  resolvedBy: string | null;
  createdAt: string;
  updatedAt: string;
  resolvedAt: string | null;
}

export interface LicenseDecisionDocumentation {
  path: string;
  license: string;
  outputSha256?: string;
  licenseTextSha256: string;
  obligations: string[];
  verdict: string;
  /** Derived exact `purpose=license-text` asset selected after a v4 decision. */
  licenseTextPath?: string;
  /** Lead-selected `role=licensing` fact; empty for a direct text selection. */
  licensingFactPath?: string;
  licensingFactSha256?: string;
  /** Raw model selection retained for audit only; never the derived text. */
  modelLicenseTextPath?: string;
  modelLicenseTextSha256?: string;
  derivationRule?: string;
}

export interface LicenseProvenanceFact {
  atom: string;
  path: string;
  sha256: string;
  license: string;
  purpose: string;
  role: string;
}

export interface LicenseProvenanceText {
  atom: string;
  path: string;
  sha256: string;
  license: string;
}

export interface LicenseDecisionProvenance {
  [key: string]: unknown;
  licensingFacts?: LicenseProvenanceFact[];
  licenseTexts?: LicenseProvenanceText[];
  derivationRule?: string;
}

export interface LicenseDecisionRecord {
  id: string;
  delegationId: string;
  projectId: string;
  leadRequestId: string;
  leadReservationId: string;
  leadActorSha256: string;
  leadRequestSha256: string;
  leadOutputSha256: string;
  leadPrincipal: string;
  delegationMatter: string;
  delegationOption: string;
  delegationRevision: number;
  delegationPin: string;
  delegationUseContext: string;
  delegationCriterion: string;
  delegationDeadline: string;
  identity: Record<string, unknown>;
  licenseExpression: string;
  selectedBranch: string;
  softwareObligations: string[];
  documentation: LicenseDecisionDocumentation[];
  documentationObligations: string[];
  softwareVerdict: string;
  evidenceSha256: string;
  identityFactsReceiptDigest: string;
  contentSha256: string;
  provenance: LicenseDecisionProvenance;
  useContext: string;
  commercialUse: boolean;
  paymentRequired: boolean;
  catalogSha256: string;
  profileSha256: string;
  policySha256: string;
  specArtifact: Record<string, unknown>;
  inventoryArtifact: Record<string, unknown>;
  candidateArtifact: Record<string, unknown>;
  decision: "ACCEPT" | "NEEDS_EVIDENCE" | "DENY";
  revision: number;
  status: "ACTIVE" | "REVOKED";
  createdAt: string;
  revokedAt: string | null;
  revocationReason: string | null;
  revokedBy: string | null;
}

export interface AgenticKnowledgeSource {
  title: string;
  url: string;
  kind: string;
  snippet: string;
  reputation?: string | null;
  benchmarkScore?: number | null;
}

export interface AgenticKnowledgePack {
  library: string;
  libraryId: string;
  query: string;
  sources: AgenticKnowledgeSource[];
  packSha256: string;
  fetchedAt: string;
}

export interface AgenticKnowledgePackRecord {
  id: string;
  requestId: string;
  projectId: string;
  library: string;
  libraryId: string;
  query: string;
  packJson: string;
  packSha256: string;
  provider: string;
  sourceUrl: string;
  fetchedAt: string;
  createdAt: string;
}

export type SkillScope = "RUN" | "PROJECT" | "GLOBAL";

export type SkillRevisionStatus =
  | "CANDIDATE"
  | "ACTIVE"
  | "REVOKED"
  | "EXPIRED";

export type SkillRevisionSource =
  | "PROPOSAL"
  | "LEGACY_AGENTIC_SKILL"
  | "LEGACY_SKILL_PACK";

export interface SkillSourceRef {
  sourceRef: string;
  sha256: string;
}

export interface SkillCompatibility {
  languages: string[];
  frameworks: string[];
  versions: string[];
}

export interface SkillContentSections {
  purpose: string;
  bestPractices: string[];
  antiPatterns: string[];
  securityNotes: string[];
  deprecations: string[];
  verification: string[];
}

/** Immutable append-only skill revision projected by the Core Skill Registry. */
export interface SkillRevision {
  revisionId: string;
  skillId: string;
  name: string;
  description: string;
  status: SkillRevisionStatus;
  scope: SkillScope;
  projectId: string | null;
  requestId: string | null;
  capability: string;
  content: string;
  contentSha256: string;
  sections: SkillContentSections;
  sourceRefs: SkillSourceRef[];
  provenance: string;
  license: string;
  compatibility: SkillCompatibility;
  reviewAfter: string;
  createdAt: string;
  supersedesRevisionId: string | null;
  ownerApprovedBy: string | null;
  licenseReviewedAt: string | null;
  licenseReviewedBy: string | null;
  lastReviewedAt: string | null;
  expiresAt: string | null;
  sourceKind: SkillRevisionSource;
  legacyId: string | null;
}

export interface SkillUseRecord {
  id: string;
  revisionId: string;
  contentSha256: string;
  projectId: string;
  requestId: string;
  sessionId: string | null;
  role: string;
  outcome: string;
  verified: boolean;
  evidence: string;
  createdAt: string;
}

export type SkillGapReason =
  | "NO_ACTIVE_REVISION"
  | "STALE"
  | "LICENSE_NOT_REVIEWED"
  | "REVOKED"
  | "EXPIRED"
  | "INCOMPATIBLE"
  | "SCOPE_MISMATCH"
  | "UNLICENSED";

export interface SkillGapRecord {
  id: string;
  projectId: string;
  requestId: string | null;
  workUnitId: string | null;
  role: string;
  capability: string;
  library: string | null;
  reason: SkillGapReason;
  candidateRevisionIds: string[];
  pinnedLibraries: string[];
  createdAt: string;
}

export interface KnowledgeGapRecord {
  id: string;
  projectId: string;
  requestId: string | null;
  workUnitId: string | null;
  role: string | null;
  library: string;
  query: string;
  reasons: string[];
  manifestVersion: string | null;
  evidenceRefs: string[];
  createdAt: string;
}

/** Core KnowledgeGap summary returned by the research response. */
export interface KnowledgeGap {
  library: string;
  query: string;
  reasons: string[];
  manifestVersion: string | null;
  evidenceRefs: string[];
}

export interface SkillRefreshRequestRecord {
  id: string;
  target: string;
  projectId: string | null;
  supersedesRevisionId: string | null;
  reason: string;
  status: string;
  createdAt: string;
}

export interface AgenticKnowledgeRevisionEntry {
  revision: SkillRevision;
  stale: boolean;
  expired: boolean;
  licenseReviewed: boolean;
}

export interface AgenticKnowledgeResponse {
  pack: AgenticKnowledgePackRecord | null;
  revisions: AgenticKnowledgeRevisionEntry[];
  skillGaps: SkillGapRecord[];
  knowledgeGaps: KnowledgeGapRecord[];
  inventory: {
    manifests: string[];
    libraries: { name: string; version: string | null; manifest: string }[];
    evidenceRefs: string[];
  } | null;
}

export interface AgenticSkillRegistryEntry {
  revision: SkillRevision;
  stale: boolean;
  expired: boolean;
  licenseReviewed: boolean;
  uses: SkillUseRecord[];
}

export interface AgenticSkillRegistryResponse {
  revisions: AgenticSkillRegistryEntry[];
  skillGaps: SkillGapRecord[];
  knowledgeGaps: KnowledgeGapRecord[];
  refreshRequests: SkillRefreshRequestRecord[];
}

export type SkillPackState =
  | "FRESH"
  | "DUE"
  | "REFRESHABLE"
  | "STALE"
  | "MISSING";

export interface SkillRefreshPackStatus {
  technology: string;
  state: SkillPackState;
  blocking: boolean;
  revisionId: string | null;
  skillId: string | null;
  status: SkillRevisionStatus | null;
  scope: SkillScope | null;
  contentSha256: string | null;
  reviewAfter: string | null;
  license: string | null;
  licenseReviewed: boolean;
  sourceCheckedAt: string | null;
  reason: string;
  supersedesRevisionId: string | null;
}

export interface SkillRefreshReport {
  startedAt: string;
  finishedAt: string;
  checked: number;
  projectsChecked: number;
  projectsSkipped: number;
  projectTotal: number;
  queued: string[];
  refreshed: string[];
  due: string[];
  blocked: string[];
  failed: string[];
  ok: boolean;
}

export interface SkillRefreshStatus {
  running: boolean;
  intervalSeconds: number;
  lastRunAt: string | null;
  nextRunAt: string | null;
  lastOutcome: SkillRefreshReport | null;
  lastError: string | null;
  packs: SkillRefreshPackStatus[];
  due: number;
  blocked: number;
  truncated: boolean;
  projectOffset: number;
  projectsChecked: number;
  projectsSkipped: number;
  projectTotal: number;
}

export interface AgenticSpecBoard {
  columns: string[];
  specs: AgenticSpecBoardCard[];
}

export interface ExecutionPolicyRequest {
  execution_profile_id: string;
  expected_revision: number;
  expected_revision_hash: string;
  project_config_hash: string;
  acknowledge: true;
  autonomous?: boolean;
  subscription_confirmed?: boolean;
  idempotency_key: string;
}

export interface ExecutionPolicyGrant {
  delegation_id: string;
  project_id: string;
  principal_id: string;
  profile_id: string;
  profile_revision_id: string;
  profile_revision: number;
  profile_hash: string;
  project_config_hash: string;
  acknowledged: boolean;
  autonomous: boolean;
  subscription_confirmed: boolean;
  idempotency_key: string;
  created_at: string;
}

export interface ExecutionPolicyResult {
  grant: ExecutionPolicyGrant;
  delegation: StandingDelegationV2;
  usage: {
    delegation_id: string;
    requests: number;
    sessions: number;
    attempts: number;
  };
  replayed: boolean;
}

export interface NewCampaignRequest {
  action_id: string;
  idempotency_key: string;
}

/**
 * Operator write shape for a Campaign/Lead start. Core's HTTP endpoint still
 * decodes snake_case fields (it predates the V2 projection), so
 * `startLeadRequest` and `authorizeFixtureCampaign` adapt these camelCase
 * fields at the wire boundary. The policy payload is V2: operations/progress,
 * never legacy turn/session/attempt/deadline caps.
 */
export interface NewCampaignAuthorization {
  authorizationId: string;
  riskClass: string;
  executionMode: string;
  actor: string;
  rationale: string;
  authorizedPaths: string[];
  provider: string;
  model: string;
  providerMode: string;
  delegationId: string;
  allowedTools: string[];
  operations: ExecutionOperationLimits;
  progress: ExecutionProgressPolicy;
  /** Explicit amount only for a direct Campaign; request-scoped Lead start omits it. */
}

export interface StartLeadCampaignResult {
  campaign: Campaign;
  run: Run;
  attempt: Attempt;
}

export interface ApproveLeadRequestInput {
  expected_request_hash: string;
  expected_plan_hash: string;
  expected_spec_sha256: string;
  expected_config_hash: string;
  expected_delegation_hash: string;
  profile_revision_id?: string;
  profile_hash?: string;
  rationale: string;
  provider_authorization?: NewCampaignAuthorization;
}

export type ProviderDiscoveryStatus =
  | "AVAILABLE"
  | "ENDPOINT_UNSUPPORTED"
  | "CREDENTIAL_REJECTED"
  | "UNREACHABLE"
  | "INVALID_RESPONSE"
  | "UNSUPPORTED";

export type ProviderCatalogSource =
  | "OPENCODE_GO_CATALOG_URL"
  | "OPENAI_MODELS_ENDPOINT"
  | "UNSUPPORTED";

export type ProviderCredentialSignal =
  | "NOT_OBSERVED"
  | "NOT_PROVIDED"
  | "REJECTED";

export interface ProviderCatalogSnapshot {
  source: ProviderCatalogSource;
  models: string[];
  observedAt: string;
}

export interface ProviderModelCatalogEntry {
  provider: string;
  status: ProviderDiscoveryStatus;
  source: ProviderCatalogSource;
  catalogUrl: string | null;
  models: string[];
  detail: string;
  discoveredAt: string;
  credentialSignal: ProviderCredentialSignal;
  lastKnown: ProviderCatalogSnapshot | null;
}

export interface ProviderCredentialObservation {
  presence: "CONFIGURED" | "NOT_CONFIGURED";
  validation: "NOT_OBSERVED" | "NOT_PROVIDED" | "REJECTED";
  detail: string;
}

export interface ProviderInferenceObservation {
  status: "NOT_TESTED";
  detail: string;
}

export interface ProviderModelDiscovery extends ProviderModelCatalogEntry {
  adapter: string;
  credential: ProviderCredentialObservation;
  inference: ProviderInferenceObservation;
}

export interface ProviderView {
  provider: string;
  kind: string;
  displayName: string;
  defaultModel: string;
  defaultBaseUrl: string;
  authModes: string[];
  chatgptOauth: string;
  status: string;
  note: string;
  configured: boolean;
  enabled: boolean;
  isDefault: boolean;
  model: string;
  baseUrl: string;
  credentialFingerprint: string;
  revision: number;
  updatedAt: string;
  modelDiscovery: ProviderModelCatalogEntry | null;
  /**
   * Effective stored provider caps, projected by Core when a settings row
   * exists. Absence means "not reported" (no row), not a default that Office
   * may invent.
   */
  maxInputTokens?: number;
  maxOutputTokens?: number;
  /**
   * The exact structured Lead requirement and its permitted truncation-retry
   * ceiling, projected by Core so Office does not duplicate the policy.
   */
  leadOutputTokens?: number;
  leadRetryOutputTokens?: number;
}

export interface ProviderExtraUsageDeclarationView {
  declarationId: string;
  declaredAt: string;
  declaredBy: string;
  statement: string;
  revokedAt: string | null;
}

export interface ProviderExtraUsageView {
  provider: string;
  baseUrl: string;
  credentialBound: boolean;
  active: boolean;
  declaration: ProviderExtraUsageDeclarationView | null;
}

export interface UpdateProviderRequest {
  model: string;
  baseUrl: string;
  credential?: string;
  enabled: boolean;
  isDefault: boolean;
  /** Omit to preserve the current Core value. */
  maxInputTokens?: number;
  /** Omit to preserve the current Core value. */
  maxOutputTokens?: number;
}

export interface ProviderTestResult extends ProviderModelCatalogEntry {
  model: string;
  modelAvailable: boolean;
  credential: ProviderCredentialObservation;
  inference: ProviderInferenceObservation;
}

export interface FactorySettings {
  semanticReviewEnabled: boolean;
  updatedAt: string;
}

export interface UpdateFactorySettings {
  semanticReviewEnabled: boolean;
}

export interface ProviderAudit {
  auditId: string;
  provider: string;
  revision: number;
  action: string;
  actor: string;
  detail: string;
  createdAt: string;
}

export type ExecutionProfileCategory =
  | "BUDGET"
  | "BALANCED"
  | "QUALITY"
  | "CUSTOM";

/** Policy-only reviewer hardening. The deterministic floor can only be raised. */
export interface ExecutionReviewPolicy {
  minimumMode: ReviewerMode;
  requiredSpecializations: ReviewerSpecialization[];
}

export type ExecutionRiskClass = "R0" | "R1" | "R2" | "R3";

/** Technical per-operation bounds. Not a Campaign productivity budget. */
export interface ExecutionOperationLimits {
  modelRequestTimeoutSecs: number;
  toolCallTimeoutSecs: number;
  maxRequestBytes: number;
  maxResponseBytes: number;
  maxGenerationTokens: number;
  maxInFlightOperations: number;
}

/**
 * Deterministic progress supervision. Thresholds trigger diagnosis or
 * escalation; they do not stop a legitimate Campaign by themselves.
 */
export interface ExecutionAutonomyPolicy {
  enabled: boolean;
  repairPointBudgets: [number, number, number, number];
  repairCycleBudgets: [number, number, number, number];
}

export interface ExecutionProgressPolicy {
  diagnoseAfterStagnantCheckpoints: number;
  escalateAfterUnsuccessfulReplans: number;
  observationTimeoutSecs: number;
  autonomy?: ExecutionAutonomyPolicy;
}

export interface ExecutionAutoStartPolicy {
  enabled: boolean;
  riskClasses: ExecutionRiskClass[];
}

/**
 * Policy-only execution profile. Model routes come exclusively from
 * `agents.routes`; a profile has no roles and no reviewer route.
 */
export interface ExecutionProfile {
  id: string;
  name: string;
  description: string;
  category: ExecutionProfileCategory;
  schemaVersion?: number;
  revision: number;
  revisionId: string;
  contentHash: string;
  globalDefault: boolean;
  projectDefaults: string[];
  operations: ExecutionOperationLimits;
  progress: ExecutionProgressPolicy;
  autoStart: ExecutionAutoStartPolicy;
  reviewPolicy?: ExecutionReviewPolicy | null;
  executable?: boolean;
  warnings?: string[];
  createdAt: string;
  updatedAt: string;
}

export interface ExecutionProfileList {
  profiles: ExecutionProfile[];
}

export interface ExecutionProfileWrite {
  name: string;
  description: string;
  category: ExecutionProfileCategory;
  operations: ExecutionOperationLimits;
  progress: ExecutionProgressPolicy;
  auto_start: {
    enabled: boolean;
    risk_classes: ExecutionRiskClass[];
  };
  reviewPolicy: ExecutionReviewPolicy;
}

export interface UpdateExecutionProfileRequest extends ExecutionProfileWrite {
  expected_revision: number;
}

export interface ExecutionProfileDefaultRequest {
  scope: "global" | "project";
  project_id?: string;
}

export interface ExecutionProfileDefaultBinding {
  profileId: string;
  scope: "global" | "project";
  projectId: string | null;
  revisionId: string;
  revision: number;
}

export interface ResolvedExecutionProfile {
  projectId: string;
  profileId: string;
  revisionId: string;
  revision: number;
  contentHash: string;
  source: "PROJECT_DEFAULT" | "GLOBAL_DEFAULT";
}

export interface NewDelegationRequest {
  delegation: {
    id: string;
    principalId: string;
    auditId: string;
    projectId: string;
    revision: number;
    contentHash: string;
    objectiveClasses: string[];
    allowedPaths: string[];
    capabilities: string[];
    riskClasses: string[];
    autonomousStart: boolean;
    autonomousRiskClasses: string[];
    route: ProviderRoute;
    maxAttempts: number;
    maxTimeoutSecs: number;
    maxRepairCycles: number;
    maxWallClockSecs: number;
    maxParallel: number;
    maxSessions: number;
    maxRequests: number;
    maxCumulativeSessions: number;
    maxCumulativeAttempts: number;
    expiresAt: string;
  };
  idempotency_key: string;
}

export interface DelegationDetail {
  delegation: StandingDelegation | StandingDelegationV2;
  usage: DelegationUsage;
  schemaVersion: 1 | 2;
  historical?: true;
}

export interface SetupStatus {
  required: boolean;
  version: string;
}

export interface DeviceSession {
  id: string;
  name: string;
  createdAt: string | number;
  lastActivityAt: string | number;
  expiresAt: string | number;
}

export interface AuthSession {
  authenticated: boolean;
  status?: string;
  bootstrapAvailable?: boolean;
  csrfToken?: string;
  device?: DeviceSession;
}

export interface AccessOverview {
  local: { status: string };
  tailscale: {
    enabled: boolean;
    status: string;
    httpsEndpoint: string | null;
    error: string | null;
  };
}

export interface DeviceSessionView extends DeviceSession {
  status: "PENDING" | "CONNECTED" | "CANCELLED" | string;
  current?: boolean;
  verificationCode?: string;
}

export interface DeviceChallenge {
  challengeId: string;
  verificationCode: string;
  expiresAt: string | number;
}

export interface DeviceClaim {
  deviceId: string;
  verificationCode: string;
  status:
    | "PENDING"
    | "APPROVED"
    | "REJECTED"
    | "CANCELLED"
    | "EXPIRED"
    | string;
  expiresAt: string | number;
  pollToken: string;
}

export interface DeviceClaimPoll {
  status:
    | "PENDING"
    | "APPROVED"
    | "REJECTED"
    | "CANCELLED"
    | "EXPIRED"
    | string;
  verificationCode?: string;
  expiresAt?: string | number;
}

export interface SecurityAuditEntry {
  action: string;
  actor: string;
  deviceName: string | null;
  occurredAt: string | number;
}

let csrfToken: string | null = null;

export async function setupStatus(): Promise<SetupStatus> {
  const response = await fetch(`${BASE}/setup/status`);
  if (!response.ok) {
    throw new CoreApiError(response.status, "Unable to read setup status.");
  }
  return (await response.json()) as SetupStatus;
}

export async function bootstrapOwner(
  code: string,
  deviceName?: string,
): Promise<AuthSession> {
  const response = await fetch(`${BASE}/auth/bootstrap`, {
    method: "POST",
    credentials: "same-origin",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, ...(deviceName ? { deviceName } : {}) }),
  });
  if (!response.ok) {
    const text = await response.text();
    let body: unknown = null;
    if (text !== "") {
      try {
        body = JSON.parse(text);
      } catch {
        body = text;
      }
    }
    throw new CoreApiError(
      response.status,
      messageFromBody(response.status, text),
      body,
    );
  }
  const body = (await response.json()) as AuthSession;
  setAuthSession(body);
  return body;
}

const BASE = "/core-api";

function setAuthSession(session: AuthSession): void {
  csrfToken = session.csrfToken ?? readCsrfCookie();
}

function readCsrfCookie(): string | null {
  if (typeof document === "undefined") return null;
  const item = document.cookie
    .split(";")
    .map((part) => part.trim())
    .find((part) => part.startsWith("factory_csrf="));
  if (!item) return null;
  try {
    return decodeURIComponent(item.slice("factory_csrf=".length));
  } catch {
    return null;
  }
}

export async function getAuthSession(): Promise<AuthSession> {
  const response = await fetch(`${BASE}/auth/session`, {
    credentials: "same-origin",
  });
  if (!response.ok) {
    const text = await response.text();
    let body: unknown = null;
    if (text !== "") {
      try {
        body = JSON.parse(text);
      } catch {
        body = text;
      }
    }
    throw new CoreApiError(
      response.status,
      messageFromBody(response.status, text),
      body,
    );
  }
  const session = (await response.json()) as AuthSession;
  setAuthSession(session);
  return session;
}

export async function logoutCurrentDevice(): Promise<void> {
  await authPost("/auth/logout");
  csrfToken = null;
}

export async function logoutAllDevices(): Promise<void> {
  await authPost("/auth/logout-all");
  csrfToken = null;
}

async function accessRequest<T>(
  path: string,
  init: RequestInit = {},
): Promise<T> {
  const headers = new Headers(init.headers);
  if (init.body !== undefined) headers.set("content-type", "application/json");
  const method = (init.method ?? "GET").toUpperCase();
  if (method !== "GET" && method !== "HEAD") {
    const token = csrfToken ?? readCsrfCookie();
    if (token) headers.set("x-factory-csrf", token);
  }
  const response = await fetch(`${BASE}${path}`, {
    ...init,
    credentials: "same-origin",
    headers,
  });
  if (!response.ok) {
    const text = await response.text();
    let body: unknown = null;
    if (text !== "") {
      try {
        body = JSON.parse(text);
      } catch {
        body = text;
      }
    }
    throw new CoreApiError(
      response.status,
      messageFromBody(response.status, text),
      body,
    );
  }
  if (response.status === 204) return undefined as T;
  return (await response.json()) as T;
}

async function authPost(path: string): Promise<void> {
  const headers = new Headers({ "content-type": "application/json" });
  const token = csrfToken ?? readCsrfCookie();
  if (token) headers.set("x-factory-csrf", token);
  const response = await fetch(`${BASE}${path}`, {
    method: "POST",
    credentials: "same-origin",
    headers,
    body: "{}",
  });
  if (!response.ok) {
    const text = await response.text();
    let body: unknown = null;
    if (text !== "") {
      try {
        body = JSON.parse(text);
      } catch {
        body = text;
      }
    }
    throw new CoreApiError(
      response.status,
      messageFromBody(response.status, text),
      body,
    );
  }
}

export function newIdempotencyKey(): string {
  if (typeof crypto !== "undefined" && "randomUUID" in crypto) {
    return crypto.randomUUID();
  }
  return `key-${Date.now()}-${Math.floor(Math.random() * 1e9)}`;
}

export class CoreApiError extends Error {
  readonly status: number;
  readonly code: string | null;
  readonly reason: string | null;
  readonly body: unknown;

  constructor(status: number, message: string, body?: unknown) {
    super(message);
    this.name = "CoreApiError";
    this.status = status;
    this.body = body ?? null;
    const record =
      typeof body === "object" && body !== null
        ? (body as Record<string, unknown>)
        : null;
    this.code = record && typeof record.code === "string" ? record.code : null;
    const authorization =
      record && typeof record.authorization === "object"
        ? (record.authorization as Record<string, unknown>)
        : null;
    this.reason =
      authorization && typeof authorization.reason === "string"
        ? authorization.reason
        : this.code;
  }
}

/**
 * Reads the durable decision Core reports after a later phase failed. Only an
 * explicit `reviewRecorded: true` in the real error body counts; an HTTP
 * failure on its own is not evidence that anything was persisted.
 */
export function recordedPlanReview(cause: unknown): RecordedPlanReview | null {
  if (!(cause instanceof CoreApiError)) return null;
  const body = cause.body;
  if (typeof body !== "object" || body === null) return null;
  const record = body as Record<string, unknown>;
  if (record.reviewRecorded !== true) return null;
  const review =
    typeof record.review === "object" && record.review !== null
      ? (record.review as Record<string, unknown>)
      : null;
  const revision = review?.planRevision;
  return {
    reviewRecorded: true,
    environmentBlocked: record.environmentBlocked === true,
    reviewRevision:
      typeof revision === "number" && Number.isInteger(revision)
        ? revision
        : null,
    message: cause.message,
    code: cause.code,
  };
}

function messageFromBody(status: number, text: string): string {
  if (text !== "") {
    try {
      const body = JSON.parse(text) as { error?: unknown };
      if (typeof body.error === "string" && body.error !== "") {
        return body.error;
      }
    } catch {
      return text;
    }
  }
  return `Core request failed (${status}).`;
}

function toolQuery(params: Record<string, string | undefined>): string {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (typeof value === "string" && value.trim() !== "") {
      search.set(key, value.trim());
    }
  }
  const encoded = search.toString();
  return encoded === "" ? "" : `?${encoded}`;
}

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const headers = new Headers(init.headers);
  if (init.body !== undefined && !headers.has("content-type")) {
    headers.set("content-type", "application/json");
  }
  const method = (init.method ?? "GET").toUpperCase();
  if (method !== "GET" && method !== "HEAD") {
    const token = csrfToken ?? readCsrfCookie();
    if (token) headers.set("x-factory-csrf", token);
  }
  const response = await fetch(`${BASE}${path}`, {
    ...init,
    credentials: "same-origin",
    headers,
  });
  if (!response.ok) {
    const text = await response.text();
    let body: unknown = null;
    if (text !== "") {
      try {
        body = JSON.parse(text);
      } catch {
        body = text;
      }
    }
    throw new CoreApiError(
      response.status,
      messageFromBody(response.status, text),
      body,
    );
  }
  if (response.status === 204) {
    return undefined as T;
  }
  return (await response.json()) as T;
}

export interface GitHubConnection {
  configured: boolean;
  enabled: boolean;
  login: string | null;
  scopes: string[];
  scopes_reported: boolean;
  credential_fingerprint: string;
  revision: number;
  verified_at: string | null;
  revoked_at: string | null;
  updated_at: string | null;
  detail: string;
}

export interface GitHubConnectionAuditEntry {
  audit_id: string;
  revision: number;
  action: string;
  actor: string;
  detail: string;
  created_at: string;
}

export interface GitHubConnectionState {
  connection: GitHubConnection;
  audit: GitHubConnectionAuditEntry[];
}

export interface GitHubRepository {
  id: number | null;
  full_name: string;
  private: boolean;
  default_branch: string;
  html_url: string;
  pushed_at: string | null;
  permissions?: GitHubRepositoryPermissions | null;
}

export interface GitHubRepositoryList {
  repositories: GitHubRepository[];
  fetched_at: string;
  rate_limited: boolean;
  next_allowed_at: string | null;
  detail: string;
}

export interface ProjectGitHubBinding {
  project_id: string;
  owner: string;
  repo: string;
  repo_full_name: string;
  default_branch: string;
  repository_github_id: number | null;
  bound_at: string;
  updated_at: string;
}

export interface GitHubSyncState {
  project_id: string;
  repo_full_name: string;
  status:
    | "NEVER_SYNCED"
    | "OK"
    | "STALE"
    | "RATE_LIMITED"
    | "DENIED"
    | "NOT_FOUND"
    | "ERROR"
    | "REVOKED";
  detail: string;
  etag: string | null;
  last_synced_at: string | null;
  last_attempt_at: string | null;
  next_allowed_at: string | null;
  last_status_code: number | null;
  fetched: number;
  created: number;
  updated: number;
  removed: number;
  total_known: number;
  truncated: boolean;
  stale: boolean;
  updated_at: string;
}

export interface GitHubLabel {
  name: string;
  color: string | null;
}

export interface GitHubIssueSummary {
  number: number;
  github_id: number;
  title: string;
  state: "open" | "closed";
  state_reason: string | null;
  labels: GitHubLabel[];
  author: string | null;
  author_id: number | null;
  author_association: string | null;
  html_url: string;
  comments: number;
  created_at: string;
  updated_at: string;
  closed_at: string | null;
  synced_at: string;
  content_hash: string;
  issueLink?: IssueLinkSummary | null;
}

export interface GitHubIssueDetail extends GitHubIssueSummary {
  body: string;
  body_truncated: boolean;
}

export interface GitHubIssueList {
  items: GitHubIssueSummary[];
  total: number;
  limit: number;
  offset: number;
  synced_at: string | null;
  stale: boolean;
  sync_status: "UNBOUND" | GitHubSyncState["status"];
  last_error: string | null;
  next_allowed_at: string | null;
  truncated: boolean;
  binding: ProjectGitHubBinding | null;
}

export interface GitHubIssueFilters {
  state?: "all" | "open" | "closed";
  label?: string;
  query?: string;
  limit?: number;
  offset?: number;
}

export interface ProjectGitHubBindingResult {
  binding: ProjectGitHubBinding;
  sync_state: GitHubSyncState | null;
}

export interface IssueIntakePolicy {
  id: string;
  project_id: string;
  revision: number;
  enabled: boolean;
  repository_full_name: string;
  repository_github_id: number | null;
  connection_revision: number;
  required_labels: string[];
  excluded_labels: string[];
  author_ids: number[];
  author_associations: string[];
  profile_id: string;
  profile_revision_id: string;
  profile_revision: number;
  profile_hash: string;
  project_config_hash: string;
  allowed_paths: string[];
  capabilities: string[];
  max_risk_class: "R0";
  max_issues: number;
  max_concurrent: number;
  max_cost_micros_per_issue: number;
  max_total_cost_micros: number;
  max_attempts: number;
  max_sessions: number;
  max_turns: number;
  max_wall_clock_secs: number;
  expires_at: string;
  acknowledged: boolean;
  principal_id: string;
  principal_label: string | null;
  reason: string;
  content_hash: string;
  created_at: string;
}

export interface IssueIntakeEligibility {
  eligible: boolean;
  reasons: string[];
}

export interface IssueIntakeBatchItem {
  id: string;
  batch_id: string;
  project_id: string;
  repository_full_name: string;
  repository_github_id: number;
  issue_number: number;
  github_issue_id: number;
  content_hash: string;
  issue_updated_at: string;
  author_login: string | null;
  author_id: number | null;
  author_association: string | null;
  labels: string[];
  state: "PENDING" | "RECONCILED" | "INELIGIBLE" | "STALE" | "REVOKED";
  eligibility_reasons: string[];
  reserved_cost_micros: number;
  intake_request_id: string | null;
  queue_item_id: string | null;
  created_at: string;
  updated_at: string;
}

export interface IssueIntakeBatch {
  id: string;
  project_id: string;
  policy_id: string;
  policy_revision: number;
  policy_hash: string;
  delegation_id: string;
  repository_full_name: string;
  repository_github_id: number;
  connection_revision: number;
  profile_id: string;
  profile_revision_id: string;
  profile_revision: number;
  profile_hash: string;
  project_config_hash: string;
  max_issues: number;
  max_concurrent: number;
  max_cost_micros_per_issue: number;
  max_total_cost_micros: number;
  reserved_cost_micros: number;
  reserved_issues: number;
  status: "ACTIVE" | "REVOKED" | "EXPIRED" | "EXHAUSTED";
  acknowledged: boolean;
  principal_id: string;
  principal_label: string | null;
  reason: string;
  idempotency_key: string;
  batch_hash: string;
  expires_at: string;
  created_at: string;
  updated_at: string;
  revoked_at: string | null;
}

export interface IssueIntakeQueueItem {
  id: string;
  project_id: string;
  batch_id: string;
  batch_item_id: string;
  repository_full_name: string;
  repository_github_id: number;
  issue_number: number;
  github_issue_id: number;
  content_hash: string;
  connection_revision: number;
  policy_revision: number;
  status:
    | "PENDING"
    | "LEASED"
    | "RECONCILED"
    | "BLOCKED"
    | "STALE"
    | "INELIGIBLE"
    | "REVOKED";
  lease_token: string | null;
  lease_expires_at: string | null;
  attempts: number;
  max_attempts: number;
  next_attempt_at: string | null;
  reason: string | null;
  reasons: string[];
  intake_request_id: string | null;
  lead_request_id: string | null;
  action_id: string | null;
  created_at: string;
  updated_at: string;
  completed_at: string | null;
}

export interface IssueIntakeBatchState {
  batch: IssueIntakeBatch;
  items: Array<{
    item: IssueIntakeBatchItem;
    current_eligibility: IssueIntakeEligibility | null;
  }>;
  remaining_issues: number;
  remaining_cost_micros: number;
}

export interface IssueIntakeDispatchResult {
  status:
    | "RECONCILED"
    | "STALE"
    | "INELIGIBLE"
    | "BLOCKED"
    | "REVOKED"
    | "EXPIRED"
    | "IDLE";
  reasons: string[];
  queue: IssueIntakeQueueItem;
  intake: {
    id: string;
    lead_request_id: string;
    action_id: string;
    objective: string;
    mode: "REVIEW_PLAN" | "AUTONOMOUS";
  } | null;
  campaign_started: false;
  provider_calls: 0;
  detail?: string;
}

export interface IssueIntakeAuditEntry {
  audit_id: string;
  project_id: string;
  policy_id: string | null;
  batch_id: string | null;
  queue_item_id: string | null;
  action: string;
  actor: string;
  principal_id: string;
  reason: string;
  detail: string;
  created_at: string;
}

export interface IssueIntakeState {
  project_id: string;
  enabled: boolean;
  policy: IssueIntakePolicy | null;
  policy_history: IssueIntakePolicy[];
  batches: IssueIntakeBatchState[];
  queue: IssueIntakeQueueItem[];
  audit: IssueIntakeAuditEntry[];
  binding: ProjectGitHubBinding | null;
  connection_enabled: boolean;
  connection_revision: number | null;
  limits: {
    max_batch_issues: number;
    max_concurrent: number;
    max_queue_attempts: number;
    queue_lease_seconds: number;
    autonomous_start: false;
    campaign_start: false;
    provider_calls: false;
  };
}

export interface IssueIntakePolicyRequest {
  repository_full_name: string;
  repository_github_id: number;
  required_labels: string[];
  excluded_labels: string[];
  author_ids: number[];
  author_associations: string[];
  execution_profile_id: string;
  profile_revision_id: string;
  profile_revision: number;
  profile_hash: string;
  project_config_hash: string;
  allowed_paths: string[];
  capabilities: string[];
  max_issues: number;
  max_concurrent: number;
  expires_at: string;
  acknowledge: boolean;
  reason: string;
  idempotency_key: string;
}

export interface IssueIntakeBatchRequest {
  policy_id: string;
  expected_policy_revision: number;
  expected_policy_hash: string;
  items: Array<{
    number: number;
    github_issue_id: number;
    content_hash: string;
    updated_at: string;
  }>;
  expires_at: string;
  acknowledge: boolean;
  reason: string;
  idempotency_key: string;
}

/**
 * Core's probe handler returns `probe`, `capability` and a bounded diagnostic
 * `authorization` wrapper. The ts-rs surface exports the first two DTOs but not
 * the wrapper, so the wrapper is declared here to match
 * `native/src/bin/core.rs` and must be replaced when codegen exports it.
 * It never contains a credential.
 */
interface AgentCapabilityProbeAuthorization {
  authorizationId: string;
  maxCalls: number;
  maxInputTokens: number;
  maxOutputTokens: number;
  maxCostMicros: number;
  issuedAt: string;
  expiresAt: string;
}

export interface AgentCapabilityProbeResult {
  probe: AgentCapabilityProbeView;
  capability: AgentModelCapabilities;
  authorization: AgentCapabilityProbeAuthorization;
}

export const coreApi = {
  getAccessOverview: () => accessRequest<AccessOverview>("/auth/access"),
  createDeviceChallenge: () =>
    accessRequest<DeviceChallenge>("/auth/device-challenges", {
      method: "POST",
      body: JSON.stringify({}),
    }),
  cancelDeviceChallenge: (challengeId: string) =>
    accessRequest<DeviceSessionView>(
      `/auth/device-challenges/${encodeURIComponent(challengeId)}/cancel`,
      { method: "POST", body: JSON.stringify({}) },
    ),
  listDeviceSessions: () =>
    accessRequest<{ devices: DeviceSessionView[] }>("/auth/devices"),
  getSecurityAudit: () =>
    accessRequest<{ entries: SecurityAuditEntry[] }>("/auth/devices/audit"),
  approveDevice: (deviceId: string, verificationCode: string) =>
    accessRequest<DeviceSessionView>(
      `/auth/devices/${encodeURIComponent(deviceId)}/approve`,
      { method: "POST", body: JSON.stringify({ verificationCode }) },
    ),
  rejectDevice: (deviceId: string) =>
    accessRequest<DeviceSessionView>(
      `/auth/devices/${encodeURIComponent(deviceId)}/reject`,
      { method: "POST", body: JSON.stringify({}) },
    ),
  revokeDevice: (deviceId: string) =>
    accessRequest<void>(`/auth/devices/${encodeURIComponent(deviceId)}`, {
      method: "DELETE",
    }),
  claimDevice: (challengeId: string, deviceName: string) =>
    accessRequest<DeviceClaim>(
      `/auth/device-claims/${encodeURIComponent(challengeId)}`,
      {
        method: "POST",
        body: JSON.stringify({ deviceName }),
      },
    ),
  pollDeviceClaim: (challengeId: string, pollToken: string) =>
    accessRequest<DeviceClaimPoll>(
      `/auth/device-claims/${encodeURIComponent(challengeId)}/poll`,
      { method: "POST", body: JSON.stringify({ pollToken }) },
    ),
  health: () => request<Health>("/health"),
  listProjects: () => request<Project[]>("/projects"),
  listProviders: () =>
    request<{ providers: ProviderView[] }>("/settings/providers"),
  getRuntimeSettings: () => request<FactorySettings>("/settings/runtime"),
  updateRuntimeSettings: (input: UpdateFactorySettings) =>
    request<FactorySettings>("/settings/runtime", {
      method: "PUT",
      body: JSON.stringify(input),
    }),
  updateProvider: (provider: string, input: UpdateProviderRequest) =>
    request<ProviderView>(
      `/settings/providers/${encodeURIComponent(provider)}`,
      { method: "PUT", body: JSON.stringify(input) },
    ),
  listProviderModels: (provider: string) =>
    request<ProviderModelDiscovery>(
      `/settings/providers/${encodeURIComponent(provider)}/models`,
    ),
  revokeProviderCredential: (provider: string) =>
    request<ProviderView>(
      `/settings/providers/${encodeURIComponent(provider)}/credential`,
      { method: "DELETE" },
    ),
  getProviderExtraUsage: (provider: string) =>
    request<ProviderExtraUsageView>(
      `/settings/providers/${encodeURIComponent(provider)}/extra-usage`,
    ),
  declareProviderExtraUsage: (
    provider: string,
    input: { statement: string; idempotency_key: string },
  ) =>
    request<ProviderExtraUsageView>(
      `/settings/providers/${encodeURIComponent(provider)}/extra-usage`,
      {
        method: "PUT",
        body: JSON.stringify({ extra_usage_disabled: true, ...input }),
      },
    ),
  revokeProviderExtraUsage: (provider: string) =>
    request<ProviderExtraUsageView>(
      `/settings/providers/${encodeURIComponent(provider)}/extra-usage`,
      { method: "DELETE" },
    ),
  providerAudit: (provider: string) =>
    request<{ audit: ProviderAudit[] }>(
      `/settings/providers/${encodeURIComponent(provider)}/audit`,
    ),
  listAgentRoles: () =>
    request<{ roles: AgentRoleConfigView[] }>("/agent-roles"),
  getAgentRole: (role: string) =>
    request<AgentRoleConfigView>(`/agent-roles/${encodeURIComponent(role)}`),
  updateAgentRole: (
    role: string,
    expectedRevision: number,
    route: AgentRoleRouteInput,
  ) =>
    request<AgentRoleConfigView>(`/agent-roles/${encodeURIComponent(role)}`, {
      method: "PUT",
      body: JSON.stringify({ expectedRevision, route }),
    }),
  updateAgentReviewerRouteOverride: (
    specialization: ReviewerSpecialization,
    input: ReviewerRouteOverrideInput,
  ) =>
    request<ReviewerRouteOverride>(
      `/agent-roles/reviewer/overrides/${encodeURIComponent(specialization)}`,
      {
        method: "PUT",
        body: JSON.stringify(input),
      },
    ),
  clearAgentReviewerRouteOverride: (
    specialization: ReviewerSpecialization,
    expectedRevision: number,
  ) =>
    request<void>(
      `/agent-roles/reviewer/overrides/${encodeURIComponent(specialization)}`,
      {
        method: "DELETE",
        body: JSON.stringify({ expectedRevision }),
      },
    ),
  resetAgentRole: (role: string) =>
    request<AgentRoleConfigView>(
      `/agent-roles/${encodeURIComponent(role)}/reset`,
      { method: "POST" },
    ),
  agentRoleAudit: (role: string) =>
    request<{ audit: AgentConfigAuditEntry[] }>(
      `/agent-roles/${encodeURIComponent(role)}/audit`,
    ),
  listAgentModelCapabilities: () =>
    request<{ capabilities: AgentModelCapabilities[] }>(
      "/agent-roles/model-capabilities",
    ),
  probeAgentModelCapability: (provider: string, model: string) =>
    request<AgentCapabilityProbeResult>(
      "/agent-roles/model-capabilities/probe",
      {
        method: "POST",
        body: JSON.stringify({ provider, model }),
      },
    ),
  getAgentPolicies: () =>
    request<{
      runtime: AgentRuntimePolicyView;
      supervisor: AgentSupervisorPolicyView;
    }>("/agent-policies"),
  updateAgentRuntimePolicy: (
    expectedRevision: number,
    policy: AgentRuntimePolicy,
  ) =>
    request<AgentRuntimePolicyView>("/agent-policies/runtime", {
      method: "PUT",
      body: JSON.stringify({ expectedRevision, policy }),
    }),
  resetAgentRuntimePolicy: () =>
    request<AgentRuntimePolicyView>("/agent-policies/runtime/reset", {
      method: "POST",
    }),
  agentRuntimePolicyAudit: () =>
    request<{ audit: AgentConfigAuditEntry[] }>(
      "/agent-policies/runtime/audit",
    ),
  updateAgentSupervisorPolicy: (
    expectedRevision: number,
    policy: AgentSupervisorPolicy,
  ) =>
    request<AgentSupervisorPolicyView>("/agent-policies/supervisor", {
      method: "PUT",
      body: JSON.stringify({ expectedRevision, policy }),
    }),
  resetAgentSupervisorPolicy: () =>
    request<AgentSupervisorPolicyView>("/agent-policies/supervisor/reset", {
      method: "POST",
    }),
  agentSupervisorPolicyAudit: () =>
    request<{ audit: AgentConfigAuditEntry[] }>(
      "/agent-policies/supervisor/audit",
    ),
  getToolGrantPolicy: () =>
    request<AgentToolGrantPolicyView>("/agent-tools/policy"),
  updateToolGrantPolicy: (
    expectedRevision: number,
    policy: AgentToolAcquisitionPolicy,
    reason: string,
  ) =>
    request<AgentToolGrantPolicyView>("/agent-tools/policy", {
      method: "PUT",
      body: JSON.stringify({ expectedRevision, policy, reason }),
    }),
  resetToolGrantPolicy: (reason: string) =>
    request<AgentToolGrantPolicyView>("/agent-tools/policy/reset", {
      method: "POST",
      body: JSON.stringify({ reason }),
    }),
  toolGrantPolicyAudit: () =>
    request<{ audit: AgentToolPolicyAuditEntry[] }>(
      "/agent-tools/policy/audit",
    ),
  listToolCatalogSources: () =>
    request<{ sources: AgentToolCatalogSource[] }>(
      "/agent-tools/catalog/sources",
    ),
  registerToolCatalogSource: (input: AgentToolSourceRegisterRequest) =>
    request<AgentToolCatalogSource>("/agent-tools/catalog/sources", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  trustToolCatalogSource: (sourceId: string, reason: string) =>
    request<AgentToolCatalogSource>(
      `/agent-tools/catalog/sources/${encodeURIComponent(sourceId)}/trust`,
      { method: "POST", body: JSON.stringify({ reason }) },
    ),
  listToolCatalog: () =>
    request<{ entries: AgentToolCatalogEntry[] }>("/agent-tools/catalog"),
  listToolGrants: (
    query: {
      campaignId?: string;
      attemptId?: string;
      state?: string;
      toolId?: string;
    } = {},
  ) =>
    request<{ grants: AgentToolGrant[] }>(
      `/agent-tools/grants${toolQuery({
        campaignId: query.campaignId,
        attemptId: query.attemptId,
        state: query.state,
        toolId: query.toolId,
      })}`,
    ),
  getToolGrant: (grantId: string) =>
    request<AgentToolGrant>(
      `/agent-tools/grants/${encodeURIComponent(grantId)}`,
    ),
  revokeToolGrant: (grantId: string, reason: string) =>
    request<AgentToolGrant>(
      `/agent-tools/grants/${encodeURIComponent(grantId)}/revoke`,
      { method: "POST", body: JSON.stringify({ reason }) },
    ),
  listToolRequests: (campaignId: string) =>
    request<{ requests: AgentToolRequestRecord[] }>(
      `/agent-tools/requests${toolQuery({ campaignId })}`,
    ),
  resolveToolRequest: (input: AgentToolRequestInput) =>
    request<AgentToolRequestResolution>("/agent-tools/requests/resolve", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  listToolOwnerRequests: (state?: string) =>
    request<{ requests: AgentToolOwnerRequestRecord[] }>(
      `/agent-tools/owner-requests${toolQuery({ state })}`,
    ),
  decideToolOwnerRequest: (
    ownerRequestId: string,
    approve: boolean,
    reason: string,
  ) =>
    request<AgentToolRequestResolution>(
      `/agent-tools/owner-requests/${encodeURIComponent(ownerRequestId)}/decision`,
      { method: "POST", body: JSON.stringify({ approve, reason }) },
    ),
  listExecutionProfiles: () =>
    request<ExecutionProfileList>("/execution-profiles"),
  getExecutionProfile: (id: string) =>
    request<ExecutionProfile>(`/execution-profiles/${encodeURIComponent(id)}`),
  createExecutionProfile: (input: ExecutionProfileWrite) =>
    request<ExecutionProfile>("/execution-profiles", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  updateExecutionProfile: (id: string, input: UpdateExecutionProfileRequest) =>
    request<ExecutionProfile>(`/execution-profiles/${encodeURIComponent(id)}`, {
      method: "PUT",
      body: JSON.stringify(input),
    }),
  setExecutionProfileDefault: (
    id: string,
    input: ExecutionProfileDefaultRequest,
  ) =>
    request<ExecutionProfileDefaultBinding>(
      `/execution-profiles/${encodeURIComponent(id)}/default`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  clearExecutionProfileDefault: (
    id: string,
    input: ExecutionProfileDefaultRequest,
  ) =>
    request<void>(`/execution-profiles/${encodeURIComponent(id)}/default`, {
      method: "DELETE",
      body: JSON.stringify(input),
    }),
  getProjectExecutionProfile: (projectId: string) =>
    request<ResolvedExecutionProfile>(
      `/projects/${encodeURIComponent(projectId)}/execution-profile`,
    ),
  getDelegation: (id: string) =>
    request<DelegationDetail>(`/delegations/${encodeURIComponent(id)}`),
  getProjectConfig: (projectId: string) =>
    request<ProjectConfig>(`/projects/${encodeURIComponent(projectId)}/config`),
  getAutonomyCharter: async (
    projectId: string,
  ): Promise<AutonomyCharter | null> => {
    try {
      return await request<AutonomyCharter>(
        `/projects/${encodeURIComponent(projectId)}/autonomy-charter`,
      );
    } catch (error) {
      if (error instanceof CoreApiError && error.status === 404) {
        return null;
      }
      throw error;
    }
  },
  saveAutonomyCharter: (
    projectId: string,
    input: SaveAutonomyCharterInput = {},
  ) =>
    request<AutonomyCharter>(
      `/projects/${encodeURIComponent(projectId)}/autonomy-charter`,
      {
        method: "POST",
        body: JSON.stringify({
          ...(input.scopeSummary !== undefined
            ? { scope_summary: input.scopeSummary }
            : {}),
          ...(input.excludedPaths !== undefined
            ? { excluded_paths: input.excludedPaths }
            : {}),
          ...(input.budgets !== undefined
            ? {
                budgets: {
                  max_cost_micros: input.budgets.maxCostMicros,
                  max_wall_clock_secs: input.budgets.maxWallClockSecs,
                  max_repair_cycles: input.budgets.maxRepairCycles,
                  max_tool_installs: input.budgets.maxToolInstalls,
                },
              }
            : {}),
          ...(input.allowedExternalEffects !== undefined
            ? { allowed_external_effects: input.allowedExternalEffects }
            : {}),
          ...(input.reservedActions !== undefined
            ? { reserved_actions: input.reservedActions }
            : {}),
        }),
      },
    ),
  listProjectRefs: (projectId: string) =>
    request<ProjectRefsProjection>(
      `/projects/${encodeURIComponent(projectId)}/refs`,
    ),
  listProjectFiles: (
    projectId: string,
    options: { ref?: string; path?: string } = {},
  ) => {
    const params = new URLSearchParams();
    if (options.ref) params.set("ref", options.ref);
    if (options.path) params.set("path", options.path);
    const query = params.toString();
    return request<ProjectTreeProjection>(
      `/projects/${encodeURIComponent(projectId)}/files${query ? `?${query}` : ""}`,
    );
  },
  getProjectFile: (
    projectId: string,
    options: { ref?: string; path: string },
  ) => {
    const params = new URLSearchParams({ path: options.path });
    if (options.ref) params.set("ref", options.ref);
    return request<ProjectFileProjection>(
      `/projects/${encodeURIComponent(projectId)}/file?${params.toString()}`,
    );
  },
  updateProjectConfig: (projectId: string, input: UpdateProjectConfig) =>
    request<ProjectConfig>(
      `/projects/${encodeURIComponent(projectId)}/config`,
      { method: "PUT", body: JSON.stringify(input) },
    ),
  listDelegations: () => request<DelegationProjection[]>("/delegations"),
  listLeadRequests: () => request<LeadRequestRecord[]>("/lead/requests"),
  getLeadRequest: (id: string) =>
    request<LeadRequestProjection>(`/lead/requests/${encodeURIComponent(id)}`),
  withdrawLeadRequest: (id: string, reason: string) =>
    request<LeadWithdrawalRecord>(
      `/lead/requests/${encodeURIComponent(id)}/withdraw`,
      { method: "POST", body: JSON.stringify({ reason }) },
    ),
  getAgenticScheduler: () =>
    request<{
      capacity: number;
      active: number;
      queued: number;
      resourcePolicy: string;
      worktreePolicy: string;
    }>("/agentic/scheduler"),
  setAgenticPriority: (id: string, priority: number) =>
    request<AgenticOperation>(
      `/agentic/requests/${encodeURIComponent(id)}/priority`,
      { method: "POST", body: JSON.stringify({ priority }) },
    ),
  assessAgenticRequest: (id: string) =>
    request<unknown>(`/agentic/requests/${encodeURIComponent(id)}/assess`, {
      method: "POST",
    }),
  getAgenticParticipants: (id: string) =>
    request<{ plan: AgenticParticipantPlanRecord | null }>(
      `/agentic/requests/${encodeURIComponent(id)}/participants`,
    ),
  recordAgenticParticipants: (id: string) =>
    request<{
      plan: AgenticParticipantPlanRecord;
      compiled: AgenticParticipantPlan;
    }>(`/agentic/requests/${encodeURIComponent(id)}/participants`, {
      method: "POST",
    }),
  getAgenticPlan: (id: string) =>
    request<{ graph: AgenticWorkGraphRecord | null }>(
      `/agentic/requests/${encodeURIComponent(id)}/plan`,
    ),
  getAgenticPlanning: (id: string) =>
    request<AgenticPlanningProjection>(
      `/agentic/requests/${encodeURIComponent(id)}/planning`,
    ),
  getPlanSummary: async (requestId: string): Promise<PlanSummary | null> => {
    try {
      return await request<PlanSummary>(
        `/agentic/requests/${encodeURIComponent(requestId)}/plan-summary`,
      );
    } catch (error) {
      if (error instanceof CoreApiError && error.status === 404) {
        return null;
      }
      throw error;
    }
  },
  savePlanSummary: (requestId: string, input: SavePlanSummaryInput = {}) =>
    request<PlanSummary>(
      `/agentic/requests/${encodeURIComponent(requestId)}/plan-summary`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  listLeadQuestions: (requestId: string) =>
    request<LeadQuestion[]>(
      `/agentic/requests/${encodeURIComponent(requestId)}/questions`,
    ),
  askLeadQuestion: (requestId: string, input: LeadQuestionInput) =>
    request<LeadQuestion>(
      `/agentic/requests/${encodeURIComponent(requestId)}/questions`,
      {
        method: "POST",
        body: JSON.stringify({
          prompt: input.prompt,
          kind: input.kind,
          options: input.options ?? [],
          required: input.required ?? true,
        }),
      },
    ),
  answerLeadQuestion: (requestId: string, questionId: string, answer: string) =>
    request<LeadQuestion>(
      `/agentic/requests/${encodeURIComponent(requestId)}/questions/${encodeURIComponent(questionId)}/answer`,
      { method: "POST", body: JSON.stringify({ answer }) },
    ),
  getAgenticEnvironment: (id: string) =>
    request<EnvironmentStateView>(
      `/agentic/requests/${encodeURIComponent(id)}/environment`,
    ),
  reviewAgenticEnvironment: (
    id: string,
    input: {
      planSha256: string;
      planRevision: number;
    },
  ) =>
    request<EnvironmentStateView>(
      `/agentic/requests/${encodeURIComponent(id)}/environment/review`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  recompileAgenticEnvironment: (id: string, input: { rationale: string }) =>
    request<EnvironmentStateView>(
      `/agentic/requests/${encodeURIComponent(id)}/environment/recompile`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  recompileAgenticPlan: (id: string, input: { rationale: string }) =>
    request<{
      plan: PlanningArtifactRecord;
      graph: AgenticWorkGraphRecord | null;
      review: PlanReviewRecord | null;
      artifacts: PlanningArtifactRecord[];
      environment: EnvironmentStateView;
      recompiled: boolean;
      previousRevision: number;
      revision: number;
    }>(`/agentic/requests/${encodeURIComponent(id)}/plan/recompile`, {
      method: "POST",
      body: JSON.stringify(input),
    }),
  getRequestTrace: (id: string, limit?: number) => {
    const params = new URLSearchParams();
    if (limit !== undefined) params.set("limit", String(limit));
    const query = params.toString();
    return request<WorkflowTraceView>(
      `/agentic/requests/${encodeURIComponent(id)}/trace${query ? `?${query}` : ""}`,
    );
  },
  reviewAgenticPlan: (
    id: string,
    input: {
      planRevision: number;
      planSha256: string;
      decision: "APPROVE" | "CHANGES_REQUESTED" | "REJECT";
      rationale: string;
    },
  ) =>
    request<AgenticPlanReviewOutcome>(
      `/agentic/requests/${encodeURIComponent(id)}/plan-review`,
      {
        method: "POST",
        body: JSON.stringify(input),
      },
    ),
  planAgenticRequest: (id: string) =>
    request<{
      graph: AgenticWorkGraphRecord;
      validated: AgenticWorkGraph;
      provider: string;
      model: string;
      usage: AgenticUsage;
    }>(`/agentic/requests/${encodeURIComponent(id)}/plan`, {
      method: "POST",
    }),
  getAgenticFindings: (id: string) =>
    request<{ findings: FindingDispositionRecord[] }>(
      `/agentic/requests/${encodeURIComponent(id)}/findings`,
    ),
  resolveAgenticFinding: (
    id: string,
    findingId: string,
    input: {
      status: "RESOLVED" | "REFUTED";
      evidenceRefs: string[];
      ownerDecision?: string;
    },
  ) =>
    request<FindingDispositionRecord>(
      `/agentic/requests/${encodeURIComponent(id)}/findings/${encodeURIComponent(findingId)}/disposition`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  getAgenticSpec: (id: string) =>
    request<AgenticSpecDetail>(
      `/agentic/requests/${encodeURIComponent(id)}/spec`,
    ),
  authorAgenticSpec: (id: string) =>
    request<{
      spec: AgenticSpecRecord;
      preview: AgenticFrozenSpec | null;
      provider: string;
      model: string;
      usage: AgenticUsage;
    }>(`/agentic/requests/${encodeURIComponent(id)}/spec`, {
      method: "POST",
    }),
  freezeAgenticSpec: (id: string, expectedSpecSha256: string) =>
    request<{ spec: AgenticSpecRecord; frozen: AgenticFrozenSpec }>(
      `/agentic/requests/${encodeURIComponent(id)}/spec/freeze`,
      {
        method: "POST",
        body: JSON.stringify({ expected_spec_sha256: expectedSpecSha256 }),
      },
    ),
  publishAgenticSpec: (id: string, confirm: boolean, local = false) =>
    request<{
      publication: AgenticSpecPublication;
      issues: AgenticSpecIssue[];
      local?: boolean;
    }>(`/agentic/requests/${encodeURIComponent(id)}/spec/publish`, {
      method: "POST",
      body: JSON.stringify({ confirm, local }),
    }),
  refreshAgenticSpec: (id: string) =>
    request<{ publication: AgenticSpecPublication; inSync: boolean }>(
      `/agentic/requests/${encodeURIComponent(id)}/spec/refresh`,
      { method: "POST" },
    ),
  getAgenticSpecBoard: () => request<AgenticSpecBoard>("/agentic/specs/board"),
  listAgenticCharters: (projectId?: string) =>
    request<{ charters: AgenticCharterRecord[] }>(
      `/agentic/charters${projectId ? `?project_id=${encodeURIComponent(projectId)}` : ""}`,
    ),
  createAgenticCharter: (input: {
    project_id: string;
    domains: string[];
    risk_appetite: "R0" | "R1" | "R2" | "R3";
    execution_autonomy: boolean;
    repair_autonomy: boolean;
    delivery_autonomy: boolean;
    reserved_matters: string[];
    expires_at: string;
  }) =>
    request<AgenticCharterRecord>("/agentic/charters", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  revokeAgenticCharter: (id: string, reason: string) =>
    request<AgenticCharterRecord>(
      `/agentic/charters/${encodeURIComponent(id)}/revoke`,
      { method: "POST", body: JSON.stringify({ reason }) },
    ),
  listAgenticDecisions: (projectId?: string, status?: "PENDING") => {
    const params = new URLSearchParams();
    if (projectId) params.set("project_id", projectId);
    if (status) params.set("status", status);
    const query = params.toString();
    return request<{ decisions: AgenticOwnerDecision[] }>(
      `/agentic/decisions${query ? `?${query}` : ""}`,
    );
  },
  createAgenticOwnerDecision: (input: {
    project_id: string;
    request_id?: string | null;
    campaign_id?: string | null;
    matter: string;
    risk: "R0" | "R1" | "R2" | "R3";
    options: string[];
    evidence: unknown;
    recommendation: string;
    deadline: string;
  }) =>
    request<AgenticOwnerDecision>("/agentic/decisions", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  resolveAgenticOwnerDecision: (
    id: string,
    option: string,
    rationale: string,
  ) =>
    request<AgenticOwnerDecision>(
      `/agentic/decisions/${encodeURIComponent(id)}/resolve`,
      { method: "POST", body: JSON.stringify({ option, rationale }) },
    ),
  getLicenseEvidenceReview: (requestId: string) =>
    request<{
      available: boolean;
      reservationId?: string;
      requestSha256?: string;
      review?: {
        decision: string;
        pin: string;
        name: string;
        version: string;
        licenseExpression: string;
        selectedBranch: string;
        useContext: string;
        paymentRequired: boolean;
      };
    }>(
      `/agentic/requests/${encodeURIComponent(requestId)}/license-evidence-review`,
    ),
  requestLicenseEvidenceReview: (
    requestId: string,
    input: { delegation_id: string; idempotency_key: string },
  ) =>
    request<{
      reservationId: string;
      provider: string;
      model: string;
      requestSha256: string;
      review: {
        decision: string;
        pin: string;
        name: string;
        version: string;
        licenseExpression: string;
        selectedBranch: string;
        useContext: string;
        paymentRequired: boolean;
      };
    }>(
      `/agentic/requests/${encodeURIComponent(requestId)}/license-evidence-review`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  recordLicenseDecision: (
    requestId: string,
    input: { delegation_id: string; idempotency_key: string },
  ) =>
    request<LicenseDecisionRecord>(
      `/agentic/requests/${encodeURIComponent(requestId)}/license-decision`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  listLicenseDecisions: (projectId: string) =>
    request<{ decisions: LicenseDecisionRecord[] }>(
      `/agentic/license-decisions?project_id=${encodeURIComponent(projectId)}`,
    ),
  revokeLicenseDecision: (id: string, reason: string) =>
    request<LicenseDecisionRecord>(
      `/agentic/license-decisions/${encodeURIComponent(id)}/revoke`,
      { method: "POST", body: JSON.stringify({ reason }) },
    ),
  revokeLicenseDelegation: (id: string, reason: string) =>
    request<{ delegationId: string; revoked: boolean }>(
      `/agentic/license-delegations/${encodeURIComponent(id)}/revoke`,
      { method: "POST", body: JSON.stringify({ reason }) },
    ),
  getAgenticKnowledge: (id: string) =>
    request<AgenticKnowledgeResponse>(
      `/agentic/requests/${encodeURIComponent(id)}/knowledge`,
    ),
  researchAgenticKnowledge: (id: string, library: string, query: string) =>
    request<{
      gap: KnowledgeGap;
      pack: AgenticKnowledgePackRecord;
      inventory: AgenticKnowledgeResponse["inventory"];
    }>(`/agentic/requests/${encodeURIComponent(id)}/knowledge`, {
      method: "POST",
      body: JSON.stringify({ library, query }),
    }),
  listAgenticSkills: (projectId?: string) =>
    request<AgenticSkillRegistryResponse>(
      `/agentic/skills${projectId ? `?project_id=${encodeURIComponent(projectId)}` : ""}`,
    ),
  getSkillRefreshStatus: () =>
    request<SkillRefreshStatus>("/agentic/skills/refresh"),
  runSkillRefresh: () =>
    request<{ report: SkillRefreshReport }>("/agentic/skills/refresh", {
      method: "POST",
    }),
  recordAgenticSkillUse: (
    revisionId: string,
    input: {
      request_id: string;
      outcome: "SUCCESS" | "FAILURE";
      evidence: string;
    },
  ) =>
    request<SkillRevision>(
      `/agentic/skills/${encodeURIComponent(revisionId)}/uses`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  reviewAgenticSkillLicense: (revisionId: string, license: string) =>
    request<SkillRevision>(
      `/agentic/skills/${encodeURIComponent(revisionId)}/license`,
      { method: "POST", body: JSON.stringify({ license }) },
    ),
  promoteAgenticSkill: (
    revisionId: string,
    input: {
      scope: "PROJECT" | "GLOBAL";
      owner_approved: boolean;
      confirm: boolean;
    },
  ) =>
    request<SkillRevision>(
      `/agentic/skills/${encodeURIComponent(revisionId)}/promote`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  reviewAgenticSkill: (revisionId: string) =>
    request<SkillRevision>(
      `/agentic/skills/${encodeURIComponent(revisionId)}/review`,
      { method: "POST" },
    ),
  revokeAgenticSkill: (revisionId: string, reason: string) =>
    request<SkillRevision>(
      `/agentic/skills/${encodeURIComponent(revisionId)}/revoke`,
      { method: "POST", body: JSON.stringify({ reason }) },
    ),
  listAgenticPortfolio: () =>
    request<AgenticPortfolioEntry[]>("/agentic/portfolio"),
  getAgenticRequest: (id: string) =>
    request<AgenticRequestDetail>(
      `/agentic/requests/${encodeURIComponent(id)}`,
    ),
  listIntakeRequests: (filters: IntakeRequestFilters = {}) => {
    const params = new URLSearchParams();
    if (filters.state) params.set("state", filters.state);
    if (filters.projectId) params.set("project_id", filters.projectId);
    if (filters.limit !== undefined) params.set("limit", String(filters.limit));
    if (filters.offset !== undefined)
      params.set("offset", String(filters.offset));
    const query = params.toString();
    return request<IntakeRequestSummary[]>(
      `/intake/requests${query ? `?${query}` : ""}`,
    );
  },
  getIntakeRequest: (id: string) =>
    request<IntakeRequestProjection>(
      `/intake/requests/${encodeURIComponent(id)}`,
    ),
  getIntakeFundingReadiness: (id: string) =>
    request<RequestFundingStatus>(
      `/intake/requests/${encodeURIComponent(id)}/funding-readiness`,
    ),
  getSubscriptionFunding: (provider: string) =>
    request<SubscriptionFundingStatus>(
      `/funding/subscription/${encodeURIComponent(provider)}`,
    ),
  createIntakeRequest: (input: NewIntakeRequest) =>
    request<IntakeRequestProjection>("/intake/requests", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  assessIntakeRequest: (id: string) =>
    request<IntakeRequestProjection>(
      `/intake/requests/${encodeURIComponent(id)}/assess`,
      { method: "POST" },
    ),
  createIntakeSubscriptionAdmission: (
    id: string,
    input: {
      assumption_id: string;
      confirmed_by: string;
      confirmed_at_ms: number;
      valid_until_ms: number;
      /** Omit when a durable Owner provider declaration covers the route. */
      extra_usage_disabled?: boolean;
      statement: string;
      test_profile_id: string;
      idempotency_key: string;
    },
  ) =>
    request<{ admissionId: string; state: string }>(
      `/intake/requests/${encodeURIComponent(id)}/subscription-admission`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  approveIntakeRequest: (id: string, input: ApproveIntakeRequest) =>
    request<IntakeRequestProjection>(
      `/intake/requests/${encodeURIComponent(id)}/approve`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  messageIntakeRequest: (id: string, input: IntakeMessageRequest) =>
    request<IntakeRequestProjection>(
      `/intake/requests/${encodeURIComponent(id)}/message`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  cancelIntakeRequest: (id: string, reason: string) =>
    request<IntakeRequestProjection>(
      `/intake/requests/${encodeURIComponent(id)}/cancel`,
      { method: "POST", body: JSON.stringify({ reason }) },
    ),
  enableExecutionPolicy: (projectId: string, input: ExecutionPolicyRequest) =>
    request<ExecutionPolicyResult>(
      `/projects/${encodeURIComponent(projectId)}/execution-policy`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  registerProject: (input: NewProjectRequest) =>
    request<Project>("/projects", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  getProjectImportOptions: () =>
    request<ProjectImportOptions>("/projects/import/options"),
  importProjectArchive: (
    name: string,
    idempotencyKey: string,
    archive: Uint8Array,
  ) => {
    const params = new URLSearchParams({
      name,
      idempotency_key: idempotencyKey,
    });
    return request<Project>(`/projects/import/archive?${params.toString()}`, {
      method: "POST",
      headers: { "content-type": "application/zip" },
      body: new Blob([archive as BlobPart]),
    });
  },
  importGitHubProject: (input: GitHubProjectImportRequest) =>
    request<GitHubProjectImportResult>("/projects/import/github", {
      method: "POST",
      body: JSON.stringify(input),
    }),
  getProjectSummary: (projectId: string) =>
    request<ProjectSummary>(
      `/projects/${encodeURIComponent(projectId)}/summary`,
    ),
  getProjectDiscovery: (projectId: string) =>
    request<ProjectDiscoveryView>(
      `/projects/${encodeURIComponent(projectId)}/discovery`,
    ),
  scanProjectDiscovery: (projectId: string) =>
    request<ProjectDiscoveryRecord>(
      `/projects/${encodeURIComponent(projectId)}/discovery`,
      { method: "POST" },
    ),
  getProjectSync: (projectId: string) =>
    request<ProjectSyncStatus>(
      `/projects/${encodeURIComponent(projectId)}/sync`,
    ),
  syncProject: (projectId: string) =>
    request<ProjectSyncStatus>(
      `/projects/${encodeURIComponent(projectId)}/sync`,
      { method: "POST" },
    ),
  configureProject: (projectId: string) =>
    request<ProjectConfigureResult>(
      `/projects/${encodeURIComponent(projectId)}/configure`,
      { method: "POST" },
    ),
  listActions: () => request<Action[]>("/actions"),
  listCampaigns: () => request<Campaign[]>("/campaigns"),
  getCampaignDetail: (id: string) =>
    request<CampaignDetail>(`/campaigns/${encodeURIComponent(id)}`),
  getCampaignStageTelemetry: (id: string) =>
    request<CampaignStageTelemetry>(
      `/campaigns/${encodeURIComponent(id)}/telemetry`,
    ),
  getCampaignAgentRuntime: (id: string) =>
    request<AgentRuntimeStatusDto>(
      `/campaigns/${encodeURIComponent(id)}/agent-runtime`,
    ),
  /**
   * Core returns a serialized `CampaignPreparation` that has no generated
   * TypeScript DTO at this candidate. Office intentionally does not declare a
   * hand-written copy: it refreshes the typed runtime projection instead.
   */
  prepareCampaignAgentRuntime: (id: string) =>
    request<void>(
      `/campaigns/${encodeURIComponent(id)}/agent-runtime/prepare`,
      {
        method: "POST",
      },
    ),
  listCampaignAgentHandoffs: (id: string) =>
    request<{ handoffs: AgentHandoffSummaryDto[] }>(
      `/campaigns/${encodeURIComponent(id)}/agent-handoffs`,
    ),
  getCampaignAgentHandoff: (id: string, handoffId: string) =>
    request<AgentHandoffDetailDto>(
      `/campaigns/${encodeURIComponent(id)}/agent-handoffs/${encodeURIComponent(handoffId)}`,
    ),
  /** Replay has no generated receipt DTO; the typed ledger refresh is authoritative. */
  replayCampaignAgentHandoff: (id: string, handoffId: string) =>
    request<void>(
      `/campaigns/${encodeURIComponent(id)}/agent-handoffs/${encodeURIComponent(handoffId)}/replay`,
      { method: "POST" },
    ),
  /** Cancellation has no generated receipt DTO; the typed ledger refresh is authoritative. */
  cancelCampaignAgentHandoff: (id: string, handoffId: string, reason: string) =>
    request<void>(
      `/campaigns/${encodeURIComponent(id)}/agent-handoffs/${encodeURIComponent(handoffId)}/cancel`,
      { method: "POST", body: JSON.stringify({ reason }) },
    ),
  getCampaignAgentSupervision: (id: string) =>
    request<AgentSupervisionDto>(
      `/campaigns/${encodeURIComponent(id)}/agent-supervision`,
    ),
  /** The decision response has no generated DTO; the supervision refresh is authoritative. */
  decideCampaignAgentSupervision: (
    id: string,
    proposalId: string,
    reason: string,
  ) =>
    request<void>(
      `/campaigns/${encodeURIComponent(id)}/agent-supervision/${encodeURIComponent(proposalId)}/decision`,
      { method: "POST", body: JSON.stringify({ reason }) },
    ),
  getCandidateDiff: (campaignId: string, candidateId: string) =>
    request<CandidateDiffSummary>(
      `/campaigns/${encodeURIComponent(campaignId)}/candidates/${encodeURIComponent(candidateId)}/diff`,
    ),
  retryIssueDelivery: (linkId: string, eventId: string) =>
    request<{
      event: IssueDeliveryEvent | null;
      delivery: IssueDeliveryOutcome;
    }>(
      `/issue-links/${encodeURIComponent(linkId)}/delivery/${encodeURIComponent(eventId)}/retry`,
      { method: "POST" },
    ),
  getProjectDeliveryPolicy: (projectId: string) =>
    request<ProjectDeliveryPolicyView>(
      `/projects/${encodeURIComponent(projectId)}/delivery-policy`,
    ),
  updateProjectDeliveryPolicy: (
    projectId: string,
    input: DeliveryPolicyWrite,
  ) =>
    request<{
      policy: DeliveryPolicy;
      created: boolean;
      binding: ProjectGitHubBinding;
    }>(`/projects/${encodeURIComponent(projectId)}/delivery-policy`, {
      method: "PUT",
      body: JSON.stringify(input),
    }),
  getCandidateDelivery: (campaignId: string, candidateId: string) =>
    request<DeliveryStatus>(
      `/campaigns/${encodeURIComponent(campaignId)}/candidates/${encodeURIComponent(candidateId)}/delivery`,
    ),
  deliverCandidate: (
    campaignId: string,
    candidateId: string,
    input: {
      operation: "OPEN_PR" | "MERGE";
      manual_confirmed: boolean;
      base_branch?: string;
    },
  ) =>
    request<DeliveryRunResult | CandidateDeliveryOpenResult>(
      `/campaigns/${encodeURIComponent(campaignId)}/candidates/${encodeURIComponent(candidateId)}/delivery`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  recordDeliveryRevert: (
    incidentId: string,
    input: {
      revert_pr_number: number;
      revert_merge_sha: string;
      rationale: string;
    },
  ) =>
    request<DeliveryRevertResult>(
      `/delivery/incidents/${encodeURIComponent(incidentId)}/revert`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  getProjectGitHub: (projectId: string) =>
    request<CandidatePullRequestBindingResult>(
      `/projects/${encodeURIComponent(projectId)}/github`,
    ),
  getCandidatePullRequest: (
    campaignId: string,
    candidateId: string,
    number: number,
  ) =>
    request<CandidatePullRequestStatus>(
      `/campaigns/${encodeURIComponent(campaignId)}/candidates/${encodeURIComponent(candidateId)}/pull-request?number=${encodeURIComponent(String(number))}`,
    ),
  getCandidatePullRequestDiff: (
    campaignId: string,
    candidateId: string,
    number: number,
  ) =>
    request<CandidatePullRequestDiffResult>(
      `/campaigns/${encodeURIComponent(campaignId)}/candidates/${encodeURIComponent(candidateId)}/pull-request/diff?number=${encodeURIComponent(String(number))}`,
    ),
  getCandidatePullRequestComments: (
    campaignId: string,
    candidateId: string,
    number: number,
  ) =>
    request<CandidatePullRequestCommentsResult>(
      `/campaigns/${encodeURIComponent(campaignId)}/candidates/${encodeURIComponent(candidateId)}/pull-request/comments?number=${encodeURIComponent(String(number))}`,
    ),
  openCandidatePullRequest: (
    campaignId: string,
    candidateId: string,
    input: {
      title: string;
      body?: string;
      head: string;
      base?: string;
      draft?: boolean;
    },
  ) =>
    request<CandidatePullRequestOpenResult>(
      `/campaigns/${encodeURIComponent(campaignId)}/candidates/${encodeURIComponent(candidateId)}/pull-request`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  commentOnCandidatePullRequest: (
    campaignId: string,
    candidateId: string,
    number: number,
    body: string,
  ) =>
    request<CandidatePullRequestCommentResult>(
      `/campaigns/${encodeURIComponent(campaignId)}/candidates/${encodeURIComponent(candidateId)}/pull-request/comments`,
      { method: "POST", body: JSON.stringify({ number, body }) },
    ),
  requestCandidatePullRequestReview: (
    campaignId: string,
    candidateId: string,
    number: number,
    reviewers: string[],
  ) =>
    request<CandidatePullRequestReviewResult>(
      `/campaigns/${encodeURIComponent(campaignId)}/candidates/${encodeURIComponent(candidateId)}/pull-request/review`,
      { method: "POST", body: JSON.stringify({ number, reviewers }) },
    ),
  mergeCandidatePullRequest: (
    campaignId: string,
    candidateId: string,
    input: {
      number: number;
      expected_head_sha: string;
      merge_method: "merge" | "squash" | "rebase";
      confirmed: boolean;
      commit_title?: string;
      commit_message?: string;
    },
  ) =>
    request<CandidatePullRequestMergeResult>(
      `/campaigns/${encodeURIComponent(campaignId)}/candidates/${encodeURIComponent(candidateId)}/pull-request/merge`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  repairCampaign: (
    campaignId: string,
    input: { confirm: boolean; reason: string },
  ) =>
    request<RepairCampaignResult>(
      `/campaigns/${encodeURIComponent(campaignId)}/repair`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  getCampaignProgress: (campaignId: string) =>
    request<CampaignProgress>(
      `/campaigns/${encodeURIComponent(campaignId)}/progress`,
    ),
  resolveCampaignProgressHold: (
    campaignId: string,
    workItemId: string,
    input: { resolution: ProgressHoldResolution; reason: string },
  ) =>
    request<ProgressHoldRecord>(
      `/campaigns/${encodeURIComponent(campaignId)}/progress/${encodeURIComponent(workItemId)}/resolve`,
      { method: "POST", body: JSON.stringify(input) },
    ),
  cancelCampaign: (campaignId: string, reason: string) =>
    request<Campaign>(`/campaigns/${encodeURIComponent(campaignId)}/cancel`, {
      method: "POST",
      body: JSON.stringify({ reason }),
    }),
  listWorkers: () => request<WorkerSummary[]>("/workers"),
  listProviderSessions: () => request<ProviderSession[]>("/provider/sessions"),
  listModelCalls: (limit = 100) =>
    request<ModelCallRecord[]>(`/model/calls?limit=${limit}`),
  listUnresolvedModelCalls: () =>
    request<ModelCallRecord[]>("/model/calls/unresolved"),
  getObservability: () => request<ObservabilityStatus>("/observability"),
  getToolGatewayStatus: () =>
    request<ToolGatewayStatus>("/tool_gateway/status"),
  getOverview: () => request<OfficeOverview>("/office/overview"),
  getGitHubConnection: () =>
    request<GitHubConnectionState>("/integrations/github"),
  updateGitHubConnection: (token: string) =>
    request<GitHubConnectionState>("/integrations/github", {
      method: "PUT",
      body: JSON.stringify({ token }),
    }),
  listGitHubRepositories: (query = "") => {
    const params = new URLSearchParams();
    if (query) params.set("query", query);
    const suffix = params.toString();
    return request<GitHubRepositoryList>(
      `/integrations/github/repositories${suffix ? `?${suffix}` : ""}`,
    );
  },
  bindProjectGitHub: (
    projectId: string,
    input: {
      owner: string;
      repo: string;
      repository_github_id?: number | null;
    },
  ) =>
    request<ProjectGitHubBindingResult>(
      `/projects/${encodeURIComponent(projectId)}/github`,
      {
        method: "POST",
        body: JSON.stringify(input),
      },
    ),
  syncProjectIssues: (projectId: string) =>
    request<GitHubSyncState>(
      `/projects/${encodeURIComponent(projectId)}/issues/sync`,
      { method: "POST" },
    ),
  listProjectIssues: (projectId: string, filters: GitHubIssueFilters = {}) => {
    const params = new URLSearchParams();
    if (filters.state) params.set("state", filters.state);
    if (filters.label) params.set("label", filters.label);
    if (filters.query) params.set("query", filters.query);
    if (filters.limit !== undefined) params.set("limit", String(filters.limit));
    if (filters.offset !== undefined)
      params.set("offset", String(filters.offset));
    const suffix = params.toString();
    return request<GitHubIssueList>(
      `/projects/${encodeURIComponent(projectId)}/issues${suffix ? `?${suffix}` : ""}`,
    );
  },
  getIssueIntake: (projectId: string) =>
    request<IssueIntakeState>(
      `/projects/${encodeURIComponent(projectId)}/issue-intake`,
    ),
  configureIssueIntakePolicy: (
    projectId: string,
    input: IssueIntakePolicyRequest,
  ) =>
    request<{ policy: IssueIntakePolicy; created: boolean }>(
      `/projects/${encodeURIComponent(projectId)}/issue-intake/policy`,
      { method: "PUT", body: JSON.stringify(input) },
    ),
  createIssueIntakeBatch: (projectId: string, input: IssueIntakeBatchRequest) =>
    request<{
      batch: IssueIntakeBatch;
      items: IssueIntakeBatchItem[];
      created: boolean;
    }>(`/projects/${encodeURIComponent(projectId)}/issue-intake/batches`, {
      method: "POST",
      body: JSON.stringify(input),
    }),
  dispatchIssueIntake: (projectId: string, batchId?: string) =>
    request<IssueIntakeDispatchResult>(
      `/projects/${encodeURIComponent(projectId)}/issue-intake/queue/dispatch`,
      {
        method: "POST",
        body: JSON.stringify(batchId ? { batch_id: batchId } : {}),
      },
    ),
  listParticipants: (filters: ParticipantFilters = {}) => {
    const params = new URLSearchParams();
    if (filters.role) params.set("role", filters.role);
    if (filters.provider) params.set("provider", filters.provider);
    if (filters.status) params.set("status", filters.status);
    if (filters.campaignId) params.set("campaign_id", filters.campaignId);
    if (filters.projectId) params.set("project_id", filters.projectId);
    if (filters.participantId)
      params.set("participant_id", filters.participantId);
    if (filters.limit !== undefined) params.set("limit", String(filters.limit));
    if (filters.offset !== undefined)
      params.set("offset", String(filters.offset));
    const query = params.toString();
    return request<ParticipantPage>(
      `/office/participants${query ? `?${query}` : ""}`,
    );
  },
  listToolEvents: (sessionRecordId: string, afterSequence = 0, limit = 100) =>
    request<ProviderToolEventProjection>(
      `/provider/sessions/${encodeURIComponent(sessionRecordId)}/tool_events?after_sequence=${afterSequence}&limit=${limit}`,
    ),
  getDecisions: () => request<DecisionList>("/office/decisions"),
  resolveModelCall: (id: string, actor: string, reason: string) =>
    request<void>(`/model/calls/${encodeURIComponent(id)}/resolve`, {
      method: "POST",
      body: JSON.stringify({ actor, reason }),
    }),
  getCandidateInterpretation: (candidateId: string) =>
    request<{
      candidateId: string;
      report: CheapOpsReport;
      reviewerReceiptIds: string[];
    }>(`/quality/candidates/${encodeURIComponent(candidateId)}/interpretation`),
  getCandidateReceipts: (candidateId: string) =>
    request<QualityReceipt[]>(
      `/quality/candidates/${encodeURIComponent(candidateId)}/receipts`,
    ),
  getGate: async (candidateId: string): Promise<Gate | null> => {
    try {
      return await request<Gate>(
        `/quality/candidates/${encodeURIComponent(candidateId)}/gate`,
      );
    } catch (error) {
      if (error instanceof CoreApiError && error.status === 404) {
        return null;
      }
      throw error;
    }
  },
};
