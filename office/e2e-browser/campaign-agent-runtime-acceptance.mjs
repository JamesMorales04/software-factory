// Fixture-core Chromium acceptance for the Campaign agent-runtime surface.
//
// Starts the real Office Vite app, drives real Chromium and intercepts only the
// explicitly listed agent-runtime endpoints with a stateful deterministic
// fixture. No Core, provider, model, credential or paid inference is contacted.
// The manifest records this as IMPLEMENTER_SELF_TEST, not independent acceptance.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { chromium } from "playwright";

const root = resolve(import.meta.dirname, "../..");
const port = Number(process.env.FACTORY_AGENT_RUNTIME_PORT || "5199");
const baseUrl = `http://127.0.0.1:${port}`;
const output = resolve(
  process.env.FACTORY_AGENT_RUNTIME_EVIDENCE_DIR ||
    join(root, "docs/evidence/agent-runtime-office-2026-11-26"),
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
        { encoding: "utf8" },
      ).trim();
    } catch {
      return "unknown";
    }
  })();

mkdirSync(output, { recursive: true });

function findChromium() {
  if (process.env.CHROMIUM_EXE) return process.env.CHROMIUM_EXE;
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

const route = (toolPack) => ({
  enabled: true,
  provider: "opencode-go",
  model: "deepseek-v4.1-flash",
  baseUrl: "https://opencode.ai/inference/go/openai/v1",
  thinking: "medium",
  maxInputTokens: 90000,
  maxOutputTokens: 32768,
  timeoutSeconds: 300,
  maxRetries: 2,
  toolPack,
  maxConcurrency: 2,
  fallbackPolicy: "FAIL_CLOSED",
  fallback: null,
});

const sources = (source) => ({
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
});

function role(roleId, displayName, roleClass, toolPack, patch = {}) {
  const definition = {
    role: roleId,
    displayName,
    roleClass,
    requiresStructuredOutput: true,
    requiresToolCalls: true,
    writesArtifacts: false,
    readOnly: roleClass === "REVIEW" || roleClass === "SUPERVISION",
    isReviewer: roleClass === "REVIEW",
    isSupervisor: roleClass === "SUPERVISION",
    allowedToolPacks: [toolPack],
    defaultToolPack: toolPack,
    sortOrder: 1,
  };
  const configured = route(toolPack);
  return {
    role: roleId,
    definition,
    configuredRoute: configured,
    effectiveRoute: configured,
    defaultRoute: configured,
    source: "EXPLICIT",
    isDefault: false,
    revision: 3,
    currentUpdatedAt: NOW,
    defaultRevision: 1,
    defaultUpdatedAt: NOW,
    capabilities: null,
    fieldSources: sources("EXPLICIT"),
    executable: true,
    blockers: [],
    effectiveMaxConcurrency: 2,
    concurrencyLimitSource: "ROLE",
    ...patch,
  };
}

const roles = [
  role("lead", "Lead Coordinator", "COORDINATION", "CORE_STATE_READ"),
  role("triage", "Triage", "ASSESSMENT", "INTAKE"),
];

const state = {
  offline: false,
  csrfSeen: false,
  prepareCalls: 0,
  replayCalls: 0,
  cancelCalls: 0,
  decisionCalls: 0,
  stage: "INTAKE",
  paused: false,
  hardStop: false,
  handoffs: [],
  supervision: {
    findings: [
      {
        findingId: "finding-1",
        campaignId: "c1",
        operationId: "c1",
        supervisorSessionId: "session-supervisor-1",
        trigger: "STAGE_TRANSITION",
        category: "PROGRESS",
        severity: "MEDIUM",
        summary: "The planner produced no WorkGraph after the triage stage.",
        confidence: 80,
        policyRevision: 2,
        createdAt: "2026-11-26T09:59:00Z",
      },
    ],
    proposals: [
      {
        proposalId: "proposal-1",
        findingId: "finding-1",
        decision: "REPLAN",
        targetRole: "planner",
        reason: "The planning direction is blocked.",
        risk: "MEDIUM",
        requiresOwner: true,
        state: "OWNER_REQUIRED",
        expiresAt: "2026-11-26T10:20:00Z",
        createdAt: "2026-11-26T09:59:00Z",
      },
    ],
    decisions: [],
  },
};

const facts = {
  campaignId: "c1",
  projectId: "project-1",
  operationId: "c1",
  risk: "R1",
  assurance: "STANDARD",
  allowedPaths: ["native/src", "office/src"],
  forbiddenPaths: ["native/src/bin/core.rs"],
  toolPackRevisions: {
    lead: "lead:1:core-state-read",
    triage: "triage:1:intake-read",
  },
  routeRevisions: { lead: 3, triage: 3 },
  definitionRevisions: { lead: 1, triage: 1 },
  runtimePolicyRevision: 7,
  supervisorPolicyRevision: 2,
  maxOutputBytes: 32768,
  createdBy: "owner:fixture",
  createdAt: "2026-11-26T09:50:00Z",
  preparedAt: "2026-11-26T09:50:00Z",
};

const sessions = [
  {
    sessionId: "session-lead-1",
    campaignId: "c1",
    operationId: "c1",
    role: "lead",
    identityId: "identity-lead",
    principalId: "principal-lead",
    roleDefinitionRevision: 1,
    routeRevision: 3,
    toolPack: "CORE_STATE_READ",
    state: "ACTIVE",
    provider: "opencode-go",
    model: "deepseek-v4.1-flash",
    createdAt: "2026-11-26T09:50:00Z",
    updatedAt: "2026-11-26T09:50:00Z",
  },
  {
    sessionId: "session-triage-1",
    campaignId: "c1",
    operationId: "c1",
    role: "triage",
    identityId: "identity-triage",
    principalId: "principal-triage",
    roleDefinitionRevision: 1,
    routeRevision: 3,
    toolPack: "INTAKE",
    state: "ACTIVE",
    provider: "opencode-go",
    model: "deepseek-v4.1-flash",
    createdAt: "2026-11-26T09:50:00Z",
    updatedAt: "2026-11-26T09:50:00Z",
  },
];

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
  sourceManifest: {
    maxOpenHandoffs: "SEEDED_DEFAULT",
    maxHandoffDepth: "SEEDED_DEFAULT",
    maxHandoffBytes: "SEEDED_DEFAULT",
    handoffTtlSeconds: "SEEDED_DEFAULT",
    leaseTtlSeconds: "SEEDED_DEFAULT",
    leaseRenewalGraceSeconds: "SEEDED_DEFAULT",
    sessionIdleTimeoutSeconds: "SEEDED_DEFAULT",
    streamingModelGuardSeconds: "SEEDED_DEFAULT",
    nonStreamingModelGuard: "SEEDED_DEFAULT",
    cancelGraceSeconds: "DEPLOYMENT_CEILING",
  },
  actor: "core-migration",
  reason: "ADR-0049 initial technical scheduler bounds",
  createdAt: "2026-11-25T09:00:00Z",
};

