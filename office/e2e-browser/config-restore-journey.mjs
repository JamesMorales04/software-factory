// Real config export -> fresh state -> validate/import -> Office browser E2E.
//
// Uses the real Rust Core, the root `./factory config ...` CLI and a real
// Chromium browser. The provider probe uses a local deterministic HTTP fake so
// no live provider inference or secret is ever contacted or logged.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:http";
import { createServer as createTcpServer } from "node:net";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { chromium } from "playwright-core";

const root = resolve(import.meta.dirname, "../..");
const targetDir = process.env.CARGO_TARGET_DIR || join(root, "target");
const coreBin =
  process.env.FACTORY_CORE_BIN || join(targetDir, "debug", "factory-core");
const tempBase = process.env.FACTORY_E2E_TMP_BASE?.trim() || "/tmp";
mkdirSync(tempBase, { recursive: true });
const temp = mkdtempSync(join(tempBase, "factory-config-restore-e2e-"));
const projectsRoot = join(temp, "projects");
mkdirSync(projectsRoot, { recursive: true });
const repository = join(projectsRoot, "restored-repository");
const sourceDatabase = join(temp, "source", "factory.sqlite");
const freshDatabase = join(temp, "fresh-volume", "factory.sqlite");
mkdirSync(join(temp, "source"), { recursive: true });
mkdirSync(join(temp, "fresh-volume"), { recursive: true });
const exportedFile = join(temp, "factory.local.json");
const providerSecret = "restore-provider-secret-0123456789";
const fixtureProvider = "opencode";
const fixtureModel = "deepseek-v4.1-flash";
const processes = [];

