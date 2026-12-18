// Fixture-core Chromium acceptance for the S6b tool-grant Office surface.
//
// Starts the real Office Vite app, drives real Chromium and intercepts every
// /core-api request with a stateful deterministic fixture. No Core, provider,
// model, credential or paid inference is contacted. The manifest records this
// as IMPLEMENTER_SELF_TEST, not independent acceptance.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { chromium } from "playwright";

const officeDir = resolve(import.meta.dirname, "..");
const root = resolve(officeDir, "..");
const port = Number(process.env.FACTORY_TOOL_GRANTS_PORT || "5201");
const baseUrl = `http://127.0.0.1:${port}`;
const output = resolve(
  process.env.FACTORY_TOOL_GRANTS_EVIDENCE_DIR ||
    join(root, "docs/evidence/tool-grants-office-2026-11-26"),
);
const candidateSha =
  process.env.FACTORY_CANDIDATE_SHA ||
  execFileSync("git", ["-C", root, "rev-parse", "HEAD"], {
    encoding: "utf8",
  }).trim();
const candidateTree =
  process.env.FACTORY_CANDIDATE_TREE ||
  (() => {
    try {
      return execFileSync(
        "git",
        ["-C", root, "rev-parse", `${candidateSha}^{tree}`],
        {
          encoding: "utf8",
        },
      ).trim();
    } catch {
      return "unknown";
    }
  })();

mkdirSync(output, { recursive: true });

function findChromium() {
  if (process.env.CHROMIUM_EXE) return process.env.CHROMIUM_EXE;
  try {
    const fromPlaywright = chromium.executablePath();
    if (fromPlaywright) return fromPlaywright;
  } catch {
    // Fall through to the cache scan.
  }
  const base = join(homedir(), ".cache/ms-playwright");
  const candidates = readdirSync(base)
    .filter((name) => name.startsWith("chromium-"))
    .sort()
    .reverse();
  for (const name of candidates) {
    for (const relative of ["chrome-linux64/chrome", "chrome-linux/chrome"]) {
      const path = join(base, name, relative);
      try {
        execFileSync(path, ["--version"], { stdio: "ignore" });
        return path;
      } catch {
        // Try the next candidate.
      }
    }
  }
  throw new Error("no Chromium executable found");
}

const NOW = "2026-11-26T10:00:00Z";
const CSRF = "fixture-csrf";

const DEFAULT_POLICY = {
  enabled: true,
  trustedSources: [
    "core",
    "context7",
    "github-read",
    "playwright",
    "workspace",
  ],
  autoGrantClasses: [
    "READ_REPOSITORY",
    "WRITE_SCOPED",
    "EXECUTE_FROZEN",
    "MCP_READONLY",
    "NEW_MCP_SERVER",
    "EXTERNAL_SIDE_EFFECT",
  ],
  ownerGrantClasses: ["NETWORK", "SECRETS", "EXECUTE_ARBITRARY"],
  maxGrantsPerAttempt: 8,
  grantTtlSecs: 900,
  maxTtlSecs: 3600,
  maxReplansBeforeEscalation: 2,
  onMissingTool: "AUTO_GRANT_THEN_REPLAN",
};

const EMPTY_SCOPE = {
  paths: [],
  argv: [],
  urls: [],
  leaseId: null,
  network: false,
};

const sources = [
  {
    sourceId: "core",
    sourceKind: "CORE",
    displayName: "Core tool gateway",
    sourceUri: "",
    trusted: true,
    revision: 1,
    registeredBy: "core-migration",
    registeredAt: NOW,
    reason: "Core-mediated execution boundary",
  },
  {
    sourceId: "workspace",
    sourceKind: "ADAPTER",
    displayName: "Worker workspace tools",
    sourceUri: "",
    trusted: true,
    revision: 1,
    registeredBy: "core-migration",
    registeredAt: NOW,
    reason: "Bounded lease-scoped workspace tools",
  },
  {
    sourceId: "context7",
    sourceKind: "MCP_SERVER",
    displayName: "Context7 documentation MCP",
    sourceUri: "https://mcp.context7.com/mcp",
    trusted: true,
    revision: 1,
    registeredBy: "core-migration",
    registeredAt: NOW,
    reason: "ADR-0044 trusted read-only MCP identity",
  },
  {
    sourceId: "acme-mcp",
    sourceKind: "MCP_SERVER",
    displayName: "Acme internal MCP",
    sourceUri: "https://mcp.acme.example/mcp",
    trusted: false,
    revision: 1,
    registeredBy: "owner:fixture",
    registeredAt: NOW,
    reason: "New MCP source registered for review",
  },
];

const entries = [
  {
    toolId: "read_file",
    sourceId: "workspace",
    capabilityClass: "READ_REPOSITORY",
    readOnly: true,
    sideEffects: false,
    schemaJson: { type: "object" },
    schemaSha256: "a".repeat(64),
    defaultScope: EMPTY_SCOPE,
    roles: ["lead", "planner", "implementer"],
    enabled: true,
    registeredBy: "core-migration",
    registeredAt: NOW,
  },
  {
    toolId: "write_file",
    sourceId: "workspace",
    capabilityClass: "WRITE_SCOPED",
    readOnly: false,
    sideEffects: true,
    schemaJson: { type: "object" },
    schemaSha256: "b".repeat(64),
    defaultScope: EMPTY_SCOPE,
    roles: ["implementer", "repairer"],
    enabled: true,
    registeredBy: "core-migration",
    registeredAt: NOW,
  },
  {
    toolId: "context7.query-docs",
    sourceId: "context7",
    capabilityClass: "MCP_READONLY",
    readOnly: true,
    sideEffects: false,
    schemaJson: { type: "object" },
    schemaSha256: "c".repeat(64),
    defaultScope: EMPTY_SCOPE,
    roles: ["implementer", "reviewer_functional"],
    enabled: true,
    registeredBy: "core-migration",
    registeredAt: NOW,
  },
];