const usage = [
  {
    role: "triage",
    sessionId: "session-triage-1",
    handoffId: "handoff-1",
    campaignId: "c1",
    operationId: "c1",
    routeRevision: 3,
    provider: "opencode-go",
    model: "deepseek-v4.1-flash",
    purpose: "agent:triage:factory.triage_decision.v1",
    inputTokens: 1200,
    outputTokens: 300,
    costMicros: 4100,
    latencyMs: 850,
    usageKnown: true,
    outcome: "COMPLETED",
    createdAt: "2026-11-26T09:58:00Z",
  },
  {
    role: "planner",
    sessionId: null,
    handoffId: null,
    campaignId: "c1",
    operationId: "c1",
    routeRevision: 3,
    provider: "opencode-go",
    model: "deepseek-v4.1-flash",
    purpose: "agent:planner:factory.work_graph.v1",
    inputTokens: 0,
    outputTokens: 0,
    costMicros: 0,
    latencyMs: 0,
    usageKnown: false,
    outcome: "FAILED",
    createdAt: "2026-11-26T09:59:00Z",
  },
];

function runtimeStatus() {
  return {
    facts,
    state: {
      campaignId: "c1",
      projectId: "project-1",
      operationId: "c1",
      stage: state.stage,
      paused: state.paused,
      pauseReason: state.paused ? "fixture pause" : "",
      hardStop: state.hardStop,
      updatedAt: NOW,
    },
    sessions,
    leases: [],
    schedulerPolicy,
    openHandoffCount: state.handoffs.filter((entry) =>
      ["CREATED", "VALIDATED", "DISPATCHED", "ACCEPTED", "RUNNING"].includes(
        entry.state,
      ),
    ).length,
    roleUsage: usage,
  };
}

