import type {
  AgentConfigAuditEntry,
  AgentModelCapabilities,
  AgentRoleConfigView,
  AgentRoleDefinition,
  AgentRoleFieldSources,
  AgentRoleRoute,
  AgentRuntimePolicyView,
  AgentSupervisorPolicyView,
} from "../coreApi";

const NOW = "2026-11-26T10:00:00Z";

export const verifiedCapability: AgentModelCapabilities = {
  provider: "opencode-go",
  model: "deepseek-v4.1-flash",
  declaredSupportsStructuredOutput: true,
  declaredSupportsToolCalls: true,
  declaredMaxContextTokens: 128000,
  declaredMaxOutputTokens: 32768,
  declarationSource: "provider-catalog",
  verifiedSupportsStructuredOutput: true,
  verifiedSupportsToolCalls: true,
  verifiedAt: "2026-11-26T09:00:00Z",
  verificationSource: "PROVIDER_PROBE",
  evidenceRef: "capability-probe:probe-1",
  verificationState: "VERIFIED",
  lastProbeId: "probe-1",
  lastProbeAt: "2026-11-26T09:00:00Z",
  updatedAt: NOW,
};

const unverifiedCapability: AgentModelCapabilities = {
  ...verifiedCapability,
  provider: "codex",
  model: "gpt-6-luna",
  declaredSupportsStructuredOutput: true,
  declaredSupportsToolCalls: true,
  verificationSource: "",
  verifiedAt: "",
  evidenceRef: "",
  verifiedSupportsStructuredOutput: false,
  verifiedSupportsToolCalls: false,
  verificationState: "UNVERIFIED",
  lastProbeId: null,
  lastProbeAt: null,
};

const failedCapability: AgentModelCapabilities = {
  ...verifiedCapability,
  provider: "fixture-unavailable",
  model: "fixture-model",
  verifiedAt: "2026-11-26T09:30:00Z",
  verificationSource: "PROVIDER_PROBE",
  evidenceRef: "capability-probe:probe-failed",
  verificationState: "FAILED",
  verifiedSupportsStructuredOutput: false,
  verifiedSupportsToolCalls: false,
  lastProbeId: "probe-failed",
  lastProbeAt: "2026-11-26T09:30:00Z",
};

export const capabilitiesFixture: AgentModelCapabilities[] = [
  verifiedCapability,
  unverifiedCapability,
  failedCapability,
];

const route = (patch: Partial<AgentRoleRoute> = {}): AgentRoleRoute => ({
  enabled: true,
  provider: "opencode-go",
  model: "deepseek-v4.1-flash",
  baseUrl: "https://opencode.ai/inference/go/openai/v1",
  thinking: "medium",
  maxInputTokens: 90000,
  maxOutputTokens: 32768,
  timeoutSeconds: 300,
  maxRetries: 2,
  toolPack: "IMPLEMENTATION",
  maxConcurrency: 2,
  fallbackPolicy: "FAIL_CLOSED",
  fallback: null,
  ...patch,
});

const seededRoute = (pack: AgentRoleRoute["toolPack"]): AgentRoleRoute =>
  route({
    enabled: false,
    provider: "",
    model: "",
    baseUrl: "",
    thinking: "default",
    toolPack: pack,
    maxConcurrency: 1,
  });

const sources = (
  source: AgentRoleFieldSources[keyof AgentRoleFieldSources],
  patch: Partial<AgentRoleFieldSources> = {},
): AgentRoleFieldSources => ({
  enabled: source,
  provider: source,
  model: source,
  baseUrl: source,
  thinking: source,
  maxInputTokens: source,
  maxOutputTokens: source,
  timeoutSeconds: source,
  maxRetries: source,
  toolPack: "ROLE_DEFINITION",
  maxConcurrency: source,
  fallbackPolicy: source,
  fallback: source,
  ...patch,
});

const definition = (
  role: string,
  displayName: string,
  roleClass: AgentRoleDefinition["roleClass"],
  sortOrder: number,
  pack: AgentRoleDefinition["defaultToolPack"],
  patch: Partial<AgentRoleDefinition> = {},
): AgentRoleDefinition => ({
  role,
  displayName,
  roleClass,
  requiresStructuredOutput: ![
    "explorer",
    "librarian",
    "implementer",
    "repairer",
  ].includes(role),
  requiresToolCalls: true,
  writesArtifacts: pack === "IMPLEMENTATION",
  readOnly: pack !== "IMPLEMENTATION",
  isReviewer: roleClass === "REVIEW",
  isSupervisor: roleClass === "SUPERVISION",
  allowedToolPacks: [pack],
  defaultToolPack: pack,
  sortOrder,
  ...patch,
});