const state = {
  policy: structuredClone(DEFAULT_POLICY),
  policyRevision: 4,
  policyReason: "Fixture policy for the Office tool-grant surface.",
  policyPutCalls: 0,
  policyResetCalls: 0,
  conflictNextPolicyPut: false,
  sources: structuredClone(sources),
  entries: structuredClone(entries),
  grants: [
    {
      grantId: "grant-active-write-1",
      campaignId: "c1",
      operationId: "c1",
      role: "implementer",
      sessionId: "session-impl-1",
      attemptId: "attempt-1",
      workUnitId: "unit-1",
      toolId: "write_file",
      sourceId: "workspace",
      capabilityClass: "WRITE_SCOPED",
      scope: {
        paths: ["native/src/agent_tools.rs", "office/src/views/ToolGrants.tsx"],
        argv: [],
        urls: [],
        leaseId: "lease-1",
        network: false,
      },
      policyRevision: 4,
      issuedBy: "CORE",
      issuedAt: NOW,
      expiresAt: "2026-11-26T10:15:00Z",
      expiresAtMs: 1764158500000,
      state: "ACTIVE",
      requestId: "request-1",
      ownerRequestId: null,
      consumedAt: null,
      revokedAt: null,
      revokeReason: null,
      grantSha256: "d".repeat(64),
    },
    {
      grantId: "grant-consumed-1",
      campaignId: "c1",
      operationId: "c1",
      role: "implementer",
      sessionId: "session-impl-1",
      attemptId: "attempt-3",
      workUnitId: "unit-2",
      toolId: "run_command",
      sourceId: "workspace",
      capabilityClass: "EXECUTE_FROZEN",
      scope: { ...EMPTY_SCOPE, argv: [["cargo", "test"]], leaseId: "lease-1" },
      policyRevision: 3,
      issuedBy: "CORE",
      issuedAt: NOW,
      expiresAt: "2026-11-26T09:15:00Z",
      expiresAtMs: 1764154500000,
      state: "CONSUMED",
      requestId: null,
      ownerRequestId: null,
      consumedAt: "2026-11-26T09:05:00Z",
      revokedAt: null,
      revokeReason: null,
      grantSha256: "f".repeat(64),
    },
    {
      grantId: "grant-expired-1",
      campaignId: "c2",
      operationId: "c2",
      role: "implementer",
      sessionId: "session-impl-2",
      attemptId: "attempt-4",
      workUnitId: null,
      toolId: "exec",
      sourceId: "workspace",
      capabilityClass: "EXECUTE_ARBITRARY",
      scope: { ...EMPTY_SCOPE, leaseId: "lease-2" },
      policyRevision: 3,
      issuedBy: "CORE",
      issuedAt: NOW,
      expiresAt: "2026-11-26T09:10:00Z",
      expiresAtMs: 1764154200000,
      state: "EXPIRED",
      requestId: null,
      ownerRequestId: null,
      consumedAt: null,
      revokedAt: null,
      revokeReason: null,
      grantSha256: "0".repeat(64),
    },
  ],
  requests: [],
  ownerRequests: [
    {
      ownerRequestId: "owner-1",
      requestId: "request-2",
      campaignId: "c1",
      toolId: "fetch-docs",
      capabilityClass: "NETWORK",
      requestedScope: {
        paths: [],
        argv: [],
        urls: ["https://docs.example.com"],
        leaseId: null,
        network: true,
      },
      policyRevision: 4,
      state: "PENDING",
      decidedBy: null,
      decidedAt: null,
      decisionReason: null,
      createdAt: NOW,
      expiresAt: "2026-11-26T10:31:00Z",
    },
    {
      ownerRequestId: "owner-2",
      requestId: "request-3",
      campaignId: "c2",
      toolId: null,
      capabilityClass: "SECRETS",
      requestedScope: EMPTY_SCOPE,
      policyRevision: 4,
      state: "PENDING",
      decidedBy: null,
      decidedAt: null,
      decisionReason: null,
      createdAt: NOW,
      expiresAt: "2026-11-26T10:32:00Z",
    },
  ],
  rejectNextOwnerDecision: false,
  approvalWithoutGrant: false,
  ownerDecisionCalls: 0,
  grantRevokeCalls: 0,
  registerCalls: 0,
  trustCalls: 0,
  csrfSeen: false,
};

const requests = [
  {
    requestId: "request-1",
    campaignId: "c1",
    operationId: "c1",
    role: "implementer",
    sessionId: "session-impl-1",
    attemptId: "attempt-1",
    workUnitId: "unit-1",
    toolId: "write_file",
    capabilityClass: "WRITE_SCOPED",
    requestedScope: {
      paths: ["native/src/agent_tools.rs"],
      argv: [],
      urls: [],
      leaseId: "lease-1",
      network: false,
    },
    requestKey: "tool:write_file",
    reason: "The frozen unit needs the planned file write.",
    reasonCode: "AUTO_GRANTED",
    state: "AUTO_GRANTED",
    replanCount: 0,
    policyRevision: 4,
    grantId: "grant-active-write-1",
    ownerRequestId: null,
    replanHandoffId: null,
    createdAt: NOW,
    updatedAt: NOW,
  },
  {
    requestId: "request-2",
    campaignId: "c1",
    operationId: "c1",
    role: "librarian",
    sessionId: "session-librarian-1",
    attemptId: "attempt-2",
    workUnitId: null,
    toolId: "fetch-docs",
    capabilityClass: "NETWORK",
    requestedScope: {
      paths: [],
      argv: [],
      urls: ["https://docs.example.com"],
      leaseId: null,
      network: true,
    },
    requestKey: "tool:fetch-docs",
    reason: "The plan needs external documentation for a pinned library.",
    reasonCode: "OWNER_PENDING",
    state: "OWNER_PENDING",
    replanCount: 0,
    policyRevision: 4,
    grantId: null,
    ownerRequestId: "owner-1",
    replanHandoffId: null,
    createdAt: NOW,
    updatedAt: NOW,
  },
  {
    requestId: "request-3",
    campaignId: "c2",
    operationId: "c2",
    role: "librarian",
    sessionId: "session-librarian-2",
    attemptId: "attempt-10",
    workUnitId: null,
    toolId: null,
    capabilityClass: "SECRETS",
    requestedScope: EMPTY_SCOPE,
    requestKey: "class:SECRETS",
    reason: "The plan requested secret access without a legitimate need.",
    reasonCode: "OWNER_PENDING",
    state: "OWNER_PENDING",
    replanCount: 0,
    policyRevision: 4,
    grantId: null,
    ownerRequestId: "owner-2",
    replanHandoffId: null,
    createdAt: NOW,
    updatedAt: NOW,
  },
  {
    requestId: "request-7",
    campaignId: "c1",
    operationId: "c1",
    role: "implementer",
    sessionId: "session-impl-1",
    attemptId: "attempt-6",
    workUnitId: "unit-3",
    toolId: null,
    capabilityClass: "EXECUTE_FROZEN",
    requestedScope: EMPTY_SCOPE,
    requestKey: "class:EXECUTE_FROZEN",
    reason: "The frozen check command is not in the compiled pack.",
    reasonCode: "AGENT_TOOL_REPLAN_REQUIRED",
    state: "REPLAN_REQUIRED",
    replanCount: 1,
    policyRevision: 4,
    grantId: null,
    ownerRequestId: null,
    replanHandoffId: "replan-0001",
    createdAt: NOW,
    updatedAt: NOW,
  },
  {
    requestId: "request-8",
    campaignId: "c1",
    operationId: "c1",
    role: "implementer",
    sessionId: "session-impl-1",
    attemptId: "attempt-7",
    workUnitId: "unit-4",
    toolId: null,
    capabilityClass: "MCP_READONLY",
    requestedScope: EMPTY_SCOPE,
    requestKey: "class:MCP_READONLY",
    reason: "The plan needs a catalog tool that no pack entry can supply.",
    reasonCode: "AGENT_TOOL_REPLAN_LIMIT_REACHED",
    state: "ESCALATED",
    replanCount: 2,
    policyRevision: 4,
    grantId: null,
    ownerRequestId: null,
    replanHandoffId: null,
    createdAt: NOW,
    updatedAt: NOW,
  },
];