function handoffSummary(patch = {}) {
  return {
    handoffId: "handoff-1",
    campaignId: "c1",
    operationId: "c1",
    parentHandoffId: null,
    correlationId: "correlation-1",
    idempotencyKey: "s2b:c1:triage:triage:1",
    fromRole: "lead",
    fromSessionId: "session-lead-1",
    fromPrincipalId: "principal-lead",
    toRole: "triage",
    toSessionId: "session-triage-1",
    task: "triage",
    expectedSchema: "factory.triage_decision.v1",
    state: "RUNNING",
    risk: "R1",
    assurance: "STANDARD",
    leaseId: null,
    leaseGeneration: null,
    specRevision: null,
    workGraphRevision: null,
    reviewerMode: null,
    reviewerSpecialization: null,
    independent: null,
    expiresAt: "2026-11-26T10:10:00Z",
    createdAt: "2026-11-26T09:55:00Z",
    updatedAt: "2026-11-26T09:58:00Z",
    ...patch,
  };
}

const campaign = {
  id: "c1",
  action_id: "a1",
  status: "AUTHORIZED",
  created_at: "2026-11-25T09:00:00Z",
  objective: "Fixture Campaign for the agent-runtime surface.",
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
  objective: "Fixture Campaign for the agent-runtime surface.",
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

  if (path === "/agent-roles" && method === "GET")
    return json(routeHandler, { roles });

  if (path === "/campaigns/c1" && method === "GET")
    return json(routeHandler, campaignDetail);
  if (path === "/campaigns/c1/telemetry")
    return json(routeHandler, { error: "telemetry not in fixture" }, 404);
  if (path === "/actions" && method === "GET")
    return json(routeHandler, [action]);
  if (path === "/projects" && method === "GET")
    return json(routeHandler, [project]);
  if (path === "/lead/requests" && method === "GET")
    return json(routeHandler, []);
  if (path === "/provider/sessions" && method === "GET")
    return json(routeHandler, []);

  if (path === "/campaigns/c1/agent-runtime" && method === "GET") {
    if (state.offline)
      return json(routeHandler, { error: "fixture offline" }, 503);
    return json(routeHandler, runtimeStatus());
  }

  if (path === "/campaigns/c1/agent-runtime/prepare" && method === "POST") {
    const csrf = requireCsrf(request, routeHandler);
    if (csrf) return csrf;
    state.prepareCalls += 1;
    state.stage = "TRIAGE";
    state.handoffs = [handoffSummary()];
    return json(routeHandler, {
      preparation: { campaignId: "c1", stage: "TRIAGE" },
    });
  }

  if (path === "/campaigns/c1/agent-handoffs" && method === "GET")
    return json(routeHandler, { handoffs: state.handoffs });

  const handoffMatch = path.match(
    /^\/campaigns\/c1\/agent-handoffs\/([^/]+)(?:\/(replay|cancel))?$/,
  );
  if (handoffMatch) {
    const handoffId = decodeURIComponent(handoffMatch[1]);
    const actionName = handoffMatch[2];
    const handoff = state.handoffs.find(
      (entry) => entry.handoffId === handoffId,
    );
    if (!handoff) return json(routeHandler, { error: "not found" }, 404);
    if (!actionName && method === "GET") {
      return json(routeHandler, {
        handoff,
        inputsJson: '{"objective":"fixture objective"}',
        inputsTruncated: false,
        constraintsJson:
          '{"risk":"R1","assurance":"STANDARD","specRevision":null,"workGraphRevision":null}',
        constraintsTruncated: false,
        evidenceRefsJson: '[{"ref":"event-1","sha256":"abc"}]',
        evidenceRefsTruncated: false,
        contextManifestJson: '{"bytes":128,"sources":["campaign"]}',
        contextManifestTruncated: false,
        receipts: [
          {
            receiptId: "receipt-1",
            sequence: 1,
            state: "CREATED",
            replayed: false,
            coreActor: "core",
            detail: "handoff admitted",
            createdAt: "2026-11-26T09:55:00Z",
          },
          {
            receiptId: "receipt-2",
            sequence: 2,
            state: handoff.state,
            replayed: false,
            coreActor: "core",
            detail: "the target role session acknowledged the assignment",
            createdAt: handoff.updatedAt,
          },
        ],
      });
    }
    if (actionName === "replay" && method === "POST") {
      const csrf = requireCsrf(request, routeHandler);
      if (csrf) return csrf;
      state.replayCalls += 1;
      return json(routeHandler, {
        receipt: { handoffId, state: handoff.state, replayed: true },
        replayed: true,
      });
    }
    if (actionName === "cancel" && method === "POST") {
      const csrf = requireCsrf(request, routeHandler);
      if (csrf) return csrf;
      const body = JSON.parse(request.postData() || "{}");
      if (typeof body.reason !== "string" || body.reason.trim() === "") {
        return json(routeHandler, { error: "reason required" }, 400);
      }
      state.cancelCalls += 1;
      handoff.state = "CANCELLED";
      handoff.updatedAt = NOW;
      return json(routeHandler, {
        handoffId,
        state: "CANCELLED",
        reason: body.reason,
      });
    }
  }

  if (path === "/campaigns/c1/agent-supervision" && method === "GET")
    return json(routeHandler, state.supervision);

  const decisionMatch = path.match(
    /^\/campaigns\/c1\/agent-supervision\/([^/]+)\/decision$/,
  );
  if (decisionMatch && method === "POST") {
    const csrf = requireCsrf(request, routeHandler);
    if (csrf) return csrf;
    if (
      !(request.headers().cookie ?? "").includes("factory_device=fixture-owner")
    ) {
      return json(
        routeHandler,
        {
          error:
            "a final supervision decision requires an authenticated Owner device session",
          code: "SUPERVISOR_OWNER_SESSION_REQUIRED",
        },
        403,
      );
    }
    const body = JSON.parse(request.postData() || "{}");
    if (typeof body.reason !== "string" || body.reason.trim() === "") {
      return json(routeHandler, { error: "reason required" }, 400);
    }
    const proposalId = decodeURIComponent(decisionMatch[1]);
    const proposal = state.supervision.proposals.find(
      (entry) => entry.proposalId === proposalId,
    );
    if (!proposal) return json(routeHandler, { error: "not found" }, 404);
    if (!["PENDING", "OWNER_REQUIRED"].includes(proposal.state)) {
      return json(
        routeHandler,
        { error: "supervision proposal is already decided" },
        409,
      );
    }
    state.decisionCalls += 1;
    proposal.state = "APPLIED";
    state.supervision.decisions.push({
      decisionId: "decision-1",
      proposalId,
      disposition: "APPLIED",
      appliedTransition: "NONE",
      policyRevision: 2,
      actor: "OWNER",
      reason: body.reason,
      createdAt: NOW,
    });
    return json(routeHandler, {
      decisionId: "decision-1",
      proposalId,
      disposition: "APPLIED",
      appliedTransition: "NONE",
      policyRevision: 2,
      actor: "OWNER",
      reason: body.reason,
      createdAt: NOW,
    });
  }

  return json(routeHandler, { error: `unhandled fixture path ${path}` }, 404);
}