function roleView(
  role: string,
  displayName: string,
  roleClass: AgentRoleDefinition["roleClass"],
  sortOrder: number,
  pack: AgentRoleDefinition["defaultToolPack"],
  configuredRoute: AgentRoleRoute,
  options: {
    source: AgentRoleConfigView["source"];
    isDefault: boolean;
    capability: AgentModelCapabilities | null;
    effectiveRoute?: AgentRoleRoute;
    fieldSources?: AgentRoleFieldSources;
    effectiveMaxConcurrency?: number;
    concurrencyLimitSource?: AgentRoleConfigView["concurrencyLimitSource"];
    executable?: boolean;
    blockers?: AgentRoleConfigView["blockers"];
    revision?: number;
  },
): AgentRoleConfigView {
  return {
    role,
    definition: definition(role, displayName, roleClass, sortOrder, pack),
    configuredRoute,
    effectiveRoute: options.effectiveRoute ?? configuredRoute,
    defaultRoute: seededRoute(pack),
    source: options.source,
    isDefault: options.isDefault,
    revision: options.revision ?? 3,
    currentUpdatedAt: NOW,
    defaultRevision: 1,
    defaultUpdatedAt: "2026-11-25T09:00:00Z",
    capabilities: options.capability,
    fieldSources: options.fieldSources ?? sources(options.source),
    executable: options.executable ?? true,
    blockers: options.blockers ?? [],
    effectiveMaxConcurrency:
      options.effectiveMaxConcurrency ?? configuredRoute.maxConcurrency,
    concurrencyLimitSource: options.concurrencyLimitSource ?? "ROLE",
  };
}

