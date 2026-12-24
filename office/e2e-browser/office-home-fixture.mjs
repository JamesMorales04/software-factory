// Fixture-only visual capture for Home and Execution Profiles.
//
// This harness never contacts Core and never performs provider inference.
// It starts the Vite Office dev server and answers only the explicitly listed
// visual-contract /core-api endpoints from deterministic local fixtures so
// Chromium can render the real Office components at desktop and narrow
// viewports. The injected banner makes the fixture status explicit in every
// screenshot; unlisted requests are never masked.
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { chromium } from "playwright-core";

const root = resolve(import.meta.dirname, "../..");
const output = resolve(
  process.env.FACTORY_SCREENSHOT_DIR ||
    join(root, "docs/evidence/office-ui-standard-2026-11-06"),
);
const executablePath = process.env.CHROMIUM_EXE;
const port = Number(process.env.FACTORY_FIXTURE_PORT || "5199");
const baseUrl = `http://127.0.0.1:${port}`;

if (!executablePath) {
  throw new Error("CHROMIUM_EXE is required");
}

mkdirSync(output, { recursive: true });

const project = {
  id: "project-office-home",
  repository: "acme/widgets",
  name: "acme/widgets",
  base_commit: "0123456789abcdef0123456789abcdef01234567",
  created_at: "2026-10-27T10:00:00Z",
};

const operations = {
  modelRequestTimeoutSecs: 300,
  toolCallTimeoutSecs: 600,
  maxRequestBytes: 2097152,
  maxResponseBytes: 2097152,
  maxGenerationTokens: 8192,
  maxInFlightOperations: 4,
};

const progress = {
  diagnoseAfterStagnantCheckpoints: 2,
  escalateAfterUnsuccessfulReplans: 1,
  observationTimeoutSecs: 300,
};

const balanced = {
  id: "profile-balanced",
  name: "Balanced",
  description: "Policy-only execution profile",
  category: "BALANCED",
  revision: 3,
  revisionId: "revision-3",
  contentHash: "a".repeat(64),
  globalDefault: true,
  projectDefaults: [project.id],
  reviewPolicy: {
    minimumMode: "COMBINED",
    requiredSpecializations: [],
  },
  operations,
  progress,
  autoStart: { enabled: false, riskClasses: [] },
  executable: true,
  warnings: [],
  createdAt: "2026-10-27T10:00:00Z",
  updatedAt: "2026-10-27T11:00:00Z",
};

const quality = {
  ...balanced,
  id: "profile-quality",
  name: "Quality",
  description: "Hardened review policy",
  category: "QUALITY",
  revision: 2,
  revisionId: "revision-2",
  contentHash: "b".repeat(64),
  globalDefault: false,
  projectDefaults: [],
};

const provider = {
  provider: "opencode-go",
  kind: "opencode",
  displayName: "OpenCode Go",
  defaultModel: "deepseek-v4.1-flash",
  defaultBaseUrl: "https://opencode.ai/inference/go/openai/v1",
  authModes: ["API_KEY"],
  chatgptOauth: "NOT_APPLICABLE",
  status: "SUPPORTED_TRUSTED_LOCAL",
  note: "Fixture connection; not live",
  configured: true,
  enabled: true,
  isDefault: true,
  model: "deepseek-v4.1-flash",
  baseUrl: "https://opencode.ai/inference/go/openai/v1",
  credentialFingerprint: "fixture-fingerprint",
  revision: 2,
  updatedAt: "2026-10-27T10:00:00Z",
  modelDiscovery: {
    provider: "opencode-go",
    status: "AVAILABLE",
    source: "OPENCODE_GO_CATALOG_URL",
    catalogUrl: "https://opencode.ai/inference/go/v1/models",
    models: ["deepseek-v4.1-flash", "deepseek-v4-pro", "gpt-6-luna"],
    detail: "3 model(s) discovered",
    discoveredAt: "2026-10-27T10:00:00Z",
    credentialSignal: "NOT_OBSERVED",
    lastKnown: null,
  },
};