function token() {
  return randomBytes(24).toString("hex");
}
function freePort() {
  return new Promise((resolvePort, reject) => {
    const server = createTcpServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const port = server.address().port;
      server.close(() => resolvePort(port));
    });
  });
}
async function waitFor(url, timeoutMs = 30000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(url, { signal: AbortSignal.timeout(500) });
      if (response.ok) return response;
    } catch {
      // retry until timeout
    }
    await new Promise((resolvePromise) => setTimeout(resolvePromise, 100));
  }
  throw new Error(`timed out waiting for ${url}`);
}
function launch(command, args, options = {}) {
  const child = spawn(command, args, {
    stdio: ["ignore", "pipe", "pipe"],
    ...options,
  });
  processes.push(child);
  child.stdout.on("data", () => {});
  child.stderr.on("data", (chunk) => process.stderr.write(chunk));
  return child;
}
async function stop(child) {
  if (child.exitCode !== null || child.signalCode !== null) return;
  const exited = new Promise((resolvePromise) =>
    child.once("exit", resolvePromise),
  );
  child.kill("SIGTERM");
  const timeout = new Promise((resolvePromise) =>
    setTimeout(() => resolvePromise("timeout"), 8000),
  );
  if ((await Promise.race([exited, timeout])) === "timeout") {
    child.kill("SIGKILL");
    await exited;
  }
}
async function runCommand(command, args, env = {}) {
  const child = spawn(command, args, {
    cwd: root,
    env: { ...process.env, ...env },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let stdout = "";
  let stderr = "";
  child.stdout.on("data", (chunk) => (stdout += chunk));
  child.stderr.on("data", (chunk) => (stderr += chunk));
  const code = await new Promise((resolvePromise) =>
    child.on("exit", resolvePromise),
  );
  return { code, stdout, stderr };
}
function git(args) {
  return new Promise((resolvePromise, reject) => {
    const child = spawn("git", ["-C", repository, ...args], {
      stdio: "ignore",
    });
    child.on("exit", (code) =>
      code === 0
        ? resolvePromise()
        : reject(new Error(`git ${args.join(" ")} failed`)),
    );
  });
}
function coreEnvironment(database, port) {
  return {
    ...process.env,
    FACTORY_DATABASE: database,
    FACTORY_BIND: `127.0.0.1:${port}`,
    FACTORY_PROJECTS_ROOT: projectsRoot,
    FACTORY_ALLOW_TEST_UPSTREAM: "1",
    FACTORY_ENABLE_AUTONOMOUS_START: "0",
    FACTORY_WORKER_BOOTSTRAP_TOKEN: token(),
    FACTORY_VERIFIER_TOKEN: token(),
    FACTORY_VERIFIER_PRINCIPAL: "verifier-restore-e2e",
    FACTORY_REVIEWER_IDENTITIES_FILE: join(temp, "reviewer-identities.json"),
    FACTORY_ATTEMPT_GRANT_KEY: token(),
    FACTORY_SUPERVISOR_CAPABILITY_KEY: token(),
  };
}
const reviewerTokenFile = join(temp, "reviewer-functional.token");
const reviewerTokenValue = token();
writeFileSync(reviewerTokenFile, reviewerTokenValue, { mode: 0o600 });
writeFileSync(
  join(temp, "reviewer-identities.json"),
  JSON.stringify([
    {
      principalId: "reviewer-functional-restore",
      role: "FUNCTIONAL",
      tokenFile: reviewerTokenFile,
    },
  ]),
  { mode: 0o600 },
);

async function coreApi(base, path, options = {}) {
  const response = await fetch(`${base}${path}`, {
    ...options,
    headers: {
      "content-type": "application/json",
      ...(options.headers || {}),
    },
  });
  const text = await response.text();
  let body = null;
  try {
    body = text ? JSON.parse(text) : null;
  } catch {
    body = text;
  }
  if (!response.ok) {
    throw new Error(
      `${options.method || "GET"} ${path}: ${response.status} ${text}`,
    );
  }
  return body;
}

let browser;
let probeServer;
try {
  mkdirSync(repository, { recursive: true });
  writeFileSync(
    join(repository, "Cargo.toml"),
    '[package]\nname = "restore-fixture"\nversion = "0.1.0"\nedition = "2021"\n',
  );
  mkdirSync(join(repository, "src"), { recursive: true });
  writeFileSync(join(repository, "src/lib.rs"), "pub fn fixture() {}\n");
  await git(["init", "-q"]);
  await git(["config", "user.name", "Restore E2E"]);
  await git(["config", "user.email", "restore-e2e@example.invalid"]);
  await git(["add", "."]);
  await git(["commit", "-qm", "fixture"]);

  // Deterministic loopback capability-probe responder only. No real model.
  const probePort = await freePort();
  probeServer = createServer(async (request, response) => {
    if (
      request.method !== "POST" ||
      !request.url.endsWith("/chat/completions")
    ) {
      response.writeHead(404).end();
      return;
    }
    let raw = "";
    for await (const chunk of request) raw += chunk;
    const body = JSON.parse(raw || "{}");
    const hasTool = Array.isArray(body.tools) && body.tools.length > 0;
    response.writeHead(200, { "content-type": "application/json" });
    response.end(
      JSON.stringify(
        hasTool
          ? {
              choices: [
                {
                  message: {
                    role: "assistant",
                    tool_calls: [
                      {
                        id: "restore-probe-call",
                        type: "function",
                        function: {
                          name: "factory_capability_probe",
                          arguments: '{"token":"ok"}',
                        },
                      },
                    ],
                  },
                },
              ],
              usage: {
                prompt_tokens: 10,
                completion_tokens: 5,
                total_tokens: 15,
              },
            }
          : {
              choices: [
                { message: { role: "assistant", content: '{"status":"ok"}' } },
              ],
              usage: {
                prompt_tokens: 10,
                completion_tokens: 5,
                total_tokens: 15,
              },
            },
      ),
    );
  });
  await new Promise((resolvePromise) =>
    probeServer.listen(probePort, "127.0.0.1", resolvePromise),
  );

  const sourcePort = await freePort();
  const sourceUrl = `http://127.0.0.1:${sourcePort}`;
  const sourceCore = launch(coreBin, [], {
    cwd: temp,
    env: coreEnvironment(sourceDatabase, sourcePort),
  });
  await waitFor(`${sourceUrl}/health`);

  const project = await coreApi(sourceUrl, "/projects", {
    method: "POST",
    body: JSON.stringify({
      repository,
      name: "Restored Fixture",
      idempotency_key: "restore-project-key",
    }),
  });
  const projectConfig = await coreApi(
    sourceUrl,
    `/projects/${project.id}/config`,
    {
      method: "PUT",
      body: JSON.stringify({
        expectedRevision: 1,
        allowedPaths: ["src"],
        capabilities: ["repository-edit", "generic-toolchain"],
        qualityProfile: {
          requiredKinds: ["build", "test", "functional", "negative"],
          requiredTags: [],
        },
        licensePolicy: {
          allowed: ["MIT", "Apache-2.0", "BSD-3-Clause"],
          denied: ["GPL-3.0-only"],
          allowUnfree: false,
        },
        documentationBaseline: "minimal",
        active: true,
      }),
    },
  );
  await coreApi(sourceUrl, `/projects/${project.id}/autonomy-charter`, {
    method: "POST",
    body: JSON.stringify({
      scope_summary: "Restored bounded autonomy",
      excluded_paths: ["generated"],
      budgets: {
        max_cost_micros: 2_500_000,
        max_wall_clock_secs: 900,
        max_repair_cycles: 4,
        max_tool_installs: 2,
      },
      allowed_external_effects: ["open_pr"],
      reserved_actions: ["merge_protected_branch", "deployment"],
    }),
  });
  await coreApi(sourceUrl, `/settings/providers/${fixtureProvider}`, {
    method: "PUT",
    body: JSON.stringify({
      adapter: "openai-chat-completions",
      model: fixtureModel,
      baseUrl: `http://127.0.0.1:${probePort}/v1`,
      credential: providerSecret,
      enabled: true,
      isDefault: true,
    }),
  });
  await coreApi(sourceUrl, "/settings/runtime", {
    method: "PUT",
    body: JSON.stringify({
      semanticReviewEnabled: true,
      progress: {
        enabled: true,
        identicalFailureThreshold: 2,
        noDeltaThreshold: 3,
        action: "DIAGNOSE",
      },
    }),
  });
  const role = {
    provider: fixtureProvider,
    model: fixtureModel,
    reasoning: "medium",
  };
  const profile = await coreApi(sourceUrl, "/execution-profiles", {
    method: "POST",
    body: JSON.stringify({
      name: "Restored Balanced",
      description: "Portable configuration restore profile",
      category: "BALANCED",
      roles: { lead: role, implementer: role, semanticReviewer: role },
      operations: {
        modelRequestTimeoutSecs: 60,
        toolCallTimeoutSecs: 60,
        maxRequestBytes: 1048576,
        maxResponseBytes: 1048576,
        maxGenerationTokens: 8192,
        maxInFlightOperations: 1,
      },
      progress: {
        enabled: true,
        identicalFailureThreshold: 2,
        noDeltaThreshold: 3,
        action: "DIAGNOSE",
      },
      auto_start: { enabled: true, risk_classes: ["R0"] },
    }),
  });
  await coreApi(sourceUrl, `/execution-profiles/${profile.id}/default`, {
    method: "POST",
    body: JSON.stringify({ scope: "global" }),
  });
  await coreApi(sourceUrl, `/projects/${project.id}/execution-policy`, {
    method: "POST",
    body: JSON.stringify({
      execution_profile_id: profile.id,
      expected_revision: profile.revision,
      expected_revision_hash: profile.contentHash,
      project_config_hash: projectConfig.configHash,
      acknowledge: true,
      idempotency_key: "restore-execution-policy-grant",
    }),
  });
  const probe = await coreApi(
    sourceUrl,
    "/agent-roles/model-capabilities/probe",
    {
      method: "POST",
      body: JSON.stringify({ provider: fixtureProvider, model: fixtureModel }),
    },
  );
  assert.ok(probe.capability, "probe verified capability");
  const plannerView = await coreApi(sourceUrl, "/agent-roles/planner");
  const plannerRoute = await coreApi(sourceUrl, "/agent-roles/planner", {
    method: "PUT",
    body: JSON.stringify({
      expectedRevision: plannerView.revision,
      route: {
        enabled: true,
        provider: fixtureProvider,
        model: fixtureModel,
        baseUrl: "",
        thinking: "medium",
        maxInputTokens: 90000,
        maxOutputTokens: 16384,
        timeoutSeconds: 300,
        maxRetries: 0,
        maxConcurrency: 1,
        fallbackPolicy: "FAIL_CLOSED",
        fallback: null,
      },
    }),
  });
  assert.equal(
    plannerRoute.executable,
    true,
    "source planner route executable",
  );

  // Durable work state in the source volume. It must NOT enter the portable
  // config export and must NOT be restored into the fresh volume.
  const workObjective = "Work-state canary that must not be restored by config";
  const workRequest = await coreApi(sourceUrl, "/intake/requests", {
    method: "POST",
    body: JSON.stringify({
      project_id: project.id,
      objective: workObjective,
      execution_profile_id: profile.id,
      idempotency_key: "restore-work-state-request",
    }),
  });
  const sourceEvents = await coreApi(sourceUrl, "/events?limit=200");
  assert.ok(
    sourceEvents.events.some(
      (event) => event.kind === "intake.request_created",
    ),
    "source work-state event exists",
  );

  // Export through the real root CLI to a real 0600 file.
  const exported = await runCommand(
    "./factory",
    ["config", "export", exportedFile],
    {
      FACTORY_CORE_URL: sourceUrl,
    },
  );
  assert.equal(exported.code, 0, `factory config export: ${exported.stderr}`);
  assert.ok(
    !exported.stdout.includes(providerSecret),
    "export CLI never logs secret",
  );
  assert.ok(
    !exported.stderr.includes(providerSecret),
    "export stderr never logs secret",
  );
  const exportedMode = statSync(exportedFile).mode & 0o777;
  assert.equal(exportedMode, 0o600, "exported portable config mode is 0600");
  const exportedBytes = readFileSync(exportedFile);
  const exportedText = exportedBytes.toString("utf8");
  const exportedSha = createHash("sha256").update(exportedBytes).digest("hex");
  const exportedJson = JSON.parse(exportedText);
  assert.equal(exportedJson.schemaVersion, 1);
  assert.ok(
    exportedText.includes(providerSecret),
    "portable file carries local secret",
  );
  assert.ok(
    !exportedText.includes(workRequest.id),
    "work request id is not exported",
  );
  assert.ok(
    !exportedText.includes(workObjective),
    "work objective is not exported",
  );
  assert.equal(exportedJson.projects.length, 1);

  // Wipe runtime state: stop source Core and use a completely fresh database
  // file/volume. The repository exists on disk but no DB state is carried over.
  await stop(sourceCore);
  const freshPort = await freePort();
  const freshUrl = `http://127.0.0.1:${freshPort}`;
  const freshCore = launch(coreBin, [], {
    cwd: temp,
    env: coreEnvironment(freshDatabase, freshPort),
  });
  await waitFor(`${freshUrl}/health`);
  assert.deepEqual(await coreApi(freshUrl, "/projects"), []);
  assert.deepEqual(await coreApi(freshUrl, "/intake/requests?limit=100"), []);

  // Validate through the CLI: typed result, no mutation, no secret output.
  const validated = await runCommand(
    "./factory",
    ["config", "validate", exportedFile],
    {
      FACTORY_CORE_URL: freshUrl,
    },
  );
  assert.equal(
    validated.code,
    0,
    `factory config validate: ${validated.stderr}`,
  );
  assert.ok(
    !validated.stdout.includes(providerSecret),
    "validate never logs secret",
  );
  assert.ok(
    !validated.stderr.includes(providerSecret),
    "validate stderr never logs secret",
  );
  const validatedJson = JSON.parse(validated.stdout);
  assert.equal(validatedJson.valid, true);
  assert.equal(validatedJson.summary.projects, 1);
  assert.deepEqual(
    await coreApi(freshUrl, "/projects"),
    [],
    "validate must not mutate",
  );
  assert.equal(statSync(exportedFile).mode & 0o777, 0o600);

  // Import through the real CLI on the fresh volume.
  const imported = await runCommand(
    "./factory",
    ["config", "import", exportedFile],
    {
      FACTORY_CORE_URL: freshUrl,
    },
  );
  assert.equal(imported.code, 0, `factory config import: ${imported.stderr}`);
  assert.ok(
    !imported.stdout.includes(providerSecret),
    "import never logs secret",
  );
  assert.ok(
    !imported.stderr.includes(providerSecret),
    "import stderr never logs secret",
  );
  const importedJson = JSON.parse(imported.stdout);
  assert.equal(importedJson.imported, true);
  assert.equal(importedJson.contentSha256, exportedSha);
  assert.equal(importedJson.summary.providers, 1);
  assert.equal(importedJson.summary.projects, 1);
  assert.ok(importedJson.summary.agentRoles >= 1, "agent roles restored");

  // Restored configuration is readable through the real Core API and secrets
  // remain redacted in browser/API projections.
  const restoredProjects = await coreApi(freshUrl, "/projects");
  assert.equal(restoredProjects.length, 1);
  assert.equal(restoredProjects[0].id, project.id);
  assert.equal(restoredProjects[0].name, "Restored Fixture");
  const restoredConfig = await coreApi(
    freshUrl,
    `/projects/${project.id}/config`,
  );
  assert.deepEqual(restoredConfig.allowedPaths, ["src"]);
  assert.deepEqual(restoredConfig.capabilities, [
    "repository-edit",
    "generic-toolchain",
  ]);
  assert.deepEqual(restoredConfig.qualityProfile.requiredKinds, [
    "build",
    "test",
    "functional",
    "negative",
  ]);
  assert.equal(restoredConfig.documentationBaseline, "minimal");
  const restoredCharter = await coreApi(
    freshUrl,
    `/projects/${project.id}/autonomy-charter`,
  );
  assert.equal(restoredCharter.scopeSummary, "Restored bounded autonomy");
  assert.equal(restoredCharter.budgets.maxRepairCycles, 4);
  assert.equal(restoredCharter.budgets.maxCostMicros, 2_500_000);
  assert.deepEqual(restoredCharter.reservedActions, [
    "merge_protected_branch",
    "deployment",
  ]);
  const providers = await coreApi(freshUrl, "/settings/providers");
  assert.ok(
    providers.providers.some(
      (entry) =>
        entry.provider === fixtureProvider &&
        entry.enabled === true &&
        entry.isDefault === true,
    ),
    "provider restored and enabled as default",
  );
  const providersText = JSON.stringify(providers);
  assert.ok(
    !providersText.includes(providerSecret),
    "API never returns secret",
  );
  const runtime = await coreApi(freshUrl, "/settings/runtime");
  assert.equal(runtime.semanticReviewEnabled, true);
  assert.equal(runtime.progress.identicalFailureThreshold, 2);
  assert.equal(runtime.progress.noDeltaThreshold, 3);
  const profiles = await coreApi(freshUrl, "/execution-profiles");
  const restoredProfile = profiles.profiles.find(
    (entry) => entry.id === profile.id,
  );
  assert.ok(restoredProfile, "execution profile restored");
  assert.equal(restoredProfile.name, "Restored Balanced");
  assert.equal(restoredProfile.executable, true);
  const plannerRestored = await coreApi(freshUrl, "/agent-roles/planner");
  assert.equal(plannerRestored.effectiveRoute.provider, fixtureProvider);
  assert.equal(plannerRestored.effectiveRoute.model, fixtureModel);
  assert.equal(plannerRestored.configuredRoute.enabled, true);
  assert.equal(plannerRestored.configuredRoute.provider, fixtureProvider);
  assert.equal(plannerRestored.configuredRoute.model, fixtureModel);
  // Capability verification is separate probe evidence, not secret config.
  // The restored provider + role route can be verified again on the fresh volume.
  const reprobed = await coreApi(
    freshUrl,
    "/agent-roles/model-capabilities/probe",
    {
      method: "POST",
      body: JSON.stringify({ provider: fixtureProvider, model: fixtureModel }),
    },
  );
  assert.ok(
    reprobed.capability,
    "restored provider supports capability reprobe",
  );
  const plannerReady = await coreApi(freshUrl, "/agent-roles/planner");
  assert.equal(plannerReady.executable, true);

  // Work state is explicitly absent from the fresh volume.
  assert.deepEqual(await coreApi(freshUrl, "/intake/requests?limit=100"), []);
  const missingRequest = await fetch(
    `${freshUrl}/intake/requests/${workRequest.id}`,
  );
  assert.equal(missingRequest.status, 404);
  assert.deepEqual(await coreApi(freshUrl, "/campaigns"), []);
  const freshEvents = await coreApi(freshUrl, "/events?limit=200");
  assert.ok(
    freshEvents.events.some((event) => event.kind === "config.imported"),
    "import audit event present",
  );
  assert.ok(
    !freshEvents.events.some((event) =>
      [
        "intake.request_created",
        "lead.request_created",
        "project.registered",
      ].includes(event.kind),
    ),
    "work-state events are not restored",
  );
  assert.ok(
    !freshEvents.events.some((event) => event.subject_id === workRequest.id),
    "old request work state is absent",
  );

  // Real browser/Office verifies restored config from the fresh Core.
  const vitePort = await freePort();
  const vite = launch(
    join(root, "office/node_modules/.bin/vite"),
    ["--host", "127.0.0.1", "--port", String(vitePort), "--strictPort"],
    {
      cwd: join(root, "office"),
      env: { ...process.env, FACTORY_CORE_URL: freshUrl },
    },
  );
  const viteUrl = `http://127.0.0.1:${vitePort}`;
  await waitFor(viteUrl);
  const executablePath =
    process.env.CHROMIUM_EXE ||
    (() => {
      const base = join(homedir(), ".cache/ms-playwright");
      for (const name of ["chromium-1248", "chromium-1247", "chromium-1234"]) {
        const path = join(base, name, "chrome-linux64/chrome");
        try {
          if (statSync(path).isFile()) return path;
        } catch {
          // try next
        }
      }
      throw new Error("no Chromium executable found");
    })();
  browser = await chromium.launch({
    headless: true,
    executablePath,
    ...(process.env.FACTORY_BROWSER_NO_SANDBOX === "1"
      ? { args: ["--no-sandbox", "--disable-dev-shm-usage"] }
      : {}),
  });
  const page = await browser.newPage();
  const pageErrors = [];
  page.on("pageerror", (error) => pageErrors.push(String(error)));
  await page.goto(`${viteUrl}/#/projects`);
  await page.getByRole("heading", { name: "Projects", level: 1 }).waitFor();
  await page.getByText("Restored Fixture").first().waitFor({ timeout: 30000 });
  await page.getByRole("link", { name: "Restored Fixture" }).first().click();
  await page
    .getByRole("button", { name: "Save configuration" })
    .waitFor({ timeout: 30000 });
  const projectBody = await page.locator("body").innerText();
  assert.ok(projectBody.includes("Restored Fixture"));
  assert.ok(projectBody.includes("Restored bounded autonomy"));
  assert.ok(projectBody.includes("merge_protected_branch"));
  assert.ok(projectBody.includes("src"));
  await page.goto(`${viteUrl}/#/settings`);
  await page.getByRole("heading", { name: "Settings", level: 1 }).waitFor();
  await page.waitForTimeout(800);
  const settingsBody = await page.locator("body").innerText();
  assert.ok(
    settingsBody.includes(fixtureProvider) || settingsBody.includes("opencode"),
    "restored provider appears in Settings",
  );
  assert.ok(
    !settingsBody.includes(providerSecret),
    "secret never rendered in browser",
  );
  assert.equal(page.url().includes("/settings"), true);
  assert.deepEqual(pageErrors, []);

  const report = {
    ok: true,
    sourceProjectId: project.id,
    profileId: profile.id,
    exportedFileMode: "0600",
    exportedSha256: exportedSha,
    workStateRequestId: workRequest.id,
    workStateRestored: false,
    validated: true,
    imported: true,
    restored: {
      project: true,
      projectConfig: true,
      autonomyCharter: true,
      provider: true,
      profile: true,
      plannerAgentRole: true,
      runtimeProgress: true,
    },
    browser: {
      projects: true,
      projectDetail: true,
      settings: true,
      secretRedacted: true,
    },
    secretsLogged: false,
    network: "NO_EXTERNAL_NETWORK",
  };
  console.log(JSON.stringify(report));
  if (process.env.FACTORY_BROWSER_ARTIFACTS) {
    mkdirSync(process.env.FACTORY_BROWSER_ARTIFACTS, { recursive: true });
    writeFileSync(
      join(process.env.FACTORY_BROWSER_ARTIFACTS, "config-restore-report.json"),
      `${JSON.stringify(report, null, 2)}\n`,
    );
  }
  await stop(freshCore);
  await stop(vite);
} finally {
  if (browser) await browser.close().catch(() => {});
  if (probeServer) probeServer.close();
  for (const child of processes.reverse()) {
    try {
      child.kill("SIGKILL");
    } catch {
      // already exited
    }
  }
  rmSync(temp, { recursive: true, force: true });
}