const implementations: Array<{
  role: string;
  displayName: string;
  roleClass: AgentRoleDefinition["roleClass"];
  pack: AgentRoleDefinition["defaultToolPack"];
  route?: AgentRoleRoute;
  source?: AgentRoleConfigView["source"];
  isDefault?: boolean;
  capability?: AgentModelCapabilities | null;
}> = [
  {
    role: "lead",
    displayName: "Lead Coordinator",
    roleClass: "COORDINATION",
    pack: "SUPERVISION",
    route: route({ toolPack: "SUPERVISION", thinking: "low" }),
    source: "EXPLICIT",
    capability: verifiedCapability,
  },
  {
    role: "triage",
    displayName: "Triage",
    roleClass: "ASSESSMENT",
    pack: "INTAKE",
    route: seededRoute("INTAKE"),
    source: "SEEDED_DEFAULT",
    isDefault: true,
    capability: null,
  },
  {
    role: "planner",
    displayName: "Planner",
    roleClass: "PLANNING",
    pack: "PLANNING",
    route: route({ toolPack: "PLANNING", thinking: "high" }),
    source: "EXPLICIT",
    capability: verifiedCapability,
  },
  {
    role: "spec_manager",
    displayName: "Spec Manager",
    roleClass: "SPECIFICATION",
    pack: "SPEC",
    route: seededRoute("SPEC"),
    source: "SEEDED_DEFAULT",
    isDefault: true,
    capability: null,
  },
  {
    role: "explorer",
    displayName: "Explorer",
    roleClass: "DISCOVERY",
    pack: "DISCOVERY",
    route: route({
      toolPack: "DISCOVERY",
      provider: "fixture-unavailable",
      model: "fixture-model",
    }),
    source: "EXPLICIT",
    capability: failedCapability,
    isDefault: false,
  },
  {
    role: "librarian",
    displayName: "Librarian",
    roleClass: "DISCOVERY",
    pack: "DISCOVERY",
    route: seededRoute("DISCOVERY"),
    source: "SEEDED_DEFAULT",
    isDefault: true,
    capability: null,
  },
  {
    role: "implementer",
    displayName: "Implementer",
    roleClass: "IMPLEMENTATION",
    pack: "IMPLEMENTATION",
    route: route({ maxConcurrency: 2 }),
    source: "EXPLICIT",
    capability: verifiedCapability,
  },
  {
    role: "repairer",
    displayName: "Repairer",
    roleClass: "REPAIR",
    pack: "IMPLEMENTATION",
    route: route({ maxConcurrency: 2 }),
    source: "EXPLICIT",
    capability: verifiedCapability,
  },
  {
    role: "semantic_reviewer",
    displayName: "Semantic Reviewer",
    roleClass: "REVIEW",
    pack: "REVIEW",
    route: route({ toolPack: "REVIEW", maxConcurrency: 8 }),
    source: "EXPLICIT",
    capability: verifiedCapability,
  },
  {
    role: "reviewer_functional",
    displayName: "Functional Reviewer",
    roleClass: "REVIEW",
    pack: "REVIEW",
    route: route({ toolPack: "REVIEW", maxConcurrency: 8 }),
    source: "EXPLICIT",
    capability: verifiedCapability,
  },
  {
    role: "reviewer_architecture",
    displayName: "Architecture Reviewer",
    roleClass: "REVIEW",
    pack: "REVIEW",
    route: seededRoute("REVIEW"),
    source: "SEEDED_DEFAULT",
    isDefault: true,
    capability: null,
  },
  {
    role: "reviewer_code_quality",
    displayName: "Code Quality Reviewer",
    roleClass: "REVIEW",
    pack: "REVIEW",
    route: seededRoute("REVIEW"),
    source: "SEEDED_DEFAULT",
    isDefault: true,
    capability: null,
  },
  {
    role: "reviewer_security",
    displayName: "Security Reviewer",
    roleClass: "REVIEW",
    pack: "REVIEW",
    route: seededRoute("REVIEW"),
    source: "SEEDED_DEFAULT",
    isDefault: true,
    capability: null,
  },
  {
    role: "reviewer_testing",
    displayName: "Testing Reviewer",
    roleClass: "REVIEW",
    pack: "REVIEW",
    route: seededRoute("REVIEW"),
    source: "SEEDED_DEFAULT",
    isDefault: true,
    capability: null,
  },
  {
    role: "reviewer_operability",
    displayName: "Operability Reviewer",
    roleClass: "REVIEW",
    pack: "REVIEW",
    route: seededRoute("REVIEW"),
    source: "SEEDED_DEFAULT",
    isDefault: true,
    capability: null,
  },
  {
    role: "supervisor",
    displayName: "Supervisor",
    roleClass: "SUPERVISION",
    pack: "SUPERVISION",
    route: seededRoute("SUPERVISION"),
    source: "SEEDED_DEFAULT",
    isDefault: true,
    capability: null,
  },
];

export const rolesFixture: AgentRoleConfigView[] = implementations.map(
  (entry, index) => {
    const configured = entry.route ?? seededRoute(entry.pack);
    const isImplementer =
      entry.role === "implementer" || entry.role === "repairer";
    const isReviewer = entry.roleClass === "REVIEW";
    const effectiveRoute: AgentRoleRoute = isImplementer
      ? { ...configured, maxConcurrency: 1 }
      : isReviewer
        ? { ...configured, maxConcurrency: 4 }
        : configured;
    const fieldSources = entry.isDefault
      ? sources("SEEDED_DEFAULT")
      : sources(entry.source ?? "EXPLICIT", {
          ...(isImplementer || isReviewer
            ? {
                maxConcurrency: isImplementer
                  ? ("POLICY_CEILING" as const)
                  : ("POLICY_CEILING" as const),
              }
            : {}),
        });
    return roleView(
      entry.role,
      entry.displayName,
      entry.roleClass,
      index + 1,
      entry.pack,
      configured,
      {
        source: entry.source ?? "EXPLICIT",
        isDefault: entry.isDefault ?? false,
        capability: entry.capability ?? null,
        effectiveRoute,
        fieldSources,
        effectiveMaxConcurrency: effectiveRoute.maxConcurrency,
        concurrencyLimitSource: isImplementer
          ? "IMPLEMENTER_POLICY"
          : isReviewer
            ? "REVIEWER_POLICY"
            : "ROLE",
        executable: entry.capability?.verificationState === "VERIFIED",
        blockers: !configured.enabled
          ? [
              {
                code: "ROLE_DISABLED",
                field: "enabled",
                message: "the role route is disabled",
              },
            ]
          : entry.capability?.verificationState === "FAILED"
            ? [
                {
                  code: "ROLE_CAPABILITY_FAILED",
                  field: "model",
                  message:
                    "the latest applied probe failed; the role is not executable",
                },
              ]
            : entry.capability === null
              ? [
                  {
                    code: "ROLE_CAPABILITY_UNVERIFIED",
                    field: "model",
                    message:
                      "the role route has no declared or verified capability",
                  },
                ]
              : [],
        revision: entry.isDefault ? 1 : 3,
      },
    );
  },
);