const overview = {
  as_of: "2026-10-29T10:00:00Z",
  source: "Fixture projection",
  counts: {
    projects: 1,
    actions: 1,
    campaigns: 2,
    runs: 1,
    attempts: 1,
    candidates: 0,
    workers: 1,
    lead_requests: 1,
    authorized_campaigns: 1,
    campaigns_awaiting_authorization: 0,
    active_agents: 2,
    unresolved_sessions: 0,
    unresolved_model_calls: 1,
    pending_decisions: 1,
    blocked_signals: 0,
  },
  actions_by_status: {},
  campaigns_by_status: {},
  runs_by_status: {},
  gate_outcomes: {},
  budget: {
    measured_session_cost_micros: 0,
    measured_session_tokens: 0,
    measured_model_cost_micros: 0,
    measured_model_tokens: 0,
    unmeasured_sessions: 0,
    unmeasured_model_calls: 1,
    unmeasured_bound_cost_micros: 500000,
    model_calls_sampled: 0,
    note: "Fixture values. Not live usage.",
  },
  runtime: {
    core_healthy: true,
    workers: 1,
    active_agents: 2,
    unresolved_sessions: 0,
    unresolved_model_calls: 1,
    observability: {
      enabled: false,
      cursor: 0,
      exported: 0,
      pending: 0,
      dropped: 0,
      failed_attempts: 0,
      last_error: null,
    },
  },
  recent_accepted: [],
  recent_decisions: [
    {
      id: "decision-1",
      kind: "intake.approval",
      severity: "attention",
      actionable: true,
      title: "CSV export plan is ready",
      detail: "Review the frozen plan before implementation.",
      target: "/requests/fixture-request",
      subject_id: "fixture-request",
      updated_at: "2026-10-29T09:55:00Z",
    },
  ],
  recent_events: [],
};

const request = {
  id: "fixture-request",
  projectId: project.id,
  objective: "Add a CSV export endpoint to the reporting API",
  mode: "REVIEW_PLAN",
  state: "AWAITING_APPROVAL",
  stateDetail: "Frozen plan ready for explicit start",
  profile: {
    id: balanced.id,
    revisionId: balanced.revisionId,
    revision: balanced.revision,
    name: balanced.name,
    contentHash: balanced.contentHash,
  },
  actionId: "action-1",
  delegationId: "delegation-1",
  leadRequestId: "lead-1",
  campaignId: null,
  authorization: { required: true, available: true, reason: null },
  createdAt: "2026-10-29T09:40:00Z",
  updatedAt: "2026-10-29T09:55:00Z",
};

const action = {
  id: "action-1",
  project_id: project.id,
  objective: "Add a CSV export endpoint to the reporting API",
  provider: "opencode-go",
  model: "deepseek-v4.1-flash",
  risk: "R0",
  status: "AUTHORIZED",
  objective_sha256: "objective-hash",
  created_at: "2026-10-29T09:40:00Z",
  spec_sha256: "spec-hash",
  spec: {
    schema_version: 1,
    project_id: project.id,
    repository: project.repository,
    base_commit: project.base_commit,
    objective: "Add a CSV export endpoint to the reporting API",
    objective_sha256: "objective-hash",
    provider: "opencode-go",
    model: "deepseek-v4.1-flash",
    allowed_paths: ["src"],
    checks: [],
  },
};

const campaignAuthorization = {
  campaignId: "campaign-1",
  authorizationId: "authorization-1",
  riskClass: "R0",
  executionMode: "TRUSTED_LOCAL_PROVIDER",
  actor: "Fixture owner",
  rationale: "Fixture-only V2 authorization for visual review.",
  authorizedPaths: ["src"],
  provider: "opencode-go",
  model: "deepseek-v4.1-flash",
  providerMode: "build",
  delegationId: "delegation-1",
  allowedTools: ["write_file", "run_command"],
  schemaVersion: 2,
  policy: {
    policyId: "policy-1",
    authorizationId: "authorization-1",
    monetaryEnvelopeId: "envelope-1",
    scopeSha256: "c".repeat(64),
    operations,
    progress,
  },
  legacy: null,
  createdAt: "2026-10-29T09:58:00Z",
};

const campaignDetail = {
  campaign: {
    id: "campaign-1",
    action_id: "action-1",
    status: "AUTHORIZED",
    created_at: "2026-10-29T09:58:00Z",
  },
  authorization: campaignAuthorization,
  tasks: [],
  runs: [],
  attempts: [],
  candidates: [],
  events: [],
};

const requestDetail = {
  ...request,
  state: "COMPLETED",
  stateDetail: "Fixture Campaign completed; no live execution is implied.",
  campaignId: "campaign-1",
  campaignStatus: "SUCCEEDED",
  gateOutcome: "ACCEPTED",
  campaign: campaignDetail,
  assessment: null,
  proposal: null,
  plan: null,
  messages: [],
};

function json(route, body, status = 200) {
  return route.fulfill({
    status,
    contentType: "application/json",
    body: JSON.stringify(body),
  });
}