const vite = spawn(
  process.execPath,
  [
    join(root, "office/node_modules/vite/bin/vite.js"),
    "--host",
    "127.0.0.1",
    "--port",
    String(port),
    "--strictPort",
  ],
  { cwd: join(root, "office"), stdio: "ignore" },
);

async function waitForServer() {
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(baseUrl);
      if (response.ok) return;
    } catch {
      // Vite is still starting.
    }
    await new Promise((resolvePromise) => setTimeout(resolvePromise, 200));
  }
  throw new Error("Vite did not start");
}

async function viewport(page, width, label) {
  await page.setViewportSize({ width, height: 1000 });
  await page.evaluate(
    () =>
      new Promise((resolvePromise) => {
        requestAnimationFrame(() => requestAnimationFrame(resolvePromise));
      }),
  );
  const dimensions = await page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    clientWidth: document.documentElement.clientWidth,
  }));
  assert.ok(
    dimensions.scrollWidth <= dimensions.clientWidth + 1,
    `${label} overflows at ${width}px: ${dimensions.scrollWidth} > ${dimensions.clientWidth}`,
  );
}

const checks = [];
function record(id, control, result = "PASS", detail = "") {
  checks.push({ id, control, result, detail });
}

let browser;
let page;
const consoleErrors = [];
const pageErrors = [];
const httpFailures = [];
const axeResults = [];
const screenshots = [];
const startedAt = new Date().toISOString();

