// Fixture-core Chromium acceptance for the Factory Office agent-role settings.
//
// This journey starts the real Office Vite app and drives Chromium through the
// complete Agents settings surface. Explicitly listed read/write endpoints are
// answered from a stateful deterministic fixture in this file; unlisted Core
// requests are not intercepted. No real Core, provider, model or credential is
// contacted and no paid inference runs. The manifest marks the evidence as
// fixture-only and not independent acceptance.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { chromium } from "playwright";

const root = resolve(import.meta.dirname, "../..");
const port = Number(process.env.FACTORY_AGENT_ROLES_PORT || "5198");
const baseUrl = `http://127.0.0.1:${port}`;
const output = resolve(
  process.env.FACTORY_AGENT_ROLES_EVIDENCE_DIR ||
    join(root, "docs/evidence/agent-roles-office-2026-11-26"),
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

async function nextLayoutFrame(targetPage) {
  await targetPage.evaluate(
    () =>
      new Promise((resolvePromise) => {
        requestAnimationFrame(() => requestAnimationFrame(resolvePromise));
      }),
  );
}

async function waitForRefreshIdle(targetPage) {
  await targetPage.waitForFunction(() => {
    const button = Array.from(document.querySelectorAll("button")).find(
      (candidate) => candidate.textContent?.trim() === "Refresh",
    );
    return (
      Boolean(button) &&
      !button.disabled &&
      !document.body.textContent?.includes("Refreshing agent configuration")
    );
  });
}
const workspace = (patch = {}) => ({
  enabled: true,
  provider: "opencode-go",
  model: "deepseek-v4.1-flash",
  baseUrl: "https://opencode.ai/inference/go/openai/v1",
  thinking: "medium",
  maxInputTokens: 90000,
  maxOutputTokens: 32768,
  timeoutSeconds: 300,
  maxRetries: 2,
  maxConcurrency: 2,
  fallbackPolicy: "FAIL_CLOSED",
  fallback: null,
  ...patch,
});
const seeded = (toolPack) =>
  workspace({
    enabled: false,
    provider: "",
    model: "",
    baseUrl: "",
    thinking: "default",
    toolPack,
    maxConcurrency: 1,
  });

const sourceFields = (source, patch = {}) => ({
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

function capability(provider, model, patch = {}) {
  return {
    provider,
    model,
    declaredSupportsStructuredOutput: true,
    declaredSupportsToolCalls: true,
    declaredMaxContextTokens: 128000,
    declaredMaxOutputTokens: 32768,
    declarationSource: "fixture-provider-catalog",
    verifiedSupportsStructuredOutput: true,
    verifiedSupportsToolCalls: true,
    verifiedAt: "2026-11-26T09:00:00Z",
    verificationSource: "PROVIDER_PROBE",
    evidenceRef: "capability-probe:fixture-probe-1",
    verificationState: "VERIFIED",
    lastProbeId: "fixture-probe-1",
    lastProbeAt: "2026-11-26T09:00:00Z",
    updatedAt: NOW,
    ...patch,
  };
}

const state = {
  roles: {},
  runtime: {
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
  },
  supervisor: null,
  capabilities: [
    capability("opencode-go", "deepseek-v4.1-flash"),
    capability("codex", "gpt-6-luna", {
      declaredSupportsToolCalls: true,
      verifiedSupportsToolCalls: false,
      verificationState: "UNVERIFIED",
      verifiedSupportsStructuredOutput: false,
      verifiedAt: "",
      verificationSource: "",
      evidenceRef: "",
      lastProbeId: null,
      lastProbeAt: null,
    }),
    capability("fixture-unavailable", "fixture-model", {
      verificationState: "FAILED",
      verifiedSupportsStructuredOutput: false,
      verifiedSupportsToolCalls: false,
      evidenceRef: "capability-probe:fixture-probe-failed",
      lastProbeId: "fixture-probe-failed",
      lastProbeAt: "2026-11-26T09:30:00Z",
      verifiedAt: "2026-11-26T09:30:00Z",
    }),
  ],
  failNextRoleSave: null,
  offline: false,
  delayRolesListMs: 0,
  rolesListRequests: 0,
  csrfHeader: null,
  lastRoleSaveBody: null,
};

function definition(role, displayName, roleClass, sortOrder, pack) {
  return {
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
  };
}

function addRole(role, displayName, roleClass, pack, configured, options = {}) {
  state.roles[role] = {
    role,
    definition: definition(
      role,
      displayName,
      roleClass,
      options.sortOrder ?? Object.keys(state.roles).length + 1,
      pack,
    ),
    configuredRoute: configured,
    effectiveRoute: configured,
    defaultRoute: seeded(pack),
    source: options.source ?? "EXPLICIT",
    isDefault: options.isDefault ?? false,
    revision: options.revision ?? 3,
    currentUpdatedAt: NOW,
    defaultRevision: 1,
    defaultUpdatedAt: "2026-11-25T09:00:00Z",
    capabilities: null,
    fieldSources: sourceFields(options.source ?? "EXPLICIT"),
    executable: false,
    blockers: [],
    effectiveMaxConcurrency: configured.maxConcurrency,
    concurrencyLimitSource: "ROLE",
  };
}

addRole(
  "lead",
  "Lead Coordinator",
  "COORDINATION",
  "SUPERVISION",
  workspace({ toolPack: "SUPERVISION", thinking: "low" }),
  { sortOrder: 1 },
);
addRole("triage", "Triage", "ASSESSMENT", "INTAKE", seeded("INTAKE"), {
  source: "SEEDED_DEFAULT",
  isDefault: true,
  revision: 1,
  sortOrder: 2,
});
addRole(
  "planner",
  "Planner",
  "PLANNING",
  "PLANNING",
  workspace({
    toolPack: "PLANNING",
    model: "deepseek-v4-pro",
    thinking: "high",
  }),
  { sortOrder: 3 },
);
addRole(
  "spec_manager",
  "Spec Manager",
  "SPECIFICATION",
  "SPEC",
  seeded("SPEC"),
  {
    source: "SEEDED_DEFAULT",
    isDefault: true,
    revision: 1,
    sortOrder: 4,
  },
);
addRole(
  "explorer",
  "Explorer",
  "DISCOVERY",
  "DISCOVERY",
  workspace({
    toolPack: "DISCOVERY",
    provider: "fixture-unavailable",
    model: "fixture-model",
  }),
  { sortOrder: 5 },
);
addRole(
  "librarian",
  "Librarian",
  "DISCOVERY",
  "DISCOVERY",
  seeded("DISCOVERY"),
  {
    source: "SEEDED_DEFAULT",
    isDefault: true,
    revision: 1,
    sortOrder: 6,
  },
);
addRole(
  "implementer",
  "Implementer",
  "IMPLEMENTATION",
  "IMPLEMENTATION",
  workspace({ toolPack: "IMPLEMENTATION", maxConcurrency: 2 }),
  { sortOrder: 7 },
);
addRole(
  "repairer",
  "Repairer",
  "REPAIR",
  "IMPLEMENTATION",
  workspace({ toolPack: "IMPLEMENTATION", maxConcurrency: 2 }),
  { sortOrder: 8 },
);
addRole(
  "reviewer",
  "Reviewer",
  "REVIEW",
  "REVIEW",
  workspace({ toolPack: "REVIEW", maxConcurrency: 8 }),
  { sortOrder: 9 },
);
addRole(
  "operation_manager",
  "Operation Manager",
  "SUPERVISION",
  "SUPERVISION",
  seeded("SUPERVISION"),
  {
    source: "SEEDED_DEFAULT",
    isDefault: true,
    revision: 1,
    sortOrder: 10,
  },
);
state.roles.reviewer.reviewerSpecializationOverrides = [
  {
    specialization: "security",
    provider: "codex",
    model: "gpt-6-luna",
    thinking: "high",
    revision: 1,
    source: "EXPLICIT",
    updatedAt: NOW,
  },
];

state.supervisor = {
  effectivePolicy: {
    triggers: {
      stageTransition: true,
      failedAttemptsThreshold: 3,
      repairThreshold: 2,
      noProgressPercent: 80,
      reviewerBlocked: true,
    },
    maxInterventionsPerCampaign: 3,
    interventionMode: "PROPOSAL_ONLY",
    cooldownSeconds: 300,
    escalateToOwner: true,
  },
  defaultPolicy: {
    triggers: {
      stageTransition: true,
      failedAttemptsThreshold: 3,
      repairThreshold: 2,
      noProgressPercent: 80,
      reviewerBlocked: true,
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
  route: state.roles.operation_manager,
};

function capabilityFor(provider, model) {
  return (
    state.capabilities.find(
      (entry) => entry.provider === provider && entry.model === model,
    ) ?? null
  );
}

function recompute(role) {
  const configured = role.configuredRoute;
  const capability = capabilityFor(configured.provider, configured.model);
  role.capabilities = capability;
  const effective = { ...configured };
  let source = "ROLE";
  if (["implementer", "repairer"].includes(role.role)) {
    effective.maxConcurrency = Math.min(
      configured.maxConcurrency,
      state.runtime.effectivePolicy.maxImplementerConcurrency,
    );
    source = "IMPLEMENTER_POLICY";
  } else if (role.definition.isReviewer) {
    effective.maxConcurrency = Math.min(
      configured.maxConcurrency,
      state.runtime.effectivePolicy.maxReviewerConcurrency,
    );
    source = "REVIEWER_POLICY";
  }
  role.effectiveRoute = effective;
  role.effectiveMaxConcurrency = effective.maxConcurrency;
  role.concurrencyLimitSource = source;
  role.fieldSources = sourceFields(role.source, {
    ...(source === "ROLE" ? {} : { maxConcurrency: "POLICY_CEILING" }),
  });
  const blockers = [];
  if (!configured.enabled) {
    blockers.push({
      code: "ROLE_DISABLED",
      field: "enabled",
      message: "the role route is disabled",
    });
  }
  if (
    configured.enabled &&
    capability &&
    capability.verificationState !== "VERIFIED"
  ) {
    blockers.push({
      code:
        capability.verificationState === "FAILED"
          ? "ROLE_CAPABILITY_FAILED"
          : "ROLE_CAPABILITY_UNVERIFIED",
      field: "model",
      message: "the model capability is not verified for this role",
    });
  }
  if (configured.enabled && !capability) {
    blockers.push({
      code: "MODEL_CAPABILITY_UNKNOWN",
      field: "model",
      message: "no declared capability exists for this model",
    });
  }
  role.blockers = blockers;
  role.executable = configured.enabled && blockers.length === 0;
  return role;
}

for (const role of Object.values(state.roles)) recompute(role);
state.supervisor.route = state.roles.operation_manager;

function json(route, body, status = 200) {
  return route.fulfill({
    status,
    contentType: "application/json",
    body: JSON.stringify(body),
  });
}

function audit(entry) {
  return entry
    ? [
        {
          auditId: entry.auditId,
          subject: entry.subject,
          role: entry.role ?? null,
          policy: entry.policy ?? null,
          action: entry.action,
          actor: "owner",
          detail: entry.detail,
          createdAt: NOW,
        },
      ]
    : [];
}

async function mockCore(route) {
  const request = route.request();
  const url = new URL(request.url());
  const path = url.pathname.replace(/^\/core-api/, "");
  state.csrfHeader = request.headers()["x-factory-csrf"] ?? state.csrfHeader;
  if (path === "/setup/status")
    return json(route, { required: false, version: "fixture" });
  if (path === "/auth/session")
    return json(route, {
      authenticated: true,
      status: "ACTIVE",
      bootstrapAvailable: false,
      csrfToken: "fixture-csrf",
      device: { id: "fixture-device", name: "Fixture Owner" },
    });
  if (path === "/health")
    return json(route, { healthy: true, version: "fixture" });

  if (path === "/agent-roles" && request.method() === "GET") {
    if (state.offline) return json(route, { error: "fixture offline" }, 503);
    if (state.delayRolesListMs > 0) {
      const delay = state.delayRolesListMs;
      state.delayRolesListMs = 0;
      await new Promise((resolvePromise) => setTimeout(resolvePromise, delay));
    }
    state.rolesListRequests += 1;
    return json(route, { roles: Object.values(state.roles) });
  }
  if (path === "/agent-roles/model-capabilities")
    return json(route, { capabilities: state.capabilities });
  if (path === "/agent-policies")
    return json(route, {
      runtime: state.runtime,
      supervisor: state.supervisor,
    });

  const overrideMatch = path.match(
    /^\/agent-roles\/reviewer\/overrides\/([^/]+)$/,
  );
  if (overrideMatch) {
    const specialization = decodeURIComponent(overrideMatch[1]);
    const reviewer = state.roles.reviewer;
    const overrides = reviewer.reviewerSpecializationOverrides ?? [];
    const current = overrides.find(
      (entry) => entry.specialization === specialization,
    );
    if (request.method() === "PUT") {
      const body = request.postDataJSON();
      if ((current?.revision ?? null) !== body.expectedRevision) {
        return json(
          route,
          {
            error: "reviewer route override revision is stale",
            code: "AGENT_ROLE_REVISION_STALE",
          },
          409,
        );
      }
      if (
        !state.capabilities.some(
          (entry) =>
            entry.provider === body.provider && entry.model === body.model,
        )
      ) {
        return json(
          route,
          {
            error: "reviewer override model capability is unknown",
            code: "AGENT_ROLE_INVALID",
          },
          400,
        );
      }
      const saved = {
        specialization,
        provider: body.provider,
        model: body.model,
        thinking: body.thinking,
        revision: (current?.revision ?? 0) + 1,
        source: "EXPLICIT",
        updatedAt: NOW,
      };
      reviewer.reviewerSpecializationOverrides = [
        ...overrides.filter((entry) => entry.specialization !== specialization),
        saved,
      ];
      return json(route, saved);
    }
    if (request.method() === "DELETE") {
      const body = request.postDataJSON();
      if (!current || current.revision !== body.expectedRevision) {
        return json(
          route,
          {
            error: "reviewer route override revision is stale",
            code: "AGENT_ROLE_REVISION_STALE",
          },
          409,
        );
      }
      reviewer.reviewerSpecializationOverrides = overrides.filter(
        (entry) => entry.specialization !== specialization,
      );
      return route.fulfill({ status: 204 });
    }
  }

  const roleAudit = path.match(/^\/agent-roles\/([^/]+)\/audit$/);
  if (roleAudit) {
    const role = decodeURIComponent(roleAudit[1]);
    return json(route, {
      audit: audit(
        role === "lead"
          ? {
              auditId: "fixture-role-audit",
              subject: "agent_role",
              role,
              action: "UPDATE_ROUTE",
              detail: "fixture route update",
            }
          : null,
      ),
    });
  }
  if (path === "/agent-policies/runtime/audit")
    return json(route, {
      audit: audit({
        auditId: "fixture-runtime-audit",
        subject: "agent_runtime_policy",
        policy: "runtime",
        action: "UPDATE_POLICY",
        detail: "fixture runtime update",
      }),
    });
  if (path === "/agent-policies/supervisor/audit")
    return json(route, { audit: [] });

  const roleMatch = path.match(/^\/agent-roles\/([^/]+)(\/default|\/reset)?$/);
  if (roleMatch) {
    const roleName = decodeURIComponent(roleMatch[1]);
    const role = state.roles[roleName];
    if (!role) {
      return json(
        route,
        { error: `unknown role ${roleName}`, code: "AGENT_ROLE_UNKNOWN" },
        404,
      );
    }
    if (request.method() === "GET" && !roleMatch[2]) return json(route, role);
    if (request.method() === "PUT" && !roleMatch[2]) {
      if (state.failNextRoleSave === roleName) {
        state.failNextRoleSave = null;
        return route.fulfill({ status: 403 });
      }
      const body = request.postDataJSON();
      state.lastRoleSaveBody = body;
      if (body.expectedRevision !== role.revision) {
        return json(route, { error: "agent role revision is stale" }, 409);
      }
      role.configuredRoute = {
        ...body.route,
        toolPack: role.definition.defaultToolPack,
      };
      role.source = "EXPLICIT";
      role.isDefault = false;
      role.revision += 1;
      role.currentUpdatedAt = NOW;
      recompute(role);
      if (roleName === "operation_manager") state.supervisor.route = role;
      return json(route, role);
    }
    if (request.method() === "POST" && roleMatch[2] === "/reset") {
      role.configuredRoute = role.defaultRoute;
      role.source = "SEEDED_DEFAULT";
      role.isDefault = true;
      role.revision += 1;
      role.currentUpdatedAt = NOW;
      recompute(role);
      state.supervisor.route = state.roles.operation_manager;
      return json(route, role);
    }
  }

  if (path === "/agent-roles/model-capabilities/probe") {
    const body = request.postDataJSON();
    const capability = capabilityFor(body.provider, body.model);
    if (body.provider === "fixture-unavailable") {
      return json(
        route,
        {
          error: "the stored provider credential is required",
          code: "AGENT_CAPABILITY_PROBE_CREDENTIAL_REQUIRED",
        },
        409,
      );
    }
    if (!capability) {
      return json(
        route,
        {
          error: "model capability is not declared",
          code: "AGENT_MODEL_CAPABILITY_UNKNOWN",
        },
        400,
      );
    }
    const probeId = `fixture-probe-${Date.now()}`;
    const completedAt = new Date().toISOString();
    capability.verificationState = "VERIFIED";
    capability.verifiedSupportsStructuredOutput = true;
    capability.verifiedSupportsToolCalls = capability.declaredSupportsToolCalls;
    capability.verifiedAt = completedAt;
    capability.verificationSource = "PROVIDER_PROBE";
    capability.evidenceRef = `capability-probe:${probeId}`;
    capability.lastProbeId = probeId;
    capability.lastProbeAt = completedAt;
    capability.updatedAt = completedAt;
    for (const role of Object.values(state.roles)) recompute(role);
    return json(route, {
      probe: {
        probeId,
        provider: body.provider,
        model: body.model,
        authorizationId: "fixture-authorization",
        requestDigest: "a".repeat(64),
        status: "PASSED",
        structuredOutputPassed: true,
        toolCallsPassed: capability.declaredSupportsToolCalls,
        calls: 2,
        inputTokens: 512,
        outputTokens: 128,
        costMicros: 42,
        usageKnown: true,
        responseDigest: "b".repeat(64),
        detail: "fixture structured output and tool calls passed",
        actor: "owner",
        applied: true,
        startedAt: completedAt,
        completedAt,
      },
      capability,
      authorization: {
        authorizationId: "fixture-authorization",
        maxCalls: 2,
        maxInputTokens: 8192,
        maxOutputTokens: 512,
        maxCostMicros: 500000,
        issuedAt: completedAt,
        expiresAt: new Date(Date.now() + 300000).toISOString(),
      },
    });
  }

  if (path === "/agent-policies/runtime" && request.method() === "PUT") {
    const body = request.postDataJSON();
    if (body.expectedRevision !== state.runtime.revision) {
      return json(route, { error: "stale policy revision" }, 409);
    }
    state.runtime = {
      ...state.runtime,
      effectivePolicy: body.policy,
      revision: state.runtime.revision + 1,
      source: "EXPLICIT",
      isDefault: false,
      currentUpdatedAt: NOW,
    };
    for (const role of Object.values(state.roles)) recompute(role);
    return json(route, state.runtime);
  }
  if (path === "/agent-policies/runtime/reset" && request.method() === "POST") {
    state.runtime = {
      ...state.runtime,
      effectivePolicy: state.runtime.defaultPolicy,
      revision: state.runtime.revision + 1,
      source: "DEFAULT",
      isDefault: true,
      currentUpdatedAt: NOW,
    };
    for (const role of Object.values(state.roles)) recompute(role);
    return json(route, state.runtime);
  }
  if (path === "/agent-policies/supervisor" && request.method() === "PUT") {
    const body = request.postDataJSON();
    if (body.expectedRevision !== state.supervisor.revision) {
      return json(route, { error: "stale policy revision" }, 409);
    }
    state.supervisor = {
      ...state.supervisor,
      effectivePolicy: body.policy,
      revision: state.supervisor.revision + 1,
      source: "EXPLICIT",
      isDefault: false,
      currentUpdatedAt: NOW,
      route: state.roles.operation_manager,
    };
    return json(route, state.supervisor);
  }
  if (
    path === "/agent-policies/supervisor/reset" &&
    request.method() === "POST"
  ) {
    state.supervisor = {
      ...state.supervisor,
      effectivePolicy: state.supervisor.defaultPolicy,
      revision: state.supervisor.revision + 1,
      source: "DEFAULT",
      isDefault: true,
      currentUpdatedAt: NOW,
      route: state.roles.operation_manager,
    };
    return json(route, state.supervisor);
  }

  return json(
    route,
    { error: `unmocked fixture path ${path}`, code: "FIXTURE_UNMOCKED" },
    404,
  );
}

const results = [];
const screenshots = [];
const consoleErrors = [];
const pageErrors = [];
const httpFailures = [];
let browser = null;
let currentWidth = 1440;

async function check(id, control, fn) {
  try {
    await fn();
    results.push({ id, control, result: "PASS" });
    console.log(`PASS ${id} ${control}`);
  } catch (error) {
    results.push({
      id,
      control,
      result: "FAIL",
      error: error instanceof Error ? error.message : String(error),
    });
    console.error(
      `FAIL ${id} ${control}: ${error instanceof Error ? error.message : error}`,
    );
    try {
      await page.screenshot({ path: join(output, `${id}-failure.png`) });
    } catch {
      // A screenshot failure must not hide the assertion failure.
    }
  }
}

let page;
async function screenshot(name) {
  await page.screenshot({ path: join(output, name), fullPage: true });
  screenshots.push(name);
}

async function waitReady() {
  await page
    .getByRole("heading", { name: /Agent roles and policies|Roles de agente/ })
    .waitFor();
}

function roleRow(name) {
  return page
    .locator(".agent-roles-matrix tbody tr")
    .filter({ has: page.getByText(name, { exact: true }) });
}

async function editRole(name) {
  await roleRow(name)
    .getByRole("button", { name: /Edit|Editar/ })
    .click();
  await page
    .getByTestId("agent-role-editor")
    .getByRole("heading", { name })
    .waitFor();
}

async function setLanguage(language) {
  await page
    .locator(".language-switcher-compact select")
    .selectOption(language);
}

async function noOverflow(label) {
  const dimensions = await page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    clientWidth: document.documentElement.clientWidth,
  }));
  assert.ok(
    dimensions.scrollWidth <= dimensions.clientWidth + 1,
    `${label} overflows at ${currentWidth}px: ${dimensions.scrollWidth} > ${dimensions.clientWidth}`,
  );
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

const startedAt = new Date().toISOString();
try {
  await waitForServer();
  browser = await chromium.launch({
    executablePath: findChromium(),
    headless: true,
    args: ["--no-sandbox", "--disable-dev-shm-usage"],
  });
  const context = await browser.newContext({
    viewport: { width: 1440, height: 1100 },
    colorScheme: "light",
  });
  await context.addInitScript(() => {
    localStorage.setItem("factory-office-theme", "light");
    localStorage.setItem("factory-office-density", "comfortable");
  });
  // Fixture scope: only the agent-role settings endpoints below are mocked;
  // any other Core request is left visible to fail loudly.
  const fixturePatterns = [
    /^\/core-api\/(setup\/status|auth\/session|health|agent-policies|agent-roles|agent-roles\/model-capabilities|agent-policies\/runtime(?:\/reset|\/audit)?|agent-policies\/supervisor(?:\/reset|\/audit)?)$/,
    /^\/core-api\/agent-roles\/model-capabilities\/probe$/,
    /^\/core-api\/agent-roles\/[^/]+(?:\/(?:default|reset|audit))?$/,
    /^\/core-api\/agent-roles\/reviewer\/overrides\/[^/]+$/,
  ];
  await context.route(
    (url) => fixturePatterns.some((pattern) => pattern.test(url.pathname)),
    mockCore,
  );
  page = await context.newPage();
  page.on("console", (message) => {
    if (
      message.type() === "error" &&
      !/Failed to load resource: the server responded with a status of (403|409|503)/.test(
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
    const expectedOffline =
      state.offline && url.endsWith("/core-api/agent-roles");
    if (response.status() >= 500 && !expectedOffline) {
      httpFailures.push(
        `${response.request().method()} ${url} ${response.status()}`,
      );
    }
  });

  await page.goto(`${baseUrl}/#/settings?tab=agents&role=lead`);
  await waitReady();
  await page.evaluate(() => {
    const banner = document.createElement("div");
    banner.textContent = "FIXTURE CORE — implementer self-test, not acceptance";
    banner.setAttribute("data-fixture-banner", "true");
    banner.style.cssText =
      "position:fixed;z-index:2147483647;top:0;left:0;right:0;padding:6px 12px;background:#b45309;color:#fff;font:600 12px/1.4 system-ui,sans-serif;text-align:center;";
    document.body.append(banner);
  });

  await check("matrix", "every seeded role row is visible", async () => {
    const rows = page.locator(".agent-roles-matrix tbody tr");
    assert.equal(await rows.count(), 10);
    await page.getByText("Implementer", { exact: true }).waitFor();
    await page
      .getByText("Operation Manager", { exact: true })
      .first()
      .waitFor();
    assert.ok((await page.getByText("Seeded default").count()) > 0);
    assert.ok((await page.getByText("Implementer policy").count()) > 0);
    assert.ok((await page.getByText("Effective 1 of 2").count()) > 0);
    await noOverflow("matrix");
  });

  await check(
    "editor-fields",
    "route, limits and fallback are visible",
    async () => {
      const editor = page.getByTestId("agent-role-editor");
      for (const label of [
        "Provider",
        "Model",
        "Thinking",
        "Base URL",
        "Max input tokens",
        "Max output tokens",
        "Timeout (seconds)",
        "Max retries",
        "Max concurrency",
        "Fallback policy",
      ]) {
        await editor.getByLabel(label).waitFor();
      }
      await editor.getByText("Explicit", { exact: true }).first().waitFor();
      await editor.getByText(/Code-owned by the role definition/).waitFor();
      await editor.getByText("SUPERVISION", { exact: true }).first().waitFor();
    },
  );

  await check(
    "inline-validation",
    "invalid values never call Core",
    async () => {
      const editor = page.getByTestId("agent-role-editor");
      await editor.getByLabel("Max input tokens").fill("0");
      await editor.getByLabel("Base URL").fill("http://example.com/v1");
      await editor.getByLabel("Fallback policy").selectOption("DECLARED_ROUTE");
      await editor.getByRole("button", { name: "Save revision" }).click();
      await editor
        .getByText("Max input tokens must be between 1 and 10000000.")
        .waitFor();
      await editor
        .getByText(
          "Base URL must be HTTPS, or HTTP on loopback, without credentials, query or fragment.",
        )
        .waitFor();
      await editor
        .getByText("DECLARED_ROUTE requires a fallback provider and model.")
        .waitFor();
      assert.equal(state.roles.lead.revision, 3);
      await editor.getByLabel("Max input tokens").fill("90000");
      await editor
        .getByLabel("Base URL")
        .fill("https://opencode.ai/inference/go/openai/v1");
      await editor.getByLabel("Fallback policy").selectOption("FAIL_CLOSED");
    },
  );

  await check(
    "save-route",
    "saves the exact revision without a tool pack",
    async () => {
      const editor = page.getByTestId("agent-role-editor");
      await editor.getByLabel("Thinking").selectOption("high");
      await editor.getByRole("button", { name: "Save revision" }).click();
      await page.getByText("Role revision 4 saved.").waitFor();
      assert.equal(state.roles.lead.revision, 4);
      assert.equal(state.roles.lead.configuredRoute.thinking, "high");
      assert.equal(state.lastRoleSaveBody.expectedRevision, 3);
      assert.equal("toolPack" in state.lastRoleSaveBody.route, false);
      assert.equal(state.csrfHeader, "fixture-csrf");
    },
  );

  await check(
    "csrf-recovery",
    "shows typed CSRF failure and retries",
    async () => {
      await editRole("Implementer");
      const editor = page.getByTestId("agent-role-editor");
      await editor.getByLabel("Max retries").fill("3");
      state.failNextRoleSave = "implementer";
      await editor.getByRole("button", { name: "Save revision" }).click();
      await page
        .getByText("Core returned HTTP 403 (—): Core request failed (403).")
        .waitFor();
      await editor.getByRole("button", { name: "Save revision" }).click();
      await page.getByText("Role revision 4 saved.").waitFor();
      assert.equal(state.roles.implementer.revision, 4);
    },
  );

  await check(
    "stale-revision",
    "reloads the exact current revision",
    async () => {
      state.roles.implementer.revision = 5;
      const editor = page.getByTestId("agent-role-editor");
      await editor.getByRole("button", { name: "Save revision" }).click();
      await editor
        .getByText(/Another operator changed this revision/)
        .waitFor();
      await page
        .getByText("Core returned HTTP 409 (—): agent role revision is stale")
        .waitFor();
      await editor
        .getByRole("button", { name: "Reload current revision" })
        .click();
      await page.getByText("Loaded current revision 5.").waitFor();
      await page.getByText("Revision 5", { exact: false }).first().waitFor();
    },
  );

  await check(
    "cross-role-feedback",
    "does not show one role's stale error on another role",
    async () => {
      state.roles.implementer.revision = 6;
      const editor = page.getByTestId("agent-role-editor");
      await editor.getByRole("button", { name: "Save revision" }).click();
      await editor
        .getByText(/Another operator changed this revision/)
        .waitFor();
      await editRole("Lead Coordinator");
      assert.equal(
        await page.getByText(/Another operator changed this revision/).count(),
        0,
      );
      await editRole("Implementer");
      assert.equal(
        await page.getByText(/Another operator changed this revision/).count(),
        0,
      );
      await page.getByRole("button", { name: "Refresh" }).first().click();
      await waitForRefreshIdle(page);
      assert.equal(
        await page.getByText(/Another operator changed this revision/).count(),
        0,
      );
    },
  );

  await check(
    "reset-role",
    "requires confirmation and restores the default",
    async () => {
      const editor = page.getByTestId("agent-role-editor");
      await editor.getByRole("button", { name: "Reset to default" }).click();
      await editor
        .getByText(/Reset Implementer to default revision 1/)
        .waitFor();
      assert.equal(state.roles.implementer.isDefault, false);
      await editor.getByRole("button", { name: "Reset role" }).click();
      await page.getByText("Role reset to the default revision.").waitFor();
      assert.equal(state.roles.implementer.isDefault, true);
      assert.equal(state.roles.implementer.source, "SEEDED_DEFAULT");
    },
  );

  await check(
    "probe-success",
    "shows bounded authorization and no credential",
    async () => {
      await editRole("Lead Coordinator");
      const editor = page.getByTestId("agent-role-editor");
      await editor
        .getByRole("button", { name: "Run capability probe" })
        .click();
      await page.getByText("Probe PASSED").waitFor();
      await page.getByText("Applied to verification").waitFor();
      await page.getByText("8,192").waitFor();
      await page.getByText("500,000µ").waitFor();
      await page.getByText("Usage known").waitFor();
      await page
        .getByText(/No provider credential is rendered or stored by Office/)
        .waitFor();
      assert.equal(
        (await page.content()).includes("fixture-credential"),
        false,
      );
      await screenshot("agent-roles-probe-1440.png");
    },
  );

  await check(
    "probe-stale",
    "invalidates a probe result after the saved route changes",
    async () => {
      const editor = page.getByTestId("agent-role-editor");
      await editor.getByLabel("Provider").selectOption("codex");
      await editor.getByRole("button", { name: "Save revision" }).click();
      await page.getByText(/Role revision 5 saved/).waitFor();
      assert.equal(await page.getByText("Probe PASSED").count(), 0);
    },
  );

  await check(
    "probe-disabled",
    "explains why a probe is disabled",
    async () => {
      const triageRow = page
        .locator(".agent-roles-matrix tbody tr")
        .filter({ has: page.getByText("Triage", { exact: true }) });
      await triageRow
        .getByText("Configure the route before probing.")
        .waitFor();
      await editRole("Triage");
      const editor = page.getByTestId("agent-role-editor");
      assert.equal(
        await editor
          .getByRole("button", { name: "Run capability probe" })
          .isDisabled(),
        true,
      );
      await editor
        .getByText(/Configure and save a provider and model before probing/)
        .waitFor();
    },
  );

  await check("probe-failure", "shows a typed probe error", async () => {
    await editRole("Explorer");
    const editor = page.getByTestId("agent-role-editor");
    await editor.getByRole("button", { name: "Run capability probe" }).click();
    await page
      .getByText(
        "Probe failed: HTTP 409 (AGENT_CAPABILITY_PROBE_CREDENTIAL_REQUIRED) the stored provider credential is required",
      )
      .waitFor();
    assert.equal(await page.getByText("Probe PASSED").count(), 0);
  });

  await check(
    "reviewer-overrides",
    "edits and clears reviewer overrides with dropdowns only",
    async () => {
      await editRole("Reviewer");
      const panel = page.getByTestId("reviewer-overrides");
      const functional = panel.getByTestId("reviewer-override-functional");
      await functional.getByLabel("Provider").selectOption("codex");
      await functional.getByLabel("Model").selectOption("gpt-6-luna");
      await functional.getByLabel("Thinking").selectOption("high");
      await functional.getByRole("button", { name: "Save override" }).click();
      await functional.getByText("Override saved at revision 1.").waitFor();
      assert.equal(
        state.roles.reviewer.reviewerSpecializationOverrides.find(
          (entry) => entry.specialization === "functional",
        )?.thinking,
        "high",
      );
      const security = panel.getByTestId("reviewer-override-security");
      await security.getByRole("button", { name: "Clear override" }).click();
      await security
        .getByText("Override cleared; inherits the base route.")
        .waitFor();
      assert.equal(
        state.roles.reviewer.reviewerSpecializationOverrides.some(
          (entry) => entry.specialization === "security",
        ),
        false,
      );
      assert.equal(await panel.locator("input, textarea").count(), 0);
    },
  );

  await check(
    "runtime-policy",
    "renders and saves every runtime field",
    async () => {
      const runtime = page.getByTestId("agent-runtime-policy");
      for (const label of [
        "Max implementer concurrency",
        "Max reviewer concurrency",
        "Default timeout (seconds)",
        "Default max retries",
        "Handoff TTL (seconds)",
        "No-progress observation threshold (%)",
        "Fallback mode",
      ]) {
        await runtime.getByLabel(label).waitFor();
      }
      await runtime
        .getByText(/Timeouts, retries and TTL are visible liveness/)
        .waitFor();
      await runtime.getByLabel("Max implementer concurrency").fill("2");
      await runtime.getByRole("button", { name: "Save revision" }).click();
      await page.getByText("Runtime policy revision 4 saved.").waitFor();
      assert.equal(state.runtime.effectivePolicy.maxImplementerConcurrency, 2);
    },
  );

  await check(
    "runtime-validation",
    "rejects an out-of-range concurrency",
    async () => {
      const runtime = page.getByTestId("agent-runtime-policy");
      await runtime.getByLabel("Max implementer concurrency").fill("0");
      await runtime.getByRole("button", { name: "Save revision" }).click();
      await runtime
        .getByText("Max implementer concurrency must be between 1 and 32.")
        .waitFor();
      assert.equal(state.runtime.revision, 4);
      await runtime.getByLabel("Max implementer concurrency").fill("2");
      await runtime.getByRole("button", { name: "Save revision" }).click();
      await page.getByText("Runtime policy revision 5 saved.").waitFor();
    },
  );

  await check(
    "operation-manager-route",
    "supervision policy links to the Operation Manager route and makes it executable",
    async () => {
      const policy = page.getByTestId("agent-supervisor-policy");
      await policy
        .getByRole("button", { name: "Edit Operation Manager route" })
        .click();
      const editor = page.getByTestId("agent-role-editor");
      await editor
        .getByRole("heading", { name: "Operation Manager" })
        .waitFor();
      await editor.getByLabel("Provider").selectOption("opencode-go");
      await editor.getByLabel("Model").selectOption("deepseek-v4.1-flash");
      await editor.getByRole("checkbox").check();
      await editor.getByRole("button", { name: "Save revision" }).click();
      await page.getByText("Role revision 2 saved.").waitFor();
      assert.equal(state.roles.operation_manager.revision, 2);
      assert.equal(state.roles.operation_manager.executable, true);
      await editor
        .getByRole("button", { name: "Run capability probe" })
        .click();
      await page.getByText("Probe PASSED").waitFor();
      await page
        .getByTestId("agent-supervisor-policy")
        .scrollIntoViewIfNeeded();
    },
  );

  await check(
    "supervisor-policy",
    "validates and saves every supervision policy field",
    async () => {
      const supervisor = page.getByTestId("agent-supervisor-policy");
      await supervisor
        .getByText(/Operation supervision is always active/)
        .waitFor();
      for (const label of [
        "Stage transition",
        "Reviewer blocked",
        "Failed attempts",
        "Repair threshold",
        "No progress",
        "Max interventions per campaign",
        "Intervention mode",
        "Cooldown (seconds)",
        "Escalate to the Owner",
      ]) {
        await supervisor.getByLabel(label, { exact: true }).waitFor();
      }
      await supervisor.getByLabel("Stage transition").uncheck();
      await supervisor.getByLabel("Reviewer blocked").uncheck();
      await supervisor.getByLabel("Failed attempts", { exact: true }).uncheck();
      await supervisor
        .getByLabel("Repair threshold", { exact: true })
        .uncheck();
      await supervisor.getByLabel("No progress", { exact: true }).uncheck();
      await supervisor.getByRole("button", { name: "Save revision" }).click();
      await supervisor
        .getByText("Operation supervision requires at least one trigger.")
        .waitFor();
      await supervisor.getByLabel("Stage transition").check();
      await supervisor.getByRole("button", { name: "Save revision" }).click();
      await page
        .getByText("Operation supervision policy revision 2 saved.")
        .waitFor();
      assert.equal("enabled" in state.supervisor.effectivePolicy, false);
      await supervisor
        .getByRole("button", { name: "Reset to default" })
        .click();
      await supervisor.getByRole("button", { name: "Reset role" }).click();
      await page
        .getByText(
          "Operation supervision policy reset to the default revision.",
        )
        .waitFor();
    },
  );

  await check(
    "empty-state",
    "shows an empty registry without inventing roles",
    async () => {
      const backup = state.roles;
      try {
        state.roles = {};
        await page.getByRole("button", { name: "Refresh" }).first().click();
        await page.getByText("No agent roles returned").waitFor();
      } finally {
        state.roles = backup;
        await page.getByRole("button", { name: "Refresh" }).first().click();
      }
      await page.getByText("Implementer", { exact: true }).waitFor();
    },
  );

  await check(
    "offline-recovery",
    "keeps loaded state and recovers",
    async () => {
      try {
        state.offline = true;
        await page.getByRole("button", { name: "Refresh" }).first().click();
        await page.getByText(/Agent configuration may be stale/).waitFor();
        await page.getByText(/fixture offline/).waitFor();
        await page.getByText("Implementer", { exact: true }).waitFor();
      } finally {
        state.offline = false;
      }
      await page.getByRole("button", { name: "Retry" }).click();
      await page
        .getByText(/Agent configuration may be stale/)
        .waitFor({ state: "detached" });
      await page.getByText("Implementer", { exact: true }).waitFor();
    },
  );

  await check(
    "refresh-guard",
    "a concurrent refresh does not issue a second request",
    async () => {
      state.rolesListRequests = 0;
      state.delayRolesListMs = 400;
      const refresh = page.getByRole("button", { name: "Refresh" }).first();
      await refresh.click();
      await page.getByText(/Refreshing agent configuration/).waitFor();
      assert.equal(await refresh.isDisabled(), true);
      await waitForRefreshIdle(page);
      assert.equal(state.rolesListRequests, 1);
    },
  );

  await check(
    "spanish",
    "renders the complete surface in Spanish",
    async () => {
      await setLanguage("es");
      await page
        .getByRole("heading", { name: "Roles de agente y políticas" })
        .waitFor();
      await page.getByText("Proveedor / modelo").first().waitFor();
      await page.getByText("Política de runtime").first().waitFor();
      await page.getByText("Política del supervisor").first().waitFor();
      await noOverflow("spanish");
      await screenshot("agent-roles-es-1440.png");
      await setLanguage("en");
      await page
        .getByRole("heading", { name: "Agent roles and policies" })
        .waitFor();
    },
  );

  await check(
    "keyboard-focus",
    "keyboard focus reaches a visible control",
    async () => {
      await page
        .locator(".agent-roles-matrix tbody tr")
        .first()
        .scrollIntoViewIfNeeded();
      const edit = page.getByRole("button", { name: "Edit" }).first();
      await edit.focus();
      await page.keyboard.press("Tab");
      const focus = await page.evaluate(() => ({
        tag: document.activeElement?.tagName ?? "",
        outline: getComputedStyle(document.activeElement).outlineStyle,
      }));
      assert.notEqual(focus.tag, "BODY");
      assert.notEqual(focus.outline, "none");
    },
  );

  await check(
    "responsive",
    "no horizontal overflow at four widths",
    async () => {
      for (const width of [1440, 834, 390, 320]) {
        currentWidth = width;
        await page.setViewportSize({ width, height: 1100 });
        await nextLayoutFrame(page);
        await noOverflow(`responsive-${width}`);
        const row = page.locator(".agent-roles-matrix tbody tr").first();
        const display = await row.evaluate(
          (element) => getComputedStyle(element).display,
        );
        assert.equal(display, width <= 900 ? "block" : "table-row");
        if (width === 1440 || width === 390 || width === 320) {
          await screenshot(`agent-roles-${width}.png`);
        }
      }
      await page.setViewportSize({ width: 1440, height: 1100 });
      currentWidth = 1440;
    },
  );

  const axe = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  const blocking = axe.violations.filter(
    (violation) =>
      violation.impact === "critical" || violation.impact === "serious",
  );
  const responsiveAxe = [];
  for (const width of [834, 390, 320]) {
    await page.setViewportSize({ width, height: 1100 });
    await nextLayoutFrame(page);
    const scan = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
      .analyze();
    responsiveAxe.push({
      width,
      violations: scan.violations.length,
      blocking: scan.violations.filter(
        (violation) =>
          violation.impact === "critical" || violation.impact === "serious",
      ).length,
    });
  }
  await page.setViewportSize({ width: 1440, height: 1100 });
  const responsiveBlocking = responsiveAxe.reduce(
    (total, scan) => total + scan.blocking,
    0,
  );
  await check(
    "axe",
    "no serious or critical automated violations at 1440/834/390/320",
    async () => {
      assert.equal(
        blocking.length + responsiveBlocking,
        0,
        `${blocking.length + responsiveBlocking} blocking violation(s)`,
      );
    },
  );

  await check(
    "console",
    "no unexpected browser or network errors",
    async () => {
      assert.deepEqual(pageErrors, []);
      assert.deepEqual(consoleErrors, []);
      assert.deepEqual(httpFailures, []);
    },
  );

  const manifest = {
    schema: "factory-agent-roles-office-acceptance-v1",
    result: results.every((entry) => entry.result === "PASS") ? "PASS" : "FAIL",
    candidate_sha: candidateSha,
    candidate_tree: candidateTree,
    started_at: startedAt,
    finished_at: new Date().toISOString(),
    route: "/settings?tab=agents",
    viewports: [1440, 834, 390, 320],
    fixture: {
      stateful: true,
      core: "deterministic /core-api fixture in agent-roles-acceptance.mjs",
      real_core: false,
      provider_calls: false,
      paid_inference: false,
      credential: "not present; probe response fixture is sanitized",
    },
    evidence: {
      level: "IMPLEMENTER_SELF_TEST",
      independent_acceptance: "NOT_TESTED",
      quality_gate: "NOT_CLAIMED",
      live_provider: "NOT_TESTED",
    },
    checks: results,
    axe: {
      standard: "WCAG 2.2 A/AA (axe tags)",
      automated_only: true,
      violations: axe.violations.length,
      blocking: blocking.length,
      blocking_ids: blocking.map((violation) => violation.id),
      responsive: responsiveAxe,
    },
    screenshots,
    console_errors: consoleErrors,
    page_errors: pageErrors,
    http_failures: httpFailures,
    limitations: [
      "The Core is a deterministic in-browser fixture; this is not a real Core, Compose or provider run.",
      "The probe success and typed failure paths are fixture responses, not live capability verification.",
      "Axe is an automated floor; keyboard order, focus visibility, screen-reader output and 320px reflow were exercised but are not WCAG certification.",
      "This is implementer self-test evidence, not independent acceptance or a Quality Gate claim.",
    ],
  };
  writeFileSync(
    join(output, "manifest.json"),
    `${JSON.stringify(manifest, null, 2)}\n`,
    "utf8",
  );
  console.log(
    JSON.stringify({
      result: manifest.result,
      checks: results.length,
      failed: results.filter((entry) => entry.result === "FAIL").length,
      output,
    }),
  );
  if (manifest.result !== "PASS") process.exitCode = 1;
} finally {
  if (browser) await browser.close();
  vite.kill("SIGTERM");
}