async function mockCore(route) {
  const url = new URL(route.request().url());
  const path = url.pathname.replace(/^\/core-api/, "");
  if (path === "/setup/status")
    return json(route, { required: false, version: "fixture" });
  if (path === "/auth/session")
    return json(route, {
      authenticated: true,
      status: "ACTIVE",
      bootstrapAvailable: false,
      csrfToken: "fixture-csrf",
    });
  if (path === "/health")
    return json(route, { healthy: true, version: "fixture" });
  if (path === "/projects") return json(route, [project]);
  if (path === "/execution-profiles")
    return json(route, {
      profiles: [balanced, quality],
    });
  if (path === "/intake/requests") return json(route, [request]);
  if (path === "/intake/requests/fixture-request")
    return json(route, requestDetail);
  if (path === "/campaigns/campaign-1") return json(route, campaignDetail);
  if (path === "/actions") return json(route, [action]);
  if (path === "/lead/requests") return json(route, []);
  if (path === "/provider/sessions") return json(route, []);
  if (path === "/office/overview") return json(route, overview);
  if (path === "/settings/providers")
    return json(route, { providers: [provider] });
  if (path === `/projects/${project.id}/execution-profile`)
    return json(route, {
      projectId: project.id,
      profileId: balanced.id,
      revisionId: balanced.revisionId,
      revision: balanced.revision,
      contentHash: balanced.contentHash,
      source: "PROJECT_DEFAULT",
    });
  if (path === "/settings/providers/opencode-go/models")
    return json(route, {
      ...provider.modelDiscovery,
      adapter: provider.kind,
      credential: {
        presence: "CONFIGURED",
        validation: "NOT_OBSERVED",
        detail: "Fixture only",
      },
      inference: { status: "NOT_TESTED", detail: "Fixture only; no inference" },
    });
  if (path === "/settings/providers/opencode-go/audit")
    return json(route, { audit: [] });
  return json(route, { error: `unmocked fixture path ${path}` }, 404);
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

const banner = `
  position: fixed;
  z-index: 2147483647;
  top: 0;
  left: 0;
  right: 0;
  padding: 6px 12px;
  box-sizing: border-box;
  background: #b45309;
  color: #ffffff;
  font: 600 12px/1.4 ui-sans-serif, system-ui, sans-serif;
  letter-spacing: 0.04em;
  text-align: center;
  overflow-wrap: anywhere;
  pointer-events: none;
`;

async function markFixture(page) {
  await page.evaluate((style) => {
    const node = document.createElement("div");
    node.textContent =
      "TEST FIXTURE — MOCKED CORE — NOT LIVE ACTIVITY OR ACCEPTANCE";
    node.setAttribute("style", style);
    document.body.prepend(node);
    document.body.style.paddingTop = "28px";
  }, banner);
}

const layoutChecks = [];

/**
 * Record the rendered page width and every element that visually escapes the
 * viewport. Body overflow is clipped by the shell, so document scroll width
 * alone would not catch a clipped Campaign table or page action.
 */
async function layoutReport(page) {
  return page.evaluate(() => {
    const viewport = window.innerWidth;
    const offenders = [];
    for (const element of document.querySelectorAll("body *")) {
      const rect = element.getBoundingClientRect();
      if (rect.width === 0 && rect.height === 0) continue;
      if (rect.right > viewport + 1 || rect.left < -1) {
        const style = window.getComputedStyle(element);
        if (style.position === "fixed" && style.zIndex === "2147483647") {
          continue;
        }
        offenders.push({
          tag: element.tagName.toLowerCase(),
          className: String(element.className).slice(0, 120),
          left: Math.round(rect.left),
          right: Math.round(rect.right),
        });
      }
    }
    return {
      viewport,
      documentScrollWidth: document.documentElement.scrollWidth,
      bodyScrollWidth: document.body.scrollWidth,
      offenders: offenders.slice(0, 20),
    };
  });
}

async function waitForLayout(page) {
  await page.evaluate(async () => {
    await document.fonts?.ready;
    await new Promise((resolvePromise) => {
      requestAnimationFrame(() => requestAnimationFrame(resolvePromise));
    });
  });
}

async function recordLayout(page, name, width) {
  await page.setViewportSize({ width, height: 1100 });
  await waitForLayout(page);
  const report = await layoutReport(page);
  layoutChecks.push({ name, ...report });
}

async function capture(page, path, width, height, name) {
  await page.setViewportSize({ width, height });
  await waitForLayout(page);
  const report = await layoutReport(page);
  layoutChecks.push({ name, ...report });
  await page.screenshot({ path, fullPage: true });
}

function assertNoLayoutEscape() {
  const reportPath = join(output, "layout-overflow-report.json");
  const failures = layoutChecks.filter(
    (check) =>
      check.documentScrollWidth > check.viewport + 1 ||
      check.bodyScrollWidth > check.viewport + 1 ||
      check.offenders.length > 0,
  );
  writeFileSync(
    reportPath,
    `${JSON.stringify(
      {
        fixture_only: true,
        note: "Mocked Core layout checks. Not product acceptance.",
        checks: layoutChecks,
        failures,
      },
      null,
      2,
    )}\n`,
  );
  if (failures.length > 0) {
    throw new Error(
      `horizontal layout escape in ${failures.length} capture(s): ${JSON.stringify(
        failures,
        null,
        2,
      )}`,
    );
  }
}

let browser;
try {
  await waitForServer();
  browser = await chromium.launch({
    executablePath,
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
  // Fixture scope: only the visual-contract read endpoints below are mocked.
  // Any other Core request must reach a real server and fail loudly instead of
  // being silently absorbed by a blanket /core-api/** handler.
  const fixturePatterns = [
    /^\/core-api\/(setup\/status|auth\/session|health|projects|execution-profiles|intake\/requests(?:\/fixture-request)?|campaigns\/campaign-1|actions|lead\/requests|provider\/sessions|office\/overview|settings\/providers)$/,
    /^\/core-api\/projects\/project-office-home\/execution-profile$/,
    /^\/core-api\/settings\/providers\/opencode-go\/(models|audit)$/,
  ];
  await context.route(
    (url) => fixturePatterns.some((pattern) => pattern.test(url.pathname)),
    mockCore,
  );
  const page = await context.newPage();

  await page.goto(`${baseUrl}/#/`);
  await page.getByRole("heading", { name: "Home" }).waitFor();
  await page.getByLabel("Your instruction to the Lead").waitFor();
  await page.getByLabel("Execution profile").selectOption("profile-balanced");
  await markFixture(page);
  await recordLayout(page, "home", 1440);
  await page.screenshot({
    path: join(output, "home-1440.png"),
    fullPage: true,
  });
  await recordLayout(page, "home", 834);
  await capture(page, join(output, "home-390.png"), 390, 1200, "home");

  await page.goto(`${baseUrl}/#/settings?tab=profiles`);
  await page.setViewportSize({ width: 1440, height: 1100 });
  await page.getByRole("heading", { name: /Execution profiles/ }).waitFor();
  await page.getByRole("button", { name: "Edit" }).first().click();
  await page.getByRole("heading", { name: "Edit Balanced" }).waitFor();
  await markFixture(page);
  await recordLayout(page, "execution-profiles", 1440);
  await page.screenshot({
    path: join(output, "execution-profiles-1440.png"),
    fullPage: true,
  });
  await recordLayout(page, "execution-profiles", 834);
  await capture(
    page,
    join(output, "execution-profiles-390.png"),
    390,
    1200,
    "execution-profiles",
  );

  await page.goto(`${baseUrl}/#/campaigns/campaign-1?tab=budget`);
  await page.setViewportSize({ width: 1440, height: 1100 });
  await page
    .getByRole("heading", {
      name: "Authorization, budget and observed usage",
    })
    .waitFor();
  await markFixture(page);
  await recordLayout(page, "campaign-detail", 1440);
  await page.screenshot({
    path: join(output, "campaign-detail-1440.png"),
    fullPage: true,
  });
  await recordLayout(page, "campaign-detail", 834);
  await capture(
    page,
    join(output, "campaign-detail-390.png"),
    390,
    1200,
    "campaign-detail",
  );

  await page.goto(`${baseUrl}/#/requests/fixture-request`);
  await page.setViewportSize({ width: 1440, height: 1100 });
  await page
    .getByRole("heading", {
      name: "Add a CSV export endpoint to the reporting API",
    })
    .waitFor();
  await markFixture(page);
  await recordLayout(page, "request-campaign-v2", 1440);
  await page.screenshot({
    path: join(output, "request-campaign-v2-1440.png"),
    fullPage: true,
  });
  await recordLayout(page, "request-campaign-v2", 834);
  await capture(
    page,
    join(output, "request-campaign-v2-390.png"),
    390,
    1200,
    "request-campaign-v2",
  );

  assertNoLayoutEscape();
  console.log(JSON.stringify({ ok: true, fixture_only: true, output }));
} finally {
  if (browser) await browser.close();
  vite.kill("SIGTERM");
}