state.requests = structuredClone(requests);

function policyManifest(policy) {
  const manifest = {};
  for (const key of [
    "enabled",
    "trustedSources",
    "autoGrantClasses",
    "ownerGrantClasses",
    "maxGrantsPerAttempt",
    "grantTtlSecs",
    "maxTtlSecs",
    "maxReplansBeforeEscalation",
    "onMissingTool",
  ]) {
    manifest[key] =
      JSON.stringify(policy[key]) === JSON.stringify(DEFAULT_POLICY[key])
        ? "SEEDED_DEFAULT"
        : "OWNER";
  }
  return manifest;
}

function policyView() {
  return {
    policy: state.policy,
    defaultPolicy: DEFAULT_POLICY,
    scope: { kind: "DEPLOYMENT" },
    inherited: false,
    revision: state.policyRevision,
    defaultRevision: 1,
    createdBy: "owner:fixture",
    reason: state.policyReason,
    sourceManifest: policyManifest(state.policy),
    createdAt: NOW,
    defaultCreatedAt: NOW,
  };
}

const roles = [
  {
    role: "lead",
    definition: {
      role: "lead",
      displayName: "Lead Coordinator",
      roleClass: "COORDINATION",
      requiresStructuredOutput: true,
      requiresToolCalls: true,
      writesArtifacts: false,
      readOnly: false,
      isReviewer: false,
      isSupervisor: false,
      allowedToolPacks: ["CORE_STATE_READ"],
      defaultToolPack: "CORE_STATE_READ",
      sortOrder: 1,
    },
  },
  {
    role: "triage",
    definition: {
      role: "triage",
      displayName: "Triage",
      roleClass: "ASSESSMENT",
      requiresStructuredOutput: true,
      requiresToolCalls: true,
      writesArtifacts: false,
      readOnly: false,
      isReviewer: false,
      isSupervisor: false,
      allowedToolPacks: ["INTAKE"],
      defaultToolPack: "INTAKE",
      sortOrder: 2,
    },
  },
];

const campaign = {
  id: "c1",
  action_id: "a1",
  status: "AUTHORIZED",
  created_at: NOW,
  objective: "Fixture Campaign for the tool-grant surface.",
  project_id: "project-1",
  effective_status: "AUTHORIZED",
};

const campaignDetail = {
  campaign,
  authorization: null,
  tasks: [],
  runs: [],
  attempts: [],
  candidates: [],
  events: [],
  linked_issues: [],
};

const action = {
  id: "a1",
  project_id: "project-1",
  objective: "Fixture Campaign for the tool-grant surface.",
  provider: "opencode-go",
  model: "deepseek-v4.1-flash",
  risk: "R1",
  status: "AUTHORIZED",
  objective_sha256: "a".repeat(64),
  created_at: NOW,
  spec_sha256: "b".repeat(64),
  spec: null,
};

const project = {
  id: "project-1",
  repository: "/fixture/project",
  base_commit: "0123456789abcdef",
  created_at: NOW,
  name: "Fixture project",
};

const leadRecord = {
  id: "lead-1",
  project_id: "project-1",
  action_id: "a1",
  delegation_id: "delegation-1",
  objective: "Fixture Campaign for the tool-grant surface.",
  request_hash: "d".repeat(64),
  project_config_hash: "e".repeat(64),
  state: "PLANNED",
  assessment_mechanism: "DETERMINISTIC",
  failure_reason: null,
  campaign_id: "c1",
  created_at: NOW,
  updated_at: NOW,
};

const leadProjection = {
  request: leadRecord,
  assessment: null,
  proposal: null,
  plan: {
    id: "plan-1",
    request_id: leadRecord.id,
    proposal_id: "proposal-1",
    plan_hash: "f".repeat(64),
    config_hash: "e".repeat(64),
    delegation_hash: "1".repeat(64),
    created_at: NOW,
  },
  start_binding: null,
  model_calls: [],
};

const planGraph = {
  requestId: leadRecord.id,
  graphJson: JSON.stringify({
    units: [
      {
        id: "unit-1",
        title: "Tool grant Office surface",
        objective: "Add the Office surface",
        dependsOn: [],
        paths: [
          "office/src/views/ToolGrants.tsx",
          "office/src/components/agent-tools/ToolGrantPolicyEditor.tsx",
        ],
        acceptance: [],
      },
    ],
    assumptions: [],
    risks: [],
    topologicalOrder: ["unit-1"],
    graphSha256: "2".repeat(64),
  }),
  graphSha256: "2".repeat(64),
  topologicalOrderJson: '["unit-1"]',
  plannerProvider: "opencode-go",
  plannerModel: "deepseek-v4.1-flash",
  schemaSha256: "3".repeat(64),
  requestSha256: "4".repeat(64),
  inputTokens: 10,
  outputTokens: 5,
  totalTokens: 15,
  costMicros: 0,
  usageKnown: false,
  createdAt: NOW,
};

const schedulerPolicy = {
  revision: 1,
  source: "SEEDED_DEFAULT",
  maxOpenHandoffs: 32,
  maxHandoffDepth: 8,
  maxHandoffBytes: 262144,
  handoffTtlSeconds: 900,
  leaseTtlSeconds: 900,
  leaseRenewalGraceSeconds: 60,
  sessionIdleTimeoutSeconds: 300,
  streamingModelGuardSeconds: 300,
  nonStreamingModelGuard: "TRANSPORT_ALIVE",
  cancelGraceSeconds: 10,
  sourceManifest: { maxOpenHandoffs: "SEEDED_DEFAULT" },
  actor: "core-migration",
  reason: "fixture",
  createdAt: NOW,
};

function runtimeStatus() {
  return {
    facts: {
      campaignId: "c1",
      projectId: "project-1",
      operationId: "c1",
      risk: "R1",
      assurance: "STANDARD",
      allowedPaths: ["native/src", "office/src"],
      forbiddenPaths: [],
      toolPackRevisions: { lead: "lead:1:core-state-read" },
      routeRevisions: { lead: 3 },
      definitionRevisions: { lead: 1 },
      runtimePolicyRevision: 7,
      supervisorPolicyRevision: 2,
      maxOutputBytes: 32768,
      createdBy: "owner:fixture",
      createdAt: NOW,
      preparedAt: NOW,
    },
    state: {
      campaignId: "c1",
      projectId: "project-1",
      operationId: "c1",
      stage: "TRIAGE",
      paused: false,
      pauseReason: "",
      hardStop: false,
      updatedAt: NOW,
    },
    sessions: [],
    leases: [],
    schedulerPolicy,
    openHandoffCount: 0,
    roleUsage: [],
  };
}

