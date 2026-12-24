import type {
  AgentConfigAuditEntry,
  AgentModelCapabilities,
  AgentRoleConfigView,
  AgentRoleRouteInput,
  AgentRuntimePolicy,
  AgentRuntimePolicyView,
  AgentSupervisorPolicy,
  AgentSupervisorPolicyView,
  ReviewerRouteOverride,
  ReviewerSpecialization,
} from "./generated/agentRoles";
import type {
  AgentHandoffDetailDto,
  AgentHandoffSummaryDto,
  AgentRuntimeStatusDto,
  AgentSupervisionDto,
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
import type {
  DeliveryPolicyUpdateResult,
  DeliveryPolicyWrite,
  ProjectDeliveryPolicyView,
} from "./generated/deliveryPolicy";
import type {
  RequestFundingStatus,
  SubscriptionFundingStatus,
} from "./generated/funding";
import type { ProviderExtraUsageView } from "./generated/providers";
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
export type {
  DeliveryMode,
  DeliveryPolicy,
  DeliveryPolicyUpdateResult,
  DeliveryPolicyWrite,
  ProjectDeliveryPolicyView,
} from "./generated/deliveryPolicy";
export type {
  FundingQuotaStatus,
  OwnerControlledExtraUsage,
  RequestFundingAdmissionView,
  RequestFundingDeclarationView,
  RequestFundingRouteView,
  RequestFundingScope,
  RequestFundingStatus,
  RequestFundingVerdict,
  SubscriptionFundingStatus,
} from "./generated/funding";
export type {
  ProviderExtraUsageDeclarationView,
  ProviderExtraUsageView,
} from "./generated/providers";
export type { CampaignStageTelemetry } from "./generated/stageTelemetry";

import type {
  AccessOverview,
  Action,
  AgentCapabilityProbeResult,
  AgenticCharterRecord,
  AgenticFrozenSpec,
  AgenticKnowledgePackRecord,
  AgenticKnowledgeResponse,
  AgenticOperation,
  AgenticOwnerDecision,
  AgenticParticipantPlan,
  AgenticParticipantPlanRecord,
  AgenticPlanningProjection,
  AgenticPlanReviewOutcome,
  AgenticPortfolioEntry,
  AgenticRequestDetail,
  AgenticSkillRegistryResponse,
  AgenticSpecBoard,
  AgenticSpecDetail,
  AgenticSpecIssue,
  AgenticSpecPublication,
  AgenticSpecRecord,
  AgenticUsage,
  AgenticWorkGraph,
  AgenticWorkGraphRecord,
  ApproveIntakeRequest,
  AuthSession,
  AutonomyCharter,
  Campaign,
  CampaignDetail,
  CampaignProgress,
  CandidateDeliveryOpenResult,
  CandidateDiffSummary,
  CandidatePullRequestBindingResult,
  CandidatePullRequestCommentResult,
  CandidatePullRequestCommentsResult,
  CandidatePullRequestDiffResult,
  CandidatePullRequestMergeResult,
  CandidatePullRequestOpenResult,
  CandidatePullRequestReviewResult,
  CandidatePullRequestStatus,
  CheapOpsReport,
  DecisionList,
  DelegationDetail,
  DelegationProjection,
  DeliveryRevertResult,
  DeliveryRunResult,
  DeliveryStatus,
  DeviceChallenge,
  DeviceClaim,
  DeviceClaimPoll,
  DeviceSessionView,
  EnvironmentStateView,
  ExecutionPolicyRequest,
  ExecutionPolicyResult,
  ExecutionProfile,
  ExecutionProfileDefaultBinding,
  ExecutionProfileDefaultRequest,
  ExecutionProfileList,
  ExecutionProfileWrite,
  FindingDispositionRecord,
  Gate,
  GitHubConnectionState,
  GitHubIssueFilters,
  GitHubIssueList,
  GitHubProjectImportRequest,
  GitHubProjectImportResult,
  GitHubRepositoryList,
  GitHubSyncState,
  Health,
  IntakeMessageRequest,
  IntakeRequestFilters,
  IntakeRequestProjection,
  IntakeRequestSummary,
  IssueDeliveryEvent,
  IssueDeliveryOutcome,
  IssueIntakeBatch,
  IssueIntakeBatchItem,
  IssueIntakeBatchRequest,
  IssueIntakeDispatchResult,
  IssueIntakePolicy,
  IssueIntakePolicyRequest,
  IssueIntakeState,
  KnowledgeGap,
  LeadQuestion,
  LeadQuestionInput,
  LeadRequestProjection,
  LeadRequestRecord,
  LeadWithdrawalRecord,
  LicenseDecisionRecord,
  ModelCallRecord,
  NewIntakeRequest,
  NewProjectRequest,
  ObservabilityStatus,
  OfficeOverview,
  ParticipantFilters,
  ParticipantPage,
  PlanningArtifactRecord,
  PlanReviewRecord,
  PlanSummary,
  ProgressHoldRecord,
  ProgressHoldResolution,
  Project,
  ProjectConfig,
  ProjectConfigureResult,
  ProjectDiscoveryRecord,
  ProjectDiscoveryView,
  ProjectFileProjection,
  ProjectGitHubBindingResult,
  ProjectImportOptions,
  ProjectRefsProjection,
  ProjectSummary,
  ProjectSyncStatus,
  ProjectTreeProjection,
  ProviderAudit,
  ProviderModelDiscovery,
  ProviderSession,
  ProviderToolEventProjection,
  ProviderView,
  QualityReceipt,
  RecordedPlanReview,
  RepairCampaignResult,
  ResolvedExecutionProfile,
  ReviewerRouteOverrideInput,
  SaveAutonomyCharterInput,
  SavePlanSummaryInput,
  SecurityAuditEntry,
  SetupStatus,
  SkillRefreshReport,
  SkillRefreshStatus,
  SkillRevision,
  ToolGatewayStatus,
  UpdateExecutionProfileRequest,
  UpdateProjectConfig,
  UpdateProviderRequest,
  WorkerSummary,
  WorkflowTraceView,
} from "./generated/officeApi";

export type * from "./generated/officeApi";

let csrfToken: string | null = null;

type UnauthorizedListener = (error: CoreApiError) => void;
const unauthorizedListeners = new Set<UnauthorizedListener>();

/** Subscribe to central 401 notifications from authenticated Core API calls. */
export function onUnauthorized(listener: UnauthorizedListener): () => void {
  unauthorizedListeners.add(listener);
  return () => {
    unauthorizedListeners.delete(listener);
  };
}

function notifyUnauthorized(error: CoreApiError): void {
  for (const listener of [...unauthorizedListeners]) {
    try {
      listener(error);
    } catch {
      // A listener failure must not hide the original CoreApiError.
    }
  }
}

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
    const error = new CoreApiError(
      response.status,
      messageFromBody(response.status, text),
      body,
    );
    if (response.status === 401) notifyUnauthorized(error);
    throw error;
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
    const error = new CoreApiError(
      response.status,
      messageFromBody(response.status, text),
      body,
    );
    if (response.status === 401) notifyUnauthorized(error);
    throw error;
  }
  if (response.status === 204) {
    return undefined as T;
  }
  return (await response.json()) as T;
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
    request<DeliveryPolicyUpdateResult>(
      `/projects/${encodeURIComponent(projectId)}/delivery-policy`,
      {
        method: "PUT",
        body: JSON.stringify(input),
      },
    ),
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