export const runtimePolicyFixture: AgentRuntimePolicyView = {
  effectivePolicy: {
    maxImplementerConcurrency: 1,
    maxReviewerConcurrency: 4,
    defaultTimeoutSeconds: 300,
    defaultMaxRetries: 2,
    handoffTtlSeconds: 900,
    noProgressThresholdPercent: 70,
    fallbackMode: "FAIL_CLOSED",
  },
  defaultPolicy: {
    maxImplementerConcurrency: 1,
    maxReviewerConcurrency: 4,
    defaultTimeoutSeconds: 300,
    defaultMaxRetries: 2,
    handoffTtlSeconds: 900,
    noProgressThresholdPercent: 70,
    fallbackMode: "FAIL_CLOSED",
  },
  source: "EXPLICIT",
  isDefault: false,
  revision: 3,
  currentUpdatedAt: NOW,
  defaultRevision: 1,
  defaultUpdatedAt: "2026-11-25T09:00:00Z",
};

// Migration 0089 seeds the supervisor role disabled/unconfigured with head
// source SEEDED_DEFAULT (the default revision), so the route is not owned by an
// explicit operator revision and no capability is bound until one is probed.
const supervisorRole =
  rolesFixture.find((role) => role.role === "supervisor") ??
  (rolesFixture[0] as AgentRoleConfigView);

export const supervisorPolicyFixture: AgentSupervisorPolicyView = {
  effectivePolicy: {
    enabled: false,
    triggers: {
      stageTransition: true,
      failedAttemptsThreshold: 3,
      repairThreshold: 2,
      noProgressPercent: 80,
      noProgressDiagnoseAfterCheckpoints: 2,
      reviewerBlocked: true,
      riskChange: false,
      budgetWarningPercent: 0,
      specAmbiguity: false,
      providerFailureThreshold: null,
      ownerMessage: false,
    },
    maxInterventionsPerCampaign: 3,
    interventionMode: "PROPOSAL_ONLY",
    cooldownSeconds: 300,
    escalateToOwner: true,
  },
  defaultPolicy: {
    enabled: false,
    triggers: {
      stageTransition: true,
      failedAttemptsThreshold: 3,
      repairThreshold: 2,
      noProgressPercent: 80,
      noProgressDiagnoseAfterCheckpoints: 2,
      reviewerBlocked: true,
      riskChange: false,
      budgetWarningPercent: 0,
      specAmbiguity: false,
      providerFailureThreshold: null,
      ownerMessage: false,
    },
    maxInterventionsPerCampaign: 3,
    interventionMode: "PROPOSAL_ONLY",
    cooldownSeconds: 300,
    escalateToOwner: true,
  },
  source: "SEEDED_DEFAULT",
  isDefault: true,
  revision: 1,
  currentUpdatedAt: "2026-11-25T09:00:00Z",
  defaultRevision: 1,
  defaultUpdatedAt: "2026-11-25T09:00:00Z",
  route: supervisorRole,
};

export const roleAuditFixture: AgentConfigAuditEntry[] = [
  {
    auditId: "audit-role-1",
    subject: "agent_role",
    role: "lead",
    policy: null,
    action: "UPDATE_ROUTE",
    actor: "owner",
    detail: "updated provider and model",
    createdAt: NOW,
  },
];

export const policyAuditFixture: AgentConfigAuditEntry[] = [
  {
    auditId: "audit-policy-1",
    subject: "agent_runtime_policy",
    role: null,
    policy: "runtime",
    action: "UPDATE_POLICY",
    actor: "owner",
    detail: "updated concurrency",
    createdAt: NOW,
  },
];