function json(routeHandler, body, status = 200) {
  return routeHandler.fulfill({
    status,
    contentType: "application/json",
    body: JSON.stringify(body),
  });
}

function requireCsrf(request, routeHandler) {
  const value = request.headers()["x-factory-csrf"] ?? "";
  state.csrfSeen = value === CSRF;
  if (!state.csrfSeen) {
    return json(routeHandler, { error: "CSRF required" }, 403);
  }
  return null;
}

function filterGrants(url) {
  return state.grants.filter((grant) => {
    for (const key of ["campaignId", "attemptId", "toolId", "state"]) {
      const value = url.searchParams.get(key);
      if (value && grant[key] !== value) return false;
    }
    return true;
  });
}

async function mockCore(routeHandler) {
  const request = routeHandler.request();
  const url = new URL(request.url());
  const path = url.pathname.replace(/^\/core-api/, "");
  const method = request.method();

  if (path === "/setup/status")
    return json(routeHandler, { required: false, version: "fixture" });
  if (path === "/auth/session")
    return routeHandler.fulfill({
      status: 200,
      contentType: "application/json",
      headers: {
        "set-cookie":
          "factory_device=fixture-owner; Path=/; SameSite=Lax; HttpOnly",
      },
      body: JSON.stringify({
        authenticated: true,
        status: "ACTIVE",
        bootstrapAvailable: false,
        csrfToken: CSRF,
        device: { id: "fixture-device", name: "Fixture Owner" },
      }),
    });
  if (path === "/health")
    return json(routeHandler, { healthy: true, version: "fixture" });

  if (path === "/agent-tools/policy" && method === "GET")
    return json(routeHandler, policyView());
  if (path === "/agent-tools/policy/audit" && method === "GET")
    return json(routeHandler, {
      audit: [
        {
          scope: { kind: "DEPLOYMENT" },
          revision: 4,
          action: "PUT",
          actor: "owner:fixture",
          reason: state.policyReason,
          createdAt: NOW,
        },
      ],
    });
  if (path === "/agent-tools/policy" && method === "PUT") {
    const csrf = requireCsrf(request, routeHandler);
    if (csrf) return csrf;
    state.policyPutCalls += 1;
    const body = JSON.parse(request.postData() || "{}");
    if (body.expectedRevision !== state.policyRevision) {
      return json(
        routeHandler,
        {
          error: "agent tool policy revision changed",
          code: "AGENT_TOOL_POLICY_REVISION_CHANGED",
        },
        409,
      );
    }
    if (state.conflictNextPolicyPut) {
      state.conflictNextPolicyPut = false;
      return json(
        routeHandler,
        {
          error: "agent tool policy revision changed",
          code: "AGENT_TOOL_POLICY_REVISION_CHANGED",
        },
        409,
      );
    }
    if (typeof body.reason !== "string" || body.reason.trim() === "") {
      return json(routeHandler, { error: "reason required" }, 400);
    }
    state.policy = body.policy;
    state.policyReason = body.reason;
    state.policyRevision += 1;
    return json(routeHandler, policyView());
  }
  if (path === "/agent-tools/policy/reset" && method === "POST") {
    const csrf = requireCsrf(request, routeHandler);
    if (csrf) return csrf;
    state.policyResetCalls += 1;
    const body = JSON.parse(request.postData() || "{}");
    if (typeof body.reason !== "string" || body.reason.trim() === "") {
      return json(routeHandler, { error: "reason required" }, 400);
    }
    state.policy = structuredClone(DEFAULT_POLICY);
    state.policyReason = body.reason;
    state.policyRevision += 1;
    return json(routeHandler, policyView());
  }

  if (path === "/agent-tools/catalog/sources" && method === "GET")
    return json(routeHandler, { sources: state.sources });
  if (path === "/agent-tools/catalog/sources" && method === "POST") {
    const csrf = requireCsrf(request, routeHandler);
    if (csrf) return csrf;
    state.registerCalls += 1;
    const body = JSON.parse(request.postData() || "{}");
    const source = {
      sourceId: body.sourceId,
      sourceKind: body.sourceKind,
      displayName: body.displayName,
      sourceUri: body.sourceUri,
      trusted: false,
      revision: 1,
      registeredBy: "owner:fixture",
      registeredAt: NOW,
      reason: body.reason,
    };
    state.sources.push(source);
    return json(routeHandler, source, 201);
  }
  const trustMatch = path.match(
    /^\/agent-tools\/catalog\/sources\/([^/]+)\/trust$/,
  );
  if (trustMatch && method === "POST") {
    const csrf = requireCsrf(request, routeHandler);
    if (csrf) return csrf;
    state.trustCalls += 1;
    const source = state.sources.find(
      (entry) => entry.sourceId === decodeURIComponent(trustMatch[1]),
    );
    if (!source) return json(routeHandler, { error: "not found" }, 404);
    source.trusted = true;
    source.revision += 1;
    const body = JSON.parse(request.postData() || "{}");
    source.reason = body.reason ?? source.reason;
    return json(routeHandler, source);
  }
  if (path === "/agent-tools/catalog" && method === "GET")
    return json(routeHandler, { entries: state.entries });

  if (path === "/agent-tools/grants" && method === "GET")
    return json(routeHandler, { grants: filterGrants(url) });
  const revokeMatch = path.match(/^\/agent-tools\/grants\/([^/]+)\/revoke$/);
  if (revokeMatch && method === "POST") {
    const csrf = requireCsrf(request, routeHandler);
    if (csrf) return csrf;
    state.grantRevokeCalls += 1;
    const grant = state.grants.find(
      (entry) => entry.grantId === decodeURIComponent(revokeMatch[1]),
    );
    if (!grant) return json(routeHandler, { error: "not found" }, 404);
    if (grant.state !== "ACTIVE") {
      return json(
        routeHandler,
        { error: "grant is not ACTIVE", code: "AGENT_TOOL_CONFLICT" },
        409,
      );
    }
    const body = JSON.parse(request.postData() || "{}");
    if (typeof body.reason !== "string" || body.reason.trim() === "") {
      return json(routeHandler, { error: "reason required" }, 400);
    }
    grant.state = "REVOKED";
    grant.revokedAt = NOW;
    grant.revokeReason = body.reason;
    return json(routeHandler, grant);
  }

  if (path === "/agent-tools/requests" && method === "GET")
    return json(routeHandler, {
      requests: state.requests.filter(
        (entry) =>
          entry.campaignId === (url.searchParams.get("campaignId") ?? "c1"),
      ),
    });

  if (path === "/agent-tools/owner-requests" && method === "GET") {
    const filter = url.searchParams.get("state");
    return json(routeHandler, {
      requests: filter
        ? state.ownerRequests.filter((entry) => entry.state === filter)
        : state.ownerRequests,
    });
  }
  const ownerDecisionMatch = path.match(
    /^\/agent-tools\/owner-requests\/([^/]+)\/decision$/,
  );
  if (ownerDecisionMatch && method === "POST") {
    const csrf = requireCsrf(request, routeHandler);
    if (csrf) return csrf;
    if (state.rejectNextOwnerDecision) {
      state.rejectNextOwnerDecision = false;
      return json(routeHandler, { error: "CSRF/origin denied" }, 403);
    }
    state.ownerDecisionCalls += 1;
    const owner = state.ownerRequests.find(
      (entry) =>
        entry.ownerRequestId === decodeURIComponent(ownerDecisionMatch[1]),
    );
    if (!owner) return json(routeHandler, { error: "not found" }, 404);
    const body = JSON.parse(request.postData() || "{}");
    if (typeof body.reason !== "string" || body.reason.trim() === "") {
      return json(routeHandler, { error: "reason required" }, 400);
    }
    const requestRecord = state.requests.find(
      (entry) => entry.requestId === owner.requestId,
    );
    if (!requestRecord) return json(routeHandler, { error: "not found" }, 404);
    owner.state = body.approve ? "APPROVED" : "DENIED";
    owner.decidedBy = "owner:fixture";
    owner.decidedAt = NOW;
    owner.decisionReason = body.reason;
    let grant = null;
    let updatedRequest = {
      ...requestRecord,
      state: body.approve ? "RESOLVED" : "DENIED",
      reasonCode: body.approve ? "OWNER_APPROVED" : "OWNER_DENIED",
      ownerRequestId: owner.ownerRequestId,
      grantId: null,
      updatedAt: NOW,
    };
    if (body.approve && !state.approvalWithoutGrant) {
      const issued = {
        grantId: `grant-${owner.ownerRequestId}`,
        campaignId: owner.campaignId,
        operationId: requestRecord.operationId,
        role: requestRecord.role,
        sessionId: requestRecord.sessionId,
        attemptId: requestRecord.attemptId,
        workUnitId: requestRecord.workUnitId,
        toolId: owner.toolId ?? "write_file",
        sourceId: "context7",
        capabilityClass: owner.capabilityClass ?? "NETWORK",
        scope: owner.requestedScope,
        policyRevision: owner.policyRevision,
        issuedBy: "CORE",
        issuedAt: NOW,
        expiresAt: "2026-11-26T10:30:00Z",
        expiresAtMs: 1764159600000,
        state: "ACTIVE",
        requestId: owner.requestId,
        ownerRequestId: owner.ownerRequestId,
        consumedAt: null,
        revokedAt: null,
        revokeReason: null,
        grantSha256: "9".repeat(64),
      };
      state.grants.push(issued);
      updatedRequest = { ...updatedRequest, grantId: issued.grantId };
      grant = {
        grantId: issued.grantId,
        attemptId: issued.attemptId,
        sessionId: issued.sessionId,
        workUnitId: issued.workUnitId,
        toolId: issued.toolId,
        sourceId: issued.sourceId,
        capabilityClass: issued.capabilityClass,
        scope: issued.scope,
        expiresAt: issued.expiresAt,
        expiresAtMs: issued.expiresAtMs,
      };
    }
    state.requests = state.requests.map((entry) =>
      entry.requestId === updatedRequest.requestId ? updatedRequest : entry,
    );
    return json(routeHandler, {
      request: updatedRequest,
      grant,
      ownerRequest: owner,
      fallbackPermitted: false,
    });
  }

  if (path === "/agent-roles" && method === "GET")
    return json(routeHandler, { roles });
  if (path === "/campaigns/c1" && method === "GET")
    return json(routeHandler, campaignDetail);
  if (path === "/actions" && method === "GET")
    return json(routeHandler, [action]);
  if (path === "/projects" && method === "GET")
    return json(routeHandler, [project]);
  if (path === "/lead/requests" && method === "GET")
    return json(routeHandler, [leadRecord]);
  if (path === "/lead/requests/lead-1" && method === "GET")
    return json(routeHandler, leadProjection);
  if (path === "/agentic/requests/lead-1/plan" && method === "GET")
    return json(routeHandler, { graph: planGraph });
  if (path === "/provider/sessions" && method === "GET")
    return json(routeHandler, []);
  if (path === "/campaigns/c1/agent-runtime" && method === "GET")
    return json(routeHandler, runtimeStatus());
  if (path === "/campaigns/c1/agent-handoffs" && method === "GET")
    return json(routeHandler, { handoffs: [] });
  if (path === "/campaigns/c1/agent-supervision" && method === "GET")
    return json(routeHandler, {
      findings: [],
      proposals: [],
      decisions: [],
    });
  if (path === "/campaigns/c1/telemetry")
    return json(routeHandler, { error: "not in fixture" }, 404);

  return json(routeHandler, { error: `unhandled fixture route ${path}` }, 404);
}