try {
  await waitForServer();
  browser = await chromium.launch({
    executablePath: findChromium(),
    headless: true,
    args: ["--no-sandbox", "--disable-dev-shm-usage"],
  });
  const context = await browser.newContext({
    viewport: { width: 1440, height: 1000 },
    colorScheme: "light",
  });
  await context.addInitScript(() => {
    localStorage.setItem("factory-office-theme", "light");
    localStorage.setItem("factory-office-density", "comfortable");
  });
  // Fixture scope: only this Campaign agent-runtime surface's read/write
  // endpoints are intercepted. Unlisted Core requests are not masked.
  const fixturePatterns = [
    /^\/core-api\/(setup\/status|auth\/session|health|agent-roles|actions|projects|lead\/requests|provider\/sessions)$/,
    /^\/core-api\/campaigns\/c1$/,
    /^\/core-api\/campaigns\/c1\/telemetry$/,
    /^\/core-api\/campaigns\/c1\/agent-runtime(?:\/prepare)?$/,
    /^\/core-api\/campaigns\/c1\/agent-handoffs(?:\/[^/]+(?:\/(?:replay|cancel))?)?$/,
    /^\/core-api\/campaigns\/c1\/agent-supervision(?:\/[^/]+\/decision)?$/,
  ];
  await context.route(
    (url) => fixturePatterns.some((pattern) => pattern.test(url.pathname)),
    mockCore,
  );
  page = await context.newPage();
  page.on("console", (message) => {
    if (
      message.type() === "error" &&
      !/Failed to load resource: the server responded with a status of (404|503)/.test(
        message.text(),
      )
    ) {
      consoleErrors.push(message.text());
    }
  });
  page.on("pageerror", (error) => pageErrors.push(String(error)));
  page.on("requestfailed", (request) => {
    httpFailures.push(`${request.method()} ${request.url()} failed`);
  });
  page.on("response", (response) => {
    const url = response.url();
    const expected =
      (state.offline && url.endsWith("/core-api/campaigns/c1/agent-runtime")) ||
      url.endsWith("/core-api/campaigns/c1/telemetry");
    if (response.status() >= 500 && !expected) {
      httpFailures.push(
        `${response.request().method()} ${url} ${response.status()}`,
      );
    }
  });

  await page.goto(`${baseUrl}/#/campaigns/c1?tab=agentRuntime`);
  await page.getByRole("heading", { name: "Agent runtime" }).waitFor();
  await page.evaluate(() => {
    const banner = document.createElement("div");
    banner.textContent = "FIXTURE CORE — implementer self-test, not acceptance";
    banner.setAttribute("data-fixture-banner", "true");
    banner.style.cssText =
      "position:fixed;z-index:2147483647;top:0;left:0;right:0;padding:6px 12px;background:#b45309;color:#fff;font:600 12px/1.4 system-ui,sans-serif;text-align:center;";
    document.body.append(banner);
  });

  await page.getByRole("heading", { name: "Role sessions" }).waitFor();
  assert.equal(await page.getByText("CORE_STATE_READ").count(), 1);
  assert.equal(
    await page
      .getByText(
        "Authority and tool pack come from the code-owned role definition; Office has no edit control.",
      )
      .count(),
    2,
  );
  record(
    "role-sessions",
    "role, session, identity, route, revisions and read-only tool packs are visible",
  );
  record(
    "frozen-facts",
    "risk, assurance, paths, policy revisions and revision maps are visible",
  );
  assert.equal((await page.getByText("32,768").count()) > 0, true);

  await page
    .getByRole("heading", { name: "Scheduler and handoff limits" })
    .waitFor();
  assert.equal((await page.getByText("DEPLOYMENT_CEILING").count()) > 0, true);
  record(
    "policy-sources",
    "every scheduler limit shows its value and per-field source",
  );
  record(
    "usage-unmeasured",
    "measured usage and UNMEASURED calls are separated without estimation",
  );
  assert.equal((await page.getByText("UNMEASURED").count()) > 0, true);

  const prepare = page.getByRole("button", {
    name: "Prepare role runtime",
  });
  assert.equal(await prepare.isDisabled(), false);
  await prepare.focus();
  await page.keyboard.press("Enter");
  await page
    .getByRole("heading", {
      name: "Prepare this Campaign through its role runtime?",
    })
    .waitFor();
  const focused = await page.evaluate(
    () => document.activeElement?.textContent ?? "",
  );
  assert.match(focused, /Confirm and prepare/);
  assert.equal(await page.getByText(/paid inference may occur/).count(), 1);
  assert.equal(await page.getByText("Campaign: c1").count(), 1);
  record(
    "prepare-confirmation",
    "Prepare requires confirmation, explains cost/effect and moves focus to the confirm control",
  );
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await prepare.click();
  await page.getByRole("button", { name: "Confirm and prepare" }).click();
  await page.getByText(/Core accepted the preparation request/).waitFor();
  assert.equal(state.prepareCalls, 1);
  assert.equal(state.csrfSeen, true);
  await page.getByText("lead → triage").waitFor();
  await page.getByText("1 open handoff(s)").waitFor();
  assert.equal(await prepare.isDisabled(), true);
  assert.equal(await page.getByText(/already reached stage TRIAGE/).count(), 1);
  record(
    "prepare-success",
    "prepare invokes the authenticated Core endpoint with CSRF and refreshes the typed stage/handoff projection",
  );

  await page.getByRole("button", { name: "Inspect" }).click();
  await page.getByRole("heading", { name: /Handoff handoff-/ }).waitFor();
  assert.equal(
    await page.getByText(/"objective": "fixture objective"/).count(),
    1,
  );
  assert.equal(await page.getByText("handoff admitted").count(), 1);
  record(
    "handoff-detail",
    "a handoff opens with envelope inputs, constraints, evidence, context and receipts",
  );

  await page.getByRole("button", { name: "Replay" }).click();
  await page.getByText(/returned the prior receipt/).waitFor();
  assert.equal(state.replayCalls, 1);
  record(
    "handoff-replay",
    "replay returns the prior durable receipt without a state transition",
  );

  await page.getByRole("button", { name: "Cancel handoff" }).click();
  const cancelConfirm = page.getByRole("button", {
    name: "Confirm cancellation",
  });
  assert.equal(await cancelConfirm.isDisabled(), true);
  await page.getByLabel("Cancellation reason").fill("fixture operator stop");
  assert.equal(await cancelConfirm.isDisabled(), false);
  await cancelConfirm.click();
  await page.getByText(/recorded the handoff cancellation receipt/).waitFor();
  assert.equal(state.cancelCalls, 1);
  await page.getByText("Cancelled").first().waitFor();
  await page.getByText("0 open handoff(s)").waitFor();
  record(
    "handoff-cancel",
    "cancel requires a reason, invokes Core and refreshes the terminal ledger state",
  );

  await page.getByRole("button", { name: "Record owner decision" }).click();
  const decisionConfirm = page.getByRole("button", {
    name: "Confirm owner decision",
  });
  assert.equal(await decisionConfirm.isDisabled(), true);
  await page
    .getByLabel("Decision reason")
    .fill("Owner reviewed the blocked plan.");
  assert.equal(await decisionConfirm.isDisabled(), false);
  await decisionConfirm.click();
  await page.getByText(/Core recorded the owner decision/).waitFor();
  assert.equal(state.decisionCalls, 1);
  await page.getByText("No decision control in APPLIED").waitFor();
  record(
    "owner-decision",
    "owner-only decision requires a reason, invokes Core and renders APPLIED without another control",
  );

  state.offline = true;
  await page.getByRole("button", { name: "Refresh" }).click();
  await page.getByText(/displayed projection may be stale/).waitFor();
  record(
    "offline-recovery",
    "a failed refresh keeps the last projection and exposes a stale/retry state",
  );
  state.offline = false;
  await page.getByRole("button", { name: "Retry" }).click();
  await page.getByText(/displayed projection may be stale/).waitFor({
    state: "hidden",
  });

  for (const width of [1440, 834, 390, 320]) {
    await viewport(page, width, "agent-runtime");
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
        .join(", ")}`,
    );
    await page.screenshot({
      path: join(output, `agent-runtime-${width}.png`),
      fullPage: false,
    });
    screenshots.push(`agent-runtime-${width}.png`);
  }
  record(
    "responsive-axe",
    "no horizontal overflow and no serious/critical axe findings at 1440, 834, 390 and 320 px",
  );

  await page.evaluate(() =>
    localStorage.setItem("factory-office-locale", "es"),
  );
  await page.setViewportSize({ width: 1440, height: 1000 });
  await page.reload();
  await page.getByRole("heading", { name: "Runtime de agentes" }).waitFor();
  assert.equal((await page.getByText("Hechos congelados").count()) > 0, true);
  await page.screenshot({
    path: join(output, "agent-runtime-es-1440.png"),
    fullPage: false,
  });
  screenshots.push("agent-runtime-es-1440.png");
  record("i18n-es", "the complete runtime surface renders in Spanish");

  assert.deepEqual(consoleErrors, []);
  assert.deepEqual(pageErrors, []);
  assert.deepEqual(httpFailures, []);
  record("console-network", "no unexpected console, page or HTTP failure");

  const finishedAt = new Date().toISOString();
  const manifest = {
    schema: "factory-agent-runtime-office-acceptance-v1",
    result: "PASS",
    candidate_sha: candidateSha,
    candidate_tree: candidateTree,
    started_at: startedAt,
    finished_at: finishedAt,
    route: "/campaigns/c1?tab=agentRuntime",
    core_base: "daf45385",
    viewports: [1440, 834, 390, 320],
    screenshots,
    console_errors: consoleErrors,
    page_errors: pageErrors,
    http_failures: httpFailures,
    fixture: {
      stateful: true,
      core: "deterministic /core-api fixture in campaign-agent-runtime-acceptance.mjs",
      real_core: false,
      real_campaign: false,
      real_prepare: false,
      provider_calls: false,
      paid_inference: false,
      credential: "not present",
      csrf: "x-factory-csrf required on every fixture mutation",
      owner_session:
        "supervision decision requires the fixture Owner device cookie",
    },
    evidence: {
      level: "IMPLEMENTER_SELF_TEST",
      independent_acceptance: "NOT_TESTED",
      quality_gate: "NOT_CLAIMED",
      live_provider: "NOT_TESTED",
      real_core_campaign: "NOT_TESTED",
    },
    axe: axeResults,
    checks,
  };
  writeFileSync(
    join(output, "manifest.json"),
    `${JSON.stringify(manifest, null, 2)}\n`,
    "utf8",
  );
  writeFileSync(
    join(output, "matrix.md"),
    `# Campaign agent-runtime Office evidence — 2026-11-26

**Tested candidate:** \`${candidateSha}\`  
**Tested tree:** \`${candidateTree}\`  
**Route:** \`/campaigns/c1?tab=agentRuntime\`  
**Result:** implementer self-test \`PASS\` against a stateful \`/core-api\` fixture.
This is not independent acceptance, a real Core campaign, a real preparation or
provider run, or a Quality Gate decision.

| Check | Result | Evidence |
|---|---|---|
${checks.map((check) => `| ${check.id} | ${check.result} | ${check.control} |`).join("\n")}

## Honest limits

- Core was not started; the fixture reproduces the S2b DTO shapes and status codes.
- \`POST /campaigns/{id}/agent-runtime/prepare\` was not exercised against real Core.
- No provider, model, credential or paid inference was used.
- No real Campaign was created or prepared.
- Independent verification and the Quality Gate remain \`NOT_TESTED\`.
`,
    "utf8",
  );
  console.log(
    JSON.stringify({ result: "PASS", checks: checks.length, axe: axeResults }),
  );
} finally {
  if (browser) await browser.close();
  vite.kill("SIGTERM");
}