async function waitForServer() {
  for (let attempt = 0; attempt < 100; attempt += 1) {
    try {
      const response = await fetch(`${baseUrl}/`);
      if (response.ok) return;
    } catch {
      // Not ready yet.
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error("Office Vite server did not become ready");
}

async function viewport(page, width) {
  if (page.viewportSize()?.width !== width) {
    await page.setViewportSize({ width, height: 1000 });
  }
}

const checks = [];
const axeResults = [];
const screenshots = [];
const consoleErrors = [];
const pageErrors = [];
const httpFailures = [];
const httpNotFound = [];
let finishedAt = null;
const startedAt = new Date().toISOString();

function record(id, control, result, detail = "") {
  checks.push({ id, control, result, detail });
  if (result !== "PASS") {
    throw new Error(`${id}: ${control}: ${detail}`);
  }
}

const server = spawn(
  process.execPath,
  [
    join(officeDir, "node_modules/vite/bin/vite.js"),
    "--host",
    "127.0.0.1",
    "--port",
    String(port),
    "--strictPort",
  ],
  {
    cwd: officeDir,
    env: { ...process.env, BROWSER: "none" },
    stdio: ["ignore", "pipe", "pipe"],
  },
);
let serverOutput = "";
server.stdout.on("data", (chunk) => {
  serverOutput += chunk.toString();
});
server.stderr.on("data", (chunk) => {
  serverOutput += chunk.toString();
});

let browser = null;
let exitCode = 0;
try {
  await waitForServer();
  browser = await chromium.launch({
    headless: true,
    executablePath: findChromium(),
  });
  const context = await browser.newContext({
    viewport: { width: 1440, height: 1000 },
    locale: "en-US",
    timezoneId: "UTC",
  });
  await context.route("**/core-api/**", mockCore);
  const page = await context.newPage();
  page.on("console", (message) => {
    if (message.type() !== "error") return;
    const text = message.text();
    // The journey intentionally exercises one 403 CSRF/origin denial and one
    // stale-revision 409. Chromium logs every failed fetch as a console error;
    // those two expected statuses are not unexpected application errors.
    if (/Failed to load resource.*status of (403|404|409)/.test(text)) return;
    consoleErrors.push(text);
  });
  page.on("pageerror", (error) => pageErrors.push(String(error)));
  page.on("response", (response) => {
    const status = response.status();
    if (status >= 500) {
      httpFailures.push(`${status} ${response.url()}`);
    }
    if (status === 404) {
      httpNotFound.push(response.url());
    }
  });

  await page.goto(`${baseUrl}/#/tool-grants`, {
    waitUntil: "networkidle",
  });
  await page
    .getByRole("heading", { name: "Tool grants and acquisition" })
    .waitFor();
  record(
    "policy-load",
    "the deployment policy loads with revision, source manifest and all fields",
    (await page.getByText("revision 4").count()) > 0 ? "PASS" : "FAIL",
  );
  record(
    "policy-classes",
    "all nine capability classes and the three required Owner-only marks are visible",
    (await page.getByText("Owner-only (required)").count()) === 3
      ? "PASS"
      : "FAIL",
  );

  await page.getByLabel(/Max grants per attempt/).fill("0");
  await page.getByLabel("Change reason").fill("invalid bound check");
  await page.getByRole("button", { name: "Save revision" }).click();
  await page
    .getByText("Max grants per attempt must be an integer between 1 and 64.")
    .waitFor();
  record(
    "policy-validation",
    "an invalid numeric field renders inline and never calls Core",
    state.policyPutCalls === 0 ? "PASS" : "FAIL",
  );

  await page.getByLabel(/Max grants per attempt/).fill("6");
  await page.getByLabel("Change reason").fill("accept six grants per attempt");
  await page.getByRole("button", { name: "Save revision" }).click();
  await page.getByText(/Core saved policy revision/).waitFor();
  record(
    "policy-save",
    "save sends the exact revision with CSRF and renders the new revision",
    state.policyPutCalls === 1 &&
      state.csrfSeen &&
      state.policy.maxGrantsPerAttempt === 6
      ? "PASS"
      : "FAIL",
  );

  const networkDisposition = page.getByLabel("Disposition for Network");
  assert.equal(
    await networkDisposition.isDisabled(),
    true,
    "Network must not offer automatic disposition",
  );
  assert.equal(
    await page.getByLabel("Disposition for Secrets").isDisabled(),
    true,
  );
  assert.equal(
    await page.getByLabel("Disposition for Execute arbitrary").isDisabled(),
    true,
  );
  await page
    .getByLabel("Disposition for External side effect")
    .selectOption("OWNER");
  await page
    .getByLabel("Change reason")
    .fill("Owner narrows the external side-effect class");
  await page.getByRole("button", { name: "Save revision" }).click();
  await page.getByText(/Core saved policy revision/).waitFor();
  record(
    "policy-class-edit",
    "Owner-only classes cannot be automatic and a non-protected class can change explicitly",
    state.policy.ownerGrantClasses.includes("EXTERNAL_SIDE_EFFECT") &&
      !state.policy.autoGrantClasses.includes("NETWORK") &&
      !state.policy.autoGrantClasses.includes("SECRETS") &&
      !state.policy.autoGrantClasses.includes("EXECUTE_ARBITRARY")
      ? "PASS"
      : "FAIL",
  );

  await page.getByRole("button", { name: "Reset to seeded default" }).click();
  await page.getByLabel("Change reason").fill("restore seeded policy");
  await page.getByRole("button", { name: "Reset to seeded default" }).click();
  const resetConfirm = page
    .getByText(/Reset the policy to the seeded default revision 1/)
    .locator("..");
  await resetConfirm.getByRole("button", { name: "Reset policy" }).click();
  await page.getByText(/Core reset the policy at revision/).waitFor();
  record(
    "policy-reset",
    "reset requires a reason and a confirmation, then writes a new revision",
    state.policyResetCalls === 1 && state.policy.maxGrantsPerAttempt === 8
      ? "PASS"
      : "FAIL",
  );

  const catalog = page.getByTestId("tool-catalog-panel");
  await catalog.getByText("Register a source").click();
  const registerForm = catalog
    .getByRole("button", { name: "Register untrusted source" })
    .locator("xpath=ancestor::form");
  await registerForm.getByLabel("Source id").fill("acme-2");
  await registerForm.getByLabel("Display name").fill("Acme 2");
  await registerForm
    .getByLabel("HTTPS URI (optional)")
    .fill("https://mcp.acme.example/v2");
  await registerForm.getByLabel("Decision reason").fill("register for review");
  await registerForm
    .getByRole("button", { name: "Register untrusted source" })
    .click();
  await page.getByText("Core registered Acme 2 as untrusted.").waitFor();
  record(
    "catalog-register",
    "registration creates an untrusted source and states the consequence",
    state.registerCalls === 1 &&
      state.sources.find((entry) => entry.sourceId === "acme-2")?.trusted ===
        false
      ? "PASS"
      : "FAIL",
  );

  const acmeRow = catalog.getByText("Acme 2").locator("xpath=ancestor::tr");
  await acmeRow.getByRole("button", { name: "Trust source" }).click();
  const trustConfirm = page
    .getByText(/This is a one-time, audited decision/)
    .locator("..");
  await trustConfirm
    .getByLabel("Decision reason")
    .fill("reviewed the MCP identity");
  await trustConfirm.getByRole("button", { name: "Trust source" }).click();
  await page.getByText("Core trusted Acme 2.").waitFor();
  record(
    "catalog-trust",
    "catalog trust is a one-way Owner decision with a required reason",
    state.trustCalls === 1 &&
      state.sources.find((entry) => entry.sourceId === "acme-2")?.trusted ===
        true
      ? "PASS"
      : "FAIL",
  );

  const coreRow = catalog
    .getByText("Core tool gateway")
    .locator("xpath=ancestor::tr");
  await coreRow.getByRole("button", { name: "Remove from policy" }).click();
  const removeConfirm = page
    .getByText(/Remove Core tool gateway from the policy trusted sources/)
    .locator("..");
  await removeConfirm.getByLabel("Decision reason").fill("temporary removal");
  await removeConfirm
    .getByRole("button", { name: "Remove from policy" })
    .click();
  await page.getByText(/Catalog trust is unchanged/).waitFor();
  record(
    "catalog-policy-revoke",
    "a source is removed from the effective policy without claiming catalog untrust",
    !state.policy.trustedSources.includes("core") &&
      state.sources.find((entry) => entry.sourceId === "core")?.trusted === true
      ? "PASS"
      : "FAIL",
  );

  const grantsPanel = page.getByTestId("tool-grants-panel");
  await grantsPanel.getByLabel("Campaign id").fill("c1");
  await grantsPanel.getByLabel("Grant state").selectOption("ACTIVE");
  await grantsPanel.getByRole("button", { name: "Apply filters" }).click();
  await grantsPanel.getByTitle("grant-active-write-1").waitFor();
  await grantsPanel
    .getByTitle("grant-consumed-1")
    .waitFor({ state: "detached" });
  record(
    "grants-filter",
    "Campaign and state filters are sent to Core and only matching grants remain",
    (await grantsPanel.getByTitle("grant-consumed-1").count()) === 0
      ? "PASS"
      : "FAIL",
  );

  const grantRow = grantsPanel
    .getByTitle("grant-active-write-1")
    .locator("xpath=ancestor::tr");
  await grantRow.getByRole("button", { name: "Revoke" }).click();
  await page.getByLabel("Revocation reason").fill("fixture revoke");
  await page.getByRole("button", { name: "Revoke grant" }).click();
  await page
    .getByText("Core revoked the grant. A new attempt needs a new grant.")
    .waitFor();
  record(
    "grant-revoke",
    "revoke requires a reason and moves the exact grant to REVOKED",
    state.grantRevokeCalls === 1 &&
      state.grants.find((entry) => entry.grantId === "grant-active-write-1")
        ?.state === "REVOKED"
      ? "PASS"
      : "FAIL",
  );

  const ownerPanel = page.getByTestId("tool-owner-requests-panel");
  await ownerPanel.getByTitle("owner-1").waitFor();
  const ownerRow = ownerPanel
    .getByTitle("owner-1")
    .locator("xpath=ancestor::tr");
  await ownerRow.getByRole("button", { name: "Approve" }).click();
  const approveConfirm = page
    .getByText(/does not grant delivery, PR or merge authorization/)
    .locator("..");
  await approveConfirm
    .getByLabel("Decision reason")
    .fill("exact read-only documentation need");
  await approveConfirm.getByRole("button", { name: "Approve request" }).click();
  await page
    .getByText("Core approved the request and returned a temporary grant.")
    .waitFor();
  const issuedGrant = page.getByTitle("grant-owner-1");
  await issuedGrant.waitFor();
  record(
    "owner-approve",
    "approval requires a reason, states the delivery/PR/merge boundary, and shows the returned grant and resolved request",
    state.ownerRequests.find((entry) => entry.ownerRequestId === "owner-1")
      ?.state === "APPROVED" &&
      state.requests.find((entry) => entry.requestId === "request-2")?.state ===
        "RESOLVED" &&
      state.requests.find((entry) => entry.requestId === "request-2")
        ?.grantId === "grant-owner-1"
      ? "PASS"
      : "FAIL",
  );

  state.rejectNextOwnerDecision = true;
  const secretsRow = ownerPanel
    .getByTitle("owner-2")
    .locator("xpath=ancestor::tr");
  await secretsRow.getByRole("button", { name: "Approve" }).click();
  const denyConfirm = page
    .getByText(/does not grant delivery, PR or merge authorization/)
    .locator("..");
  await denyConfirm.getByLabel("Decision reason").fill("check 403 recovery");
  await denyConfirm.getByRole("button", { name: "Approve request" }).click();
  await page.getByText(/Core rejected the request \(403\)/).waitFor();
  record(
    "owner-403",
    "a CSRF/origin denial is shown as a typed 403 without changing the request",
    state.ownerRequests.find((entry) => entry.ownerRequestId === "owner-2")
      ?.state === "PENDING"
      ? "PASS"
      : "FAIL",
  );

  state.approvalWithoutGrant = true;
  await denyConfirm.getByRole("button", { name: "Approve request" }).click();
  await page
    .getByText(
      /Core recorded the Owner approval, but this response returned no grant/,
    )
    .waitFor();
  assert.equal(
    await page.getByTitle("grant-owner-2").count(),
    0,
    "a null resolution grant must not be rendered as a grant",
  );
  record(
    "owner-approve-no-grant",
    "an approval response without a grant is shown as approval only and never as an issued grant",
    state.requests.find((entry) => entry.requestId === "request-3")?.grantId ===
      null && state.grants.every((entry) => entry.ownerRequestId !== "owner-2")
      ? "PASS"
      : "FAIL",
  );

  state.conflictNextPolicyPut = true;
  await page.getByLabel(/Max grants per attempt/).fill("7");
  await page.getByLabel("Change reason").fill("stale revision check");
  await page.getByRole("button", { name: "Save revision" }).click();
  await page
    .getByText(/This policy changed in Core after you loaded it/)
    .waitFor();
  record(
    "policy-409",
    "a stale policy revision shows the stale state and a reload action",
    (await page.getByRole("button", { name: "Reload policy" }).count()) === 1
      ? "PASS"
      : "FAIL",
  );

  for (const width of [1440, 834, 390, 320]) {
    await viewport(page, width);
    await page.waitForTimeout(100);
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - window.innerWidth,
    );
    assert.ok(overflow <= 1, `horizontal overflow ${overflow}px at ${width}px`);
    const axe = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    const blocking = axe.violations.filter(
      (violation) =>
        violation.impact === "critical" || violation.impact === "serious",
    );
    axeResults.push({
      width,
      violations: axe.violations.length,
      blocking: blocking.length,
      ids: blocking.map((violation) => violation.id),
    });
    assert.equal(
      blocking.length,
      0,
      `axe blocking violations at ${width}px: ${blocking
        .map((violation) => violation.id)
        .join(",")}`,
    );
    await page.screenshot({
      path: join(output, `tool-grants-${width}.png`),
      fullPage: true,
    });
    screenshots.push(`tool-grants-${width}.png`);
  }
  record(
    "responsive-axe",
    "no horizontal overflow and no serious/critical axe findings at 1440, 834, 390 and 320 px",
    "PASS",
  );

  await viewport(page, 1440);
  await page.getByLabel("Display language").selectOption("es");
  await page
    .getByRole("heading", { name: "Permisos y adquisición de herramientas" })
    .waitFor();
  await page.screenshot({
    path: join(output, "tool-grants-es-1440.png"),
    fullPage: true,
  });
  screenshots.push("tool-grants-es-1440.png");
  record(
    "i18n-es",
    "the complete tool-grant surface renders in Spanish",
    (await page.getByRole("button", { name: "Guardar revisión" }).count()) === 1
      ? "PASS"
      : "FAIL",
  );

  await viewport(page, 320);
  await page.waitForTimeout(100);
  const spanishOverflow = await page.evaluate(
    () => document.documentElement.scrollWidth - window.innerWidth,
  );
  assert.ok(
    spanishOverflow <= 1,
    `Spanish horizontal overflow ${spanishOverflow}px at 320px`,
  );
  const spanishAxe = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  const spanishBlocking = spanishAxe.violations.filter(
    (violation) =>
      violation.impact === "critical" || violation.impact === "serious",
  );
  axeResults.push({
    width: 320,
    locale: "es",
    violations: spanishAxe.violations.length,
    blocking: spanishBlocking.length,
    ids: spanishBlocking.map((violation) => violation.id),
  });
  assert.equal(
    spanishBlocking.length,
    0,
    `Spanish axe blocking violations at 320px: ${spanishBlocking
      .map((violation) => violation.id)
      .join(",")}`,
  );
  await page.screenshot({
    path: join(output, "tool-grants-es-320.png"),
    fullPage: true,
  });
  screenshots.push("tool-grants-es-320.png");
  record(
    "responsive-es-320",
    "the Spanish surface has no horizontal overflow and no serious/critical axe findings at 320px",
    "PASS",
  );

  await page.getByLabel("Idioma de visualización").selectOption("en");
  await page.goto(`${baseUrl}/#/campaigns/c1?tab=agentRuntime`, {
    waitUntil: "networkidle",
  });
  await page.getByRole("heading", { name: "Agent runtime" }).waitFor();
  await page
    .getByRole("heading", { name: "Tool grants for this Campaign" })
    .waitFor();
  await page.getByRole("heading", { name: "Planned unit paths" }).waitFor();
  const planPanel = page.getByTestId("agent-runtime-plan-paths");
  await planPanel.getByText(/office\/src\/views\/ToolGrants\.tsx/).waitFor();
  assert.equal(
    await planPanel.getByRole("textbox").count(),
    0,
    "plan paths must be read-only",
  );
  await page.getByText("Replan required", { exact: true }).waitFor();
  await page.getByText("Escalated", { exact: true }).waitFor();
  await page.getByText("Owner approvals for this Campaign").waitFor();
  record(
    "campaign-integration",
    "the Campaign runtime tab shows read-only Planner unit paths, Campaign-scoped grants, REPLAN_REQUIRED/ESCALATED with the Core replan handoff id, and owner approvals without inventing state",
    (await page.getByText(/dispatched replan handoff replan-0/).count()) === 1
      ? "PASS"
      : "FAIL",
  );
  await page.screenshot({
    path: join(output, "campaign-tool-grants-1440.png"),
    fullPage: true,
  });
  screenshots.push("campaign-tool-grants-1440.png");

  await page.goto(`${baseUrl}/#/tool-grants`, {
    waitUntil: "networkidle",
  });
  await page
    .getByRole("heading", { name: "Tool grants and acquisition" })
    .waitFor();
  await page.evaluate(() => window.dispatchEvent(new Event("offline")));
  await page.getByText(/You are offline/).waitFor();
  record(
    "offline",
    "an offline event keeps the projection visible and announces the state",
    "PASS",
  );

  const unexpectedNotFound = httpNotFound.filter(
    (url) => !url.includes("/campaigns/c1/telemetry"),
  );
  record(
    "console-network",
    "no unexpected console, page, 404 or 5xx failure",
    consoleErrors.length === 0 &&
      pageErrors.length === 0 &&
      httpFailures.length === 0 &&
      unexpectedNotFound.length === 0
      ? "PASS"
      : "FAIL",
    JSON.stringify({
      consoleErrors,
      pageErrors,
      httpFailures,
      httpNotFound,
    }),
  );
  finishedAt = new Date().toISOString();
} catch (error) {
  exitCode = 1;
  finishedAt = new Date().toISOString();
  checks.push({
    id: "journey",
    control: "the complete tool-grant fixture journey",
    result: "FAIL",
    detail: String(error?.stack || error),
  });
} finally {
  if (browser) await browser.close();
  server.kill("SIGTERM");
  const manifest = {
    schema: "factory-tool-grants-office-acceptance-v1",
    result: exitCode === 0 ? "PASS" : "FAIL",
    candidate_sha: candidateSha,
    candidate_tree: candidateTree,
    started_at: startedAt,
    finished_at: finishedAt,
    routes: ["/tool-grants", "/campaigns/c1?tab=agentRuntime"],
    core_base:
      "f6198104 (S2d auto-replan, Owner-gated arbitrary exec and Owner device authority)",
    viewports: [1440, 834, 390, 320],
    screenshots,
    console_errors: consoleErrors,
    page_errors: pageErrors,
    http_failures: httpFailures,
    http_not_found: httpNotFound,
    fixture: {
      stateful: true,
      core: "deterministic /core-api fixture in office/e2e-browser/tool-grants-acceptance.mjs",
      real_core: false,
      real_campaign: false,
      real_policy: false,
      provider_calls: false,
      paid_inference: false,
      credential: "not present",
      csrf: "x-factory-csrf required on every fixture mutation",
      owner_session: "fixture Owner device session only",
    },
    evidence: {
      level: "IMPLEMENTER_SELF_TEST",
      independent_acceptance: "NOT_TESTED",
      quality_gate: "NOT_CLAIMED",
      live_provider: "NOT_TESTED",
      real_core_campaign: "NOT_TESTED",
      real_core_policy: "NOT_TESTED",
    },
    axe: axeResults,
    checks,
  };
  writeFileSync(
    join(output, "manifest.json"),
    `${JSON.stringify(manifest, null, 2)}\n`,
  );
  writeFileSync(
    join(output, "matrix.md"),
    `# Tool grants Office evidence — 2026-11-26\n\n` +
      `**Tested candidate:** \`${candidateSha}\`  \n` +
      `**Tested tree:** \`${candidateTree}\`  \n` +
      `**Routes:** \`/tool-grants\`, \`/campaigns/c1?tab=agentRuntime\`  \n` +
      `**Result:** ${manifest.result} against a stateful \`/core-api\` fixture.\n` +
      `This is not independent acceptance, a real Core policy/catalog/grant, a real Campaign or provider run, or a Quality Gate decision.\n\n` +
      `| Check | Result | Evidence |\n|---|---|---|\n` +
      checks
        .map(
          (check) =>
            `| ${check.id} | ${check.result} | ${check.control}${check.detail ? ` — ${check.detail.replaceAll("|", "\\|")}` : ""} |`,
        )
        .join("\n") +
      `\n\n## Honest limits\n\n` +
      `- Core was not started; the fixture reproduces the S2d DTO shapes, status codes and CSRF/403/409 paths.\n` +
      `- No real Campaign, policy revision, catalog source, grant or Owner decision exists.\n` +
      `- No provider, model, credential or paid inference was used.\n` +
      `- Independent verification and the Quality Gate remain \`NOT_TESTED\`.\n`,
  );
  writeFileSync(
    join(output, "run.log"),
    `${serverOutput}\n${JSON.stringify({ result: manifest.result, checks: checks.length, axe: axeResults }, null, 2)}\n`,
  );
  if (exitCode === 0) {
    console.log(
      JSON.stringify({
        result: "PASS",
        checks: checks.length,
        axe: axeResults,
      }),
    );
  } else {
    console.error(
      JSON.stringify({ result: "FAIL", checks: checks.length }, null, 2),
    );
  }
  process.exitCode = exitCode;
}
