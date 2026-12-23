// Real Chromium journey for the unified intake path.
//
// Starts the real Rust Core with a local OpenAI-compatible fake model gateway.
// The model response is deterministic test data, not live inference. Core,
// authorization, freezing, autonomous preparation, SQLite and the browser are real.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  rmSync,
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
const workerBin =
  process.env.FACTORY_WORKER_BIN || join(targetDir, "debug", "factory-worker");
const supervisorBin =
  process.env.FACTORY_SUPERVISOR_BIN ||
  join(targetDir, "debug", "factory-supervisor");
const verifierBin =
  process.env.FACTORY_VERIFIER_BIN ||
  join(targetDir, "debug", "factory-verifier");
const reviewerBin =
  process.env.FACTORY_REVIEWER_BIN ||
  join(targetDir, "debug", "factory-reviewer");
const fixtureProviderBin =
  process.env.FACTORY_FIXTURE_PROVIDER_BIN ||
  join(targetDir, "debug", "factory-fixture-provider");
const w8 = process.env.FACTORY_W8_JOURNEY === "1";
const full = process.env.FACTORY_INTAKE_FULL === "1" || w8;
const live = process.env.FACTORY_LIVE_PROVIDER === "1";
const token = () => randomBytes(32).toString("hex");
const bootstrap = token();
const verifier = token();
const supervisorToken = token();
const attemptGrantKey = token();
const supervisorCapabilityKey = token();
const workerId = "intake-full-worker";
const verifierPrincipal = "verifier-intake-full";
// Create an owned, isolated directory. A fixed shared base such as
// /tmp/opencode can be root-owned in CI images, and os.tmpdir() may resolve to
// such a mount through TMPDIR, so default to the writable container /tmp and
// allocate atomically. FACTORY_E2E_TMP_BASE still overrides the base.
const tempBase = process.env.FACTORY_E2E_TMP_BASE?.trim() || "/tmp";
mkdirSync(tempBase, { recursive: true });
const temp = mkdtempSync(join(tempBase, "factory-intake-e2e-"));
const repository = join(temp, "repo");
const database = join(temp, "factory.sqlite");
const supervisorWork = join(temp, "sw");
const supervisorState = join(temp, "ss");
const supervisorVolumes = join(temp, "sv");
// Keep provider sockets beneath the UNIX sun_path limit (108 bytes).
const providerSessionRoot = join(temp, "p");
const reviewerIdentitiesFile = join(temp, "reviewer-identities.json");
// Core authenticates every reviewer process as one distinct role. Configure
// the five canonical roles so the journey can run whichever frozen reviewer
// plan the bounded lane produces; production uses the same configuration.
const reviewerIdentities = [
  "FUNCTIONAL",
  "ARCHITECTURE",
  "CODE_QUALITY",
  "SECURITY",
  "TESTING",
].map((role) => {
  const tokenValue = token();
  const principalId = `reviewer-${role.toLowerCase()}-intake`;
  const tokenFile = join(temp, `reviewer-${role.toLowerCase()}.token`);
  writeFileSync(tokenFile, tokenValue, { mode: 0o600 });
  return { role, token: tokenValue, principalId, tokenFile };
});
writeFileSync(
  reviewerIdentitiesFile,
  JSON.stringify(
    reviewerIdentities.map(({ role, principalId, tokenFile }) => ({
      principalId,
      role,
      tokenFile,
    })),
  ),
  { mode: 0o600 },
);
const processes = [];

function blockedLiveConfiguration(missing) {
  console.log(
    JSON.stringify({
      ok: false,
      status: "BLOCKED",
      mode: "LIVE_PROVIDER",
      reason:
        "FACTORY_LIVE_PROVIDER=1 requires an authorized provider route and execution environment; nothing was called.",
      missing,
    }),
  );
  process.exit(2);
}

function liveProviderConfiguration() {
  if (!full) {
    blockedLiveConfiguration([
      "FACTORY_INTAKE_FULL=1 (live provider execution requires the full journey)",
    ]);
  }
  const missing = [];
  const read = (name) => {
    const value = process.env[name]?.trim();
    if (!value) missing.push(name);
    return value ?? "";
  };
  const config = {
    provider: read("FACTORY_LIVE_PROVIDER_ID"),
    model: read("FACTORY_LIVE_MODEL"),
    modelUrl: read("FACTORY_LIVE_MODEL_URL"),
    modelToken: read("FACTORY_LIVE_MODEL_TOKEN"),
    providerBaseUrl:
      process.env.FACTORY_LIVE_PROVIDER_BASE_URL?.trim() ||
      process.env.FACTORY_LIVE_MODEL_URL?.trim() ||
      "",
    providerCredential:
      process.env.FACTORY_LIVE_PROVIDER_CREDENTIAL?.trim() ||
      process.env.FACTORY_LIVE_MODEL_TOKEN?.trim() ||
      "",
    providerSandbox: read("FACTORY_PROVIDER_SANDBOX"),
  };
  if (!config.providerBaseUrl) missing.push("FACTORY_LIVE_PROVIDER_BASE_URL");
  if (!config.providerCredential) {
    missing.push("FACTORY_LIVE_PROVIDER_CREDENTIAL");
  }
  if (config.providerSandbox === "bwrap") {
    read("FACTORY_PROVIDER_BINARY");
  }
  if (missing.length > 0) blockedLiveConfiguration([...new Set(missing)]);
  return config;
}

const liveConfig = live ? liveProviderConfiguration() : null;
const provider = liveConfig?.provider ?? "opencode";
const model = liveConfig?.model ?? "deepseek-v4.1-flash";

mkdirSync(repository, { recursive: true });

function git(args) {
  const result = spawn("git", ["-C", repository, ...args], { stdio: "ignore" });
  return new Promise((resolvePromise, reject) => {
    result.on("exit", (code) =>
      code === 0
        ? resolvePromise()
        : reject(new Error(`git ${args.join(" ")} failed`)),
    );
  });
}
await git(["init", "-q"]);
await git(["config", "user.name", "Intake E2E"]);
await git(["config", "user.email", "intake-e2e@example.invalid"]);
// A bounded existing project with engineering docs and a committed
// environment. This keeps deterministic routing on DELEGATED (the work is
// bounded) while planning still has a pinned nixpkgs and lock evidence, so the
// environment review can freeze without a real Nix builder.
writeFileSync(
  join(repository, "Cargo.toml"),
  `[package]
name = "intake-e2e-fixture"
version = "0.1.0"
edition = "2021"

[dependencies]
`,
);
mkdirSync(join(repository, "src"), { recursive: true });
writeFileSync(
  join(repository, "src/main.rs"),
  `fn main() {
    println!("intake fixture");
}
`,
);
writeFileSync(
  join(repository, "README.md"),
  "# Intake E2E fixture\n\nDeterministic project used by the intake browser journey.\n",
);
writeFileSync(
  join(repository, "AGENTS.md"),
  "# Fixture guidance\n\nThis repository is test data. Do not treat it as product guidance.\n",
);
mkdirSync(join(repository, "docs"), { recursive: true });
writeFileSync(
  join(repository, "docs/architecture.md"),
  "# Architecture\n\nThe fixture is one bounded Rust binary.\n",
);
writeFileSync(
  join(repository, "flake.nix"),
  `{
  description = "Intake E2E fixture environment";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d";
  outputs = { self, nixpkgs }: { };
}
`,
);
writeFileSync(
  join(repository, "flake.lock"),
  `{
  "nodes": {
    "nixpkgs": {
      "locked": {
        "lastModified": 0,
        "narHash": "sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        "owner": "NixOS",
        "repo": "nixpkgs",
        "rev": "ac62194c3917d5f474c1a844b6fd6da2db95077d",
        "type": "github"
      },
      "original": {
        "owner": "NixOS",
        "repo": "nixpkgs",
        "type": "github"
      }
    },
    "root": { "inputs": { "nixpkgs": "nixpkgs" } }
  },
  "root": "root",
  "version": 7
}
`,
);
await git(["add", "."]);
await git(["commit", "-qm", "seed"]);

function freePort() {
  return new Promise((resolvePromise, reject) => {
    const server = createTcpServer();
    server.listen(0, "127.0.0.1", () => {
      const port = server.address().port;
      server.close(() => resolvePromise(port));
    });
    server.on("error", reject);
  });
}

async function waitFor(url, timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(url);
      if (response.ok) return;
    } catch {}
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`timed out waiting for ${url}`);
}

const corePort = await freePort();
const coreUrl = `http://127.0.0.1:${corePort}`;
const supervisorPort = full ? await freePort() : null;
const supervisorUrl = supervisorPort
  ? `http://127.0.0.1:${supervisorPort}`
  : null;
const vitePort = await freePort();
const modelPort = live ? null : await freePort();
const modelUrl = liveConfig?.modelUrl ?? `http://127.0.0.1:${modelPort}/v1`;

async function coreApi(path, options = {}) {
  const response = await fetch(`${coreUrl}${path}`, {
    ...options,
    headers: {
      "content-type": "application/json",
      ...(options.headers || {}),
    },
  });
  const text = await response.text();
  const body = text ? JSON.parse(text) : null;
  if (!response.ok) {
    throw new Error(
      `${options.method || "GET"} ${path}: ${response.status} ${text}`,
    );
  }
  return body;
}

function checks() {
  return [
    {
      id: "build",
      kind: "build",
      description: "deterministic build fixture",
      command: ["true"],
      expectExit: 0,
      timeoutSecs: 30,
    },
    {
      id: "test",
      kind: "test",
      description: "deterministic test fixture",
      command: ["true"],
      expectExit: 0,
      timeoutSecs: 30,
    },
    {
      id: "functional",
      kind: "functional",
      description: full
        ? "deterministic fixture provider content exists"
        : "deterministic functional fixture",
      command: full
        ? ["grep", "-q", "provider candidate", "src/provider.txt"]
        : ["true"],
      expectExit: 0,
      timeoutSecs: 30,
    },
    {
      id: "negative",
      kind: "negative",
      description: "deterministic negative fixture",
      command: full ? ["grep", "-q", "absent", "src/provider.txt"] : ["false"],
      expectExit: 1,
      timeoutSecs: 30,
    },
  ];
}

// Local OpenAI-compatible model endpoint. It returns deterministic assessment
// and semantic-review data with the exact identities from the prompt; it never
// calls a provider. When FACTORY_LIVE_PROVIDER=1 the journey uses the supplied
// real gateway instead and this server is not started.
let modelServer = null;
if (!live) {
  modelServer = createServer(async (request, response) => {
    if (request.method !== "POST") {
      response.writeHead(404).end();
      return;
    }
    let raw = "";
    for await (const chunk of request) raw += chunk;
    try {
      const body = JSON.parse(raw);
      const user =
        body.messages?.find((message) => message.role === "user")?.content ??
        "";
      const system =
        body.messages?.find((message) => message.role === "system")?.content ??
        "";
      // Deterministic capability-probe responses for the configured fixture
      // route. No paid provider is contacted; this only satisfies Core's
      // bounded probe protocol so the planner agent role can be verified.
      if (
        Array.isArray(body.tools) &&
        body.tools.some(
          (tool) => tool?.function?.name === "factory_capability_probe",
        )
      ) {
        response.writeHead(200, { "content-type": "application/json" });
        response.end(
          JSON.stringify({
            choices: [
              {
                message: {
                  role: "assistant",
                  content: null,
                  tool_calls: [
                    {
                      id: "fixture-probe-call",
                      type: "function",
                      function: {
                        name: "factory_capability_probe",
                        arguments: JSON.stringify({ token: "ok" }),
                      },
                    },
                  ],
                },
              },
            ],
            usage: {
              prompt_tokens: 20,
              completion_tokens: 10,
              total_tokens: 30,
            },
          }),
        );
        return;
      }
      if (system.includes("Return only the JSON object")) {
        response.writeHead(200, { "content-type": "application/json" });
        response.end(
          JSON.stringify({
            choices: [
              {
                message: { role: "assistant", content: '{"status":"ok"}' },
              },
            ],
            usage: {
              prompt_tokens: 20,
              completion_tokens: 10,
              total_tokens: 30,
            },
          }),
        );
        return;
      }
      if (system.includes("Planner consistency reviewer")) {
        response.writeHead(200, { "content-type": "application/json" });
        response.end(
          JSON.stringify({
            choices: [
              {
                message: {
                  role: "assistant",
                  content: JSON.stringify({
                    verdict: "CONSISTENT",
                    findings: [],
                    summary:
                      "Objective, PlanSummary and PLAN are consistent in deterministic fixture data.",
                  }),
                },
              },
            ],
            usage: {
              prompt_tokens: 800,
              completion_tokens: 120,
              total_tokens: 920,
            },
          }),
        );
        return;
      }
      if (system.includes("Semantic Assessor")) {
        const request = JSON.parse(user);
        assert.ok(request.objective, "semantic assessment prompt objective");
        response.writeHead(200, { "content-type": "application/json" });
        response.end(
          JSON.stringify({
            choices: [
              {
                message: {
                  role: "assistant",
                  content: JSON.stringify({
                    requestKind: "CHANGE",
                    route: "DELEGATED",
                    assurance: "STANDARD",
                    stack: {
                      languages: ["rust"],
                      packageManagers: ["cargo"],
                      buildTools: ["cargo"],
                      evidenceRefs: ["Cargo.toml"],
                      confidence: "high",
                    },
                    files: ["src/main.rs"],
                    domains: [],
                    risk: "low",
                    expectedWorkUnits: 1,
                    ambiguous: false,
                    architectureUncertainty: false,
                    crossModule: false,
                    publicContract: false,
                    dataOrSchema: false,
                    securityBoundary: false,
                    skillNeeds: [],
                    unknowns: [],
                  }),
                },
              },
            ],
            usage: {
              prompt_tokens: 500,
              completion_tokens: 200,
              total_tokens: 700,
            },
          }),
        );
        return;
      }
      if (system.includes("bounded Software Factory Planner")) {
        const request = JSON.parse(user);
        const allowedPaths = request.projectConfig?.allowedPaths ?? [];
        const firstPath = allowedPaths[0] ?? "src";
        const path = firstPath.includes(".")
          ? firstPath
          : `${firstPath.replace(/\/$/, "")}/provider.txt`;
        response.writeHead(200, { "content-type": "application/json" });
        response.end(
          JSON.stringify({
            choices: [
              {
                message: {
                  role: "assistant",
                  content: JSON.stringify({
                    units: [
                      {
                        id: "unit-1",
                        title: "Implement the bounded fixture change",
                        objective: request.objective,
                        dependsOn: [],
                        paths: [path],
                        acceptance: [
                          "The requested change is present in the frozen scope.",
                        ],
                      },
                    ],
                    assumptions: ["Deterministic fake model gateway."],
                    risks: ["The planner response is test data."],
                  }),
                },
              },
            ],
            usage: {
              prompt_tokens: 400,
              completion_tokens: 200,
              total_tokens: 600,
            },
          }),
        );
        return;
      }
      if (user.includes("EnvironmentPlan:")) {
        const raw = user.match(
          /\n\nEnvironmentPlan:\n([\s\S]*?)\n\nJSON Schema:/,
        )?.[1];
        assert.ok(raw, "environment review prompt contains the exact plan");
        const plan = JSON.parse(raw);
        response.writeHead(200, { "content-type": "application/json" });
        response.end(
          JSON.stringify({
            choices: [
              {
                message: {
                  role: "assistant",
                  content: JSON.stringify({
                    schemaVersion: 1,
                    requestId: plan.requestId,
                    actionId: plan.actionId,
                    planSha256: plan.planSha256,
                    planRevision: plan.revision,
                    riskClass: plan.riskClass,
                    decision: "APPROVE",
                    rationale:
                      "The committed fixture environment is pinned, licensed and has no blocker.",
                    constraints: [],
                  }),
                },
              },
            ],
            usage: {
              prompt_tokens: 600,
              completion_tokens: 120,
              total_tokens: 720,
            },
          }),
        );
        return;
      }
      if (system.includes("independent semantic code reviewer")) {
        const candidateCommitSha = user.match(
          /candidateCommitSha: ([0-9a-f]+)/,
        )?.[1];
        const candidateTreeSha = user.match(
          /candidateTreeSha: ([0-9a-f]+)/,
        )?.[1];
        const actionSpecSha256 = user.match(
          /actionSpecSha256: ([0-9a-f]+)/,
        )?.[1];
        assert.ok(
          candidateCommitSha && candidateTreeSha && actionSpecSha256,
          "semantic review prompt identities",
        );
        response.writeHead(200, { "content-type": "application/json" });
        response.end(
          JSON.stringify({
            choices: [
              {
                message: {
                  role: "assistant",
                  content: JSON.stringify({
                    schemaRevision: 1,
                    candidateCommitSha,
                    candidateTreeSha,
                    actionSpecSha256,
                    verdict: "approve",
                    summary:
                      "The deterministic fixture candidate satisfies the frozen objective.",
                    confidence: 90,
                    findings: [],
                  }),
                },
              },
            ],
            usage: {
              prompt_tokens: 300,
              completion_tokens: 100,
              total_tokens: 400,
            },
          }),
        );
        return;
      }
      const projectId = user.match(/Project: ([^\s.]+)/)?.[1];
      const actionId = user.match(/Action: ([^\s.]+)/)?.[1];
      const requestId = user.match(/Request: ([^\s.]+)/)?.[1];
      // The Lead prompt uses `Objective: ...\nProject: ...`.
      const objective = user.match(/Objective: ([\s\S]*?)\nProject: /)?.[1];
      assert.ok(
        projectId && actionId && requestId && objective,
        "model prompt identities",
      );
      const config = await coreApi(
        `/projects/${encodeURIComponent(projectId)}/config`,
      );
      const timeoutSecs = Number(
        user.match(/timeoutSecs must be zero or at most (\d+)/)?.[1] ?? 0,
      );
      const allChecks = checks();
      const isNegative = (check) =>
        check.kind === "negative" ||
        (Array.isArray(check.tags) && check.tags.includes("negative"));
      const acceptance = allChecks.filter((check) => !isNegative(check));
      const negative = allChecks.filter((check) => isNegative(check));
      const proposal = {
        projectId,
        actionId,
        baseRevision: config.baseCommit,
        projectConfigHash: config.configHash,
        objective,
        class: "feature",
        assumptions: ["Deterministic fake model gateway; not live inference."],
        risks: ["The model response is test data."],
        acceptanceCriteria: acceptance,
        negativeCases: negative,
        qualityProfile: config.qualityProfile,
        riskClass: "R0",
        budget: { timeoutSecs },
        route: {
          provider,
          model,
          mode: "build",
        },
        maxParallel: 1,
        workUnits: [
          {
            id: "unit-1",
            kind: "implementation",
            description: objective,
            dependsOn: [],
            allowedPaths: config.allowedPaths,
            capabilities: config.capabilities,
            acceptanceCriteria: [],
            negativeCases: [],
          },
        ],
      };
      const assessment = {
        schemaRevision: 1,
        projectId,
        actionId,
        requestId,
        evidenceRefs: ["repository-files"],
        intent: "change",
        complexity: "small",
        effortEstimate: {
          status: "estimated",
          unit: "person-hours",
          minPersonHours: 1,
          maxPersonHours: 2,
          assumptions: ["Single deterministic unit."],
          unknownReason: "",
        },
        knowledgeGaps: [],
        changeImpact: ["src"],
        validationNeeds: ["Run the frozen checks."],
        assumptions: ["Deterministic fake model gateway."],
        uncertainty: ["Not live provider inference."],
        suggestedNextAction: "Freeze and approve the plan.",
        proposal,
      };
      response.writeHead(200, { "content-type": "application/json" });
      response.end(
        JSON.stringify({
          choices: [
            {
              message: {
                role: "assistant",
                content: JSON.stringify(assessment),
              },
            },
          ],
          usage: {
            prompt_tokens: 500,
            completion_tokens: 500,
            total_tokens: 1000,
          },
        }),
      );
    } catch (error) {
      console.error("FAKE MODEL ERROR", error);
      response.writeHead(400, { "content-type": "application/json" });
      response.end(JSON.stringify({ error: String(error) }));
    }
  });
  await new Promise((resolvePromise) =>
    modelServer.listen(modelPort, "127.0.0.1", resolvePromise),
  );
}

function launch(command, args, options = {}) {
  const child = spawn(command, args, {
    stdio: ["ignore", "pipe", "pipe"],
    ...options,
  });
  processes.push(child);
  child.stdout.on("data", () => {});
  child.stderr.on("data", () => {});
  return child;
}

async function runToCompletion(command, args, options, label) {
  const child = launch(command, args, options);
  let stdout = "";
  let stderr = "";
  child.stdout.on("data", (chunk) => {
    stdout += chunk;
  });
  child.stderr.on("data", (chunk) => {
    stderr += chunk;
  });
  const code = await new Promise((resolvePromise) =>
    child.on("exit", resolvePromise),
  );
  assert.equal(
    code,
    0,
    `${label} failed with ${code}: ${stderr.slice(-4000) || stdout.slice(-4000)}`,
  );
  return { stdout, stderr };
}

async function stopProcess(child, label) {
  if (child.exitCode !== null || child.signalCode !== null) return;
  const exited = new Promise((resolvePromise) =>
    child.once("exit", resolvePromise),
  );
  child.kill("SIGTERM");
  const timeout = new Promise((resolvePromise) =>
    setTimeout(() => resolvePromise("timeout"), 10_000),
  );
  if ((await Promise.race([exited, timeout])) === "timeout") {
    child.kill("SIGKILL");
    await exited;
    console.error(`${label} required SIGKILL after SIGTERM timeout`);
  }
}

function gitOutput(args) {
  const child = spawn("git", ["-C", repository, ...args], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  let stdout = "";
  let stderr = "";
  child.stdout.on("data", (chunk) => {
    stdout += chunk;
  });
  child.stderr.on("data", (chunk) => {
    stderr += chunk;
  });
  return new Promise((resolvePromise, reject) => {
    child.on("exit", (code) =>
      code === 0
        ? resolvePromise(stdout.trim())
        : reject(new Error(`git ${args.join(" ")} failed: ${stderr.trim()}`)),
    );
  });
}

async function waitForValue(load, accept, label, timeoutMs = 30_000) {
  const deadline = Date.now() + timeoutMs;
  let last;
  while (Date.now() < deadline) {
    try {
      last = await load();
      if (accept(last)) return last;
    } catch (error) {
      last = error;
    }
    await new Promise((resolvePromise) => setTimeout(resolvePromise, 150));
  }
  throw new Error(
    `${label} did not reach the expected state: ${JSON.stringify(last)}`,
  );
}

function coreEnvironment() {
  return {
    ...process.env,
    FACTORY_DATABASE: database,
    FACTORY_PROVIDER_KIND: live ? "openai-chat-completions" : "fixture",
    FACTORY_BIND: `127.0.0.1:${corePort}`,
    FACTORY_ATTEMPT_GRANT_KEY: attemptGrantKey,
    FACTORY_WORKER_BOOTSTRAP_TOKEN: bootstrap,
    FACTORY_VERIFIER_TOKEN: verifier,
    FACTORY_VERIFIER_PRINCIPAL: verifierPrincipal,
    FACTORY_REVIEWER_IDENTITIES_FILE: reviewerIdentitiesFile,
    FACTORY_ENVIRONMENT_TEST_BUILDER: "1",
    // The single AUTONOMOUS lane binds the real compiled/frozen environment;
    // the test-support ActionSpec placeholder is explicitly disabled so the
    // lane never inherits a host value or needs a test-only cleanup call.
    FACTORY_TEST_ENVIRONMENT_BINDING: "0",
    // Managed project registration is permitted only inside the operator
    // approved root. The fixture repository lives under this temp root.
    FACTORY_PROJECTS_ROOT: process.env.FACTORY_PROJECTS_ROOT?.trim() || temp,
    FACTORY_MODEL_URL: modelUrl,
    FACTORY_MODEL_TOKEN:
      liveConfig?.modelToken ?? "fake-model-token-0123456789abcdef",
    FACTORY_MODEL_PROVIDER: provider,
    FACTORY_MODEL_NAME: model,
    FACTORY_MODEL_TIMEOUT_SECS: "30",
    ...(live ? {} : { FACTORY_ALLOW_TEST_UPSTREAM: "1" }),
    FACTORY_ENABLE_AUTONOMOUS_START: "1",
    FACTORY_LEAD_FIXTURE_ASSESSOR: "0",
  };
}

function startCoreProcess() {
  const child = launch(coreBin, [], { cwd: temp, env: coreEnvironment() });
  child.stderr.on("data", (chunk) => process.stderr.write(chunk));
  return child;
}

function workerEnvironment() {
  const env = {
    ...process.env,
    FACTORY_CORE_URL: coreUrl,
    FACTORY_WORKER_BOOTSTRAP_TOKEN: bootstrap,
    FACTORY_WORKER_ID: workerId,
    FACTORY_WORKER_REGISTRATION_KEY: "intake-full-registration",
    FACTORY_SUPERVISOR_URL: supervisorUrl,
    FACTORY_SUPERVISOR_TOKEN: supervisorToken,
    FACTORY_WORKER_FIXTURE_IMAGE: "test/image:1",
    FACTORY_WORKER_ONCE: "1",
  };
  if (!live) {
    Object.assign(env, {
      FACTORY_PROVIDER_SANDBOX: "bwrap",
      FACTORY_PROVIDER_BINARY: fixtureProviderBin,
      FACTORY_PROVIDER_SESSION_ROOT: providerSessionRoot,
      FACTORY_PROVIDER_KEEP_SESSION: "1",
    });
  }
  return env;
}

let browser;
try {
  let core = startCoreProcess();
  await waitFor(`${coreUrl}/health`);
  assert.equal(core.exitCode, null);

  const vite = launch(
    join(root, "office/node_modules/.bin/vite"),
    ["--host", "127.0.0.1", "--port", String(vitePort), "--strictPort"],
    {
      cwd: join(root, "office"),
      env: { ...process.env, FACTORY_CORE_URL: coreUrl },
    },
  );
  vite.stderr.on("data", (chunk) => process.stderr.write(chunk));
  const viteUrl = `http://127.0.0.1:${vitePort}`;
  await waitFor(viteUrl);

  const executablePath =
    process.env.CHROMIUM_EXE ||
    (() => {
      const base = join(homedir(), ".cache/ms-playwright");
      const candidates = readdirSync(base).filter((name) =>
        name.startsWith("chromium-"),
      );
      for (const name of candidates.reverse()) {
        const path = join(base, name, "chrome-linux64/chrome");
        try {
          readdirSync(join(base, name));
        } catch {
          continue;
        }
        return path;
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
  const consoleErrors = [];
  const pageErrors = [];
  page.on("console", (message) => {
    if (message.type() === "error") consoleErrors.push(message.text());
  });
  page.on("pageerror", (error) => pageErrors.push(String(error)));

  await page.goto(viteUrl);
  await page.getByRole("heading", { name: "Home", level: 1 }).waitFor();

  let project;
  if (w8) {
    // Project creation and configuration are real operator UI steps. Only the
    // deterministic provider/profile test setup below uses the API.
    await page.goto(`${viteUrl}/#/projects`);
    await page.getByRole("heading", { name: "Projects", level: 1 }).waitFor();
    await page.getByRole("tab", { name: "Public Git URL" }).click();
    await page.getByTestId("project-repository").fill(repository);
    await page.getByRole("button", { name: "Register Project" }).click();
    await page.waitForURL(/#\/projects\/[^/?]+/);
    const projectId = decodeURIComponent(
      page.url().match(/#\/projects\/([^/?]+)/)?.[1] ?? "",
    );
    assert.ok(projectId, "UI registered Project id");
    await page.getByRole("button", { name: "Save configuration" }).waitFor();
    await page.getByLabel("Allowed paths", { exact: true }).fill("src");
    await page
      .getByLabel("Capabilities", { exact: true })
      .fill("repository-edit, generic-toolchain");
    await page
      .getByLabel("Required check kinds", { exact: true })
      .fill("build, test, functional, negative");
    await page.getByRole("button", { name: "Save configuration" }).click();
    await page.getByText("Project configuration saved.").waitFor();
    project = { id: projectId };
  } else {
    project = await coreApi("/projects", {
      method: "POST",
      body: JSON.stringify({
        repository,
        idempotency_key: "intake-e2e-project",
      }),
    });
    await coreApi(`/projects/${project.id}/config`, {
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
          denied: [],
          allowUnfree: false,
        },
        active: true,
      }),
    });
  }
  // The fixture route is a non-subscription OpenAI-compatible connection;
  // live mode uses the explicitly supplied provider route.
  const leadModel = model;
  const leadProvider = provider;
  await coreApi(`/settings/providers/${encodeURIComponent(provider)}`, {
    method: "PUT",
    body: JSON.stringify({
      adapter: "openai-chat-completions",
      model,
      baseUrl: liveConfig?.providerBaseUrl ?? modelUrl,
      credential:
        liveConfig?.providerCredential ?? "fake-provider-credential-0123456789",
      enabled: true,
      isDefault: true,
    }),
  });
  const configuredProviders = await coreApi("/settings/providers");
  assert.ok(
    configuredProviders.providers.some(
      (entry) => entry.provider === provider && entry.enabled,
    ),
    "the fixture provider connection must be enabled",
  );
  if (full) {
    await coreApi("/settings/runtime", {
      method: "PUT",
      body: JSON.stringify({
        semanticReviewEnabled: true,
      }),
    });
  }
  const role = {
    provider,
    model,
    reasoning: "medium",
  };
  const leadRole = { ...role, provider: leadProvider, model: leadModel };
  const profile = await coreApi("/execution-profiles", {
    method: "POST",
    body: JSON.stringify({
      name: "Intake E2E Balanced",
      description: "Deterministic intake journey profile",
      category: "BALANCED",
      roles: {
        lead: leadRole,
        implementer: role,
        semanticReviewer: role,
      },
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
        noDeltaThreshold: 2,
        action: "DIAGNOSE",
      },
      auto_start: { enabled: true, risk_classes: ["R0"] },
    }),
  });
  await coreApi(`/execution-profiles/${profile.id}/default`, {
    method: "POST",
    body: JSON.stringify({ scope: "global" }),
  });
  assert.equal(
    profile.executable,
    true,
    "profile must be executable for the fake default route",
  );

  if (w8) {
    // Verify the seeded capability for the fixture route with Core's bounded
    // probe protocol, then configure the existing planner agent role/route.
    const probe = await coreApi("/agent-roles/model-capabilities/probe", {
      method: "POST",
      body: JSON.stringify({ provider, model }),
    });
    assert.ok(probe.capability, "capability probe returned the verified route");
    const plannerRole = await coreApi("/agent-roles/planner");
    const plannerRoute = await coreApi("/agent-roles/planner", {
      method: "PUT",
      body: JSON.stringify({
        expectedRevision: plannerRole.revision,
        route: {
          enabled: true,
          provider,
          model,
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
      "planner role route executable",
    );
  }

  if (w8) {
    await page.goto(`${viteUrl}/#/`);
  } else {
    await page.reload();
  }
  await page.getByRole("heading", { name: "Home", level: 1 }).waitFor();
  await page.getByLabel("Project", { exact: true }).selectOption(project.id);
  await page
    .getByLabel("Execution profile", { exact: true })
    .selectOption(profile.id);
  const objective = w8
    ? "Add a deterministic CSV export endpoint and deliver the bounded fixture change."
    : "Add a deterministic CSV export endpoint and cover it with tests.";
  await page.getByLabel("Your instruction to the Lead").fill(objective);
  await page.getByRole("button", { name: "Send to Lead" }).click();
  await page
    .getByRole("heading", { name: "Confirm autonomous execution" })
    .waitFor();
  await page
    .getByLabel(/I confirm autonomous execution for this Project and profile/)
    .check();
  await page.getByRole("button", { name: "Confirm and send" }).click();
  try {
    await page.waitForURL(/#\/requests\//);
  } catch (error) {
    console.error(
      "HOME POLICY SETUP PAGE",
      await page.locator("body").innerText(),
    );
    throw error;
  }
  const requestId = page.url().match(/#\/requests\/([^/?]+)/)?.[1];
  assert.ok(requestId, "request id in URL");

  const intake = await coreApi(
    `/intake/requests/${encodeURIComponent(requestId)}`,
  );
  assert.ok(intake.leadRequestId, "Lead request id");

  if (live) {
    const now = Date.now();
    const admission = await coreApi(
      `/intake/requests/${encodeURIComponent(requestId)}/subscription-admission`,
      {
        method: "POST",
        body: JSON.stringify({
          assumption_id: `wave3-live-${requestId}`,
          confirmed_by: "Product Owner",
          confirmed_at_ms: now,
          valid_until_ms: now + 24 * 60 * 60 * 1000,
          extra_usage_disabled: true,
          statement:
            "Product Owner confirms provider Extra Usage is disabled in the console",
          test_profile_id: "wave3-real-model-2026-11",
          idempotency_key: `wave3-live-admission-${requestId}`,
        }),
      },
    );
    assert.ok(admission.admissionId, "subscription admission id");
  }

  let w8Result = null;
  if (w8) {
    await page.goto(`${viteUrl}/#/requests/${encodeURIComponent(requestId)}`);
    await page.getByRole("heading", { name: objective }).waitFor();
    await page
      .getByText("Blocked", { exact: true })
      .first()
      .waitFor({ timeout: 120_000 })
      .catch(() => {});
    const prepareSummary = page.getByRole("button", {
      name: "Prepare plan summary",
    });
    await prepareSummary.waitFor({ timeout: 120_000 });
    await prepareSummary.click();
    await page.getByText("Plan summary saved.").waitFor({ timeout: 60_000 });
    const summary = await coreApi(
      `/agentic/requests/${encodeURIComponent(requestId)}/plan-summary`,
    );
    assert.equal(
      summary.digest.length,
      64,
      "PlanSummary persisted with digest",
    );

    const runConsistency = page.getByRole("button", {
      name: "Run Planner consistency review",
    });
    await runConsistency.waitFor({ timeout: 60_000 });
    await runConsistency.click();
    await page
      .getByText("Planner consistency review recorded.")
      .waitFor({ timeout: 60_000 });
    const consistency = await waitForValue(
      () =>
        coreApi(
          `/agentic/requests/${encodeURIComponent(requestId)}/plan-consistency-review`,
        ),
      (value) =>
        value.review?.status === "COMPLETED" &&
        value.review?.verdict === "CONSISTENT" &&
        value.review?.summaryDigest === summary.digest,
      "Planner consistency review bound to PlanSummary",
      60_000,
    );
    assert.equal(consistency.review.role, "planner");
    assert.equal(consistency.review.blockingCount, 0);
    assert.equal(consistency.review.digest.length, 64);
    await page.getByText("Consistent", { exact: true }).first().waitFor();

    // Pending exception created by the real autonomous start gate for the
    // reserved delivery objective. The Owner decides it in Decision Inbox.
    const pending = await waitForValue(
      () =>
        coreApi(
          `/autonomy-exceptions?status=PENDING&project_id=${encodeURIComponent(project.id)}`,
        ),
      (value) =>
        value.exceptions.some(
          (entry) => entry.requestId === intake.leadRequestId,
        ),
      "pending autonomy exception",
      120_000,
    );
    const pendingException = pending.exceptions.find(
      (entry) => entry.requestId === intake.leadRequestId,
    );
    assert.ok(pendingException, "request-bound pending exception");
    assert.equal(pendingException.effect, "delivery");
    assert.equal(pendingException.kind, "RESERVED_ACTION");

    // Desktop/mobile check of the real request conversation + consistency UI.
    for (const [width, height] of [
      [1440, 900],
      [834, 1112],
      [390, 844],
    ]) {
      await page.setViewportSize({ width, height });
      const overflow = await page.evaluate(
        () =>
          document.documentElement.scrollWidth -
          document.documentElement.clientWidth,
      );
      assert.ok(
        overflow <= 1,
        `request workspace overflow ${overflow}px at ${width}`,
      );
    }
    await page.setViewportSize({ width: 1440, height: 900 });

    await page.goto(`${viteUrl}/#/inbox`);
    await page
      .getByRole("heading", { name: "Decision Inbox", level: 1 })
      .waitFor();
    const exceptionsPanel = page.getByTestId("autonomy-exceptions-panel");
    await exceptionsPanel.waitFor({ timeout: 60_000 });
    const exceptionCard = exceptionsPanel.locator(
      `[data-testid="autonomy-exception-${pendingException.id}"]`,
    );
    await exceptionCard.waitFor({ timeout: 60_000 });
    for (const [width, height] of [
      [1440, 900],
      [390, 844],
    ]) {
      await page.setViewportSize({ width, height });
      const overflow = await page.evaluate(
        () =>
          document.documentElement.scrollWidth -
          document.documentElement.clientWidth,
      );
      assert.ok(
        overflow <= 1,
        `decision inbox overflow ${overflow}px at ${width}`,
      );
    }
    await page.setViewportSize({ width: 1440, height: 900 });
    await exceptionCard
      .getByLabel("Decision reason")
      .fill("Owner reviewed the exact fixture delivery exception.");
    await exceptionCard
      .getByRole("button", { name: "Approve exact exception" })
      .click();
    const approved = await waitForValue(
      () =>
        coreApi(
          `/autonomy-exceptions/${encodeURIComponent(pendingException.id)}`,
        ),
      (value) => value.status === "APPROVED",
      "exception decision",
      60_000,
    );
    assert.equal(approved.decidedBy, "local-owner");
    assert.equal(approved.draftDigest, pendingException.draftDigest);
    w8Result = {
      projectViaUi: true,
      projectId: project.id,
      planSummaryDigest: summary.digest,
      consistencyReviewId: consistency.review.id,
      consistencyReviewDigest: consistency.review.digest,
      consistencyVerdict: consistency.review.verdict,
      exceptionId: pendingException.id,
      exceptionEffect: pendingException.effect,
      exceptionDigest: pendingException.draftDigest,
      exceptionDecision: approved.status,
      responsiveWidths: "1440/834/390",
    };
  }

  const prepared = await waitForValue(
    () => coreApi(`/intake/requests/${encodeURIComponent(requestId)}`),
    (value) =>
      Boolean(value.campaignId) ||
      ["BLOCKED", "FAILED", "REJECTED", "CANCELLED"].includes(value.state),
    "autonomous preparation",
    180_000,
  );
  assert.ok(
    prepared.campaignId,
    `autonomous preparation stopped at ${prepared.state}: ${prepared.stateDetail ?? ""}`,
  );
  assert.equal(prepared.mode, "AUTONOMOUS");
  assert.equal(prepared.proposal?.route?.provider, provider);
  assert.equal(prepared.proposal?.route?.model, model);
  assert.ok(prepared.assessment, "Core-recorded Lead assessment");
  const planHash = { plan: { plan_hash: prepared.plan?.plan_hash ?? null } };
  assert.ok(planHash.plan.plan_hash, "Core must freeze an exact plan hash");

  const planning = await coreApi(
    `/agentic/requests/${encodeURIComponent(requestId)}/planning`,
  );
  assert.equal(planning.lane, "DELEGATED", "bounded existing project lane");
  assert.deepEqual(planning.missingArtifacts, [], "all planning artifacts");
  assert.equal(planning.participantPlan.ready, true, "participant plan ready");
  assert.equal(
    planning.reviewStatus,
    "AUTO_APPROVED",
    "deterministic plan review status",
  );
  assert.equal(planning.reviewApproved, true, "plan review approved");
  const readyPlanning = await waitForValue(
    () =>
      coreApi(`/agentic/requests/${encodeURIComponent(requestId)}/planning`),
    (value) => value.ready === true,
    "planning ready",
  );
  assert.equal(readyPlanning.reviewApproved, true);

  const environment = await coreApi(
    `/agentic/requests/${encodeURIComponent(requestId)}/environment`,
  );
  assert.equal(environment.status, "FROZEN", "environment frozen");
  assert.ok(
    environment.specSha256,
    "the environment spec binds the exact plan",
  );

  const projection = await waitForValue(
    () => coreApi(`/intake/requests/${encodeURIComponent(requestId)}`),
    (value) => value.state === "EXECUTING" && Boolean(value.campaignId),
    "EXECUTING Campaign",
    120_000,
  );
  assert.ok(projection.campaignId, "campaign id");
  await page.goto(`${viteUrl}/#/requests/${requestId}`);
  await page
    .getByRole("link", { name: /Open Campaign/ })
    .first()
    .waitFor({ timeout: 120_000 });

  const campaign = await coreApi(
    `/campaigns/${encodeURIComponent(projection.campaignId)}`,
  );
  assert.ok(["AUTHORIZED", "RUNNING"].includes(campaign.campaign.status));
  assert.equal(campaign.authorization.executionMode, "TRUSTED_LOCAL_PROVIDER");
  assert.equal(campaign.campaign.action_id, projection.actionId);
  assert.equal(projection.profile.revisionId, profile.revisionId);
  assert.equal(projection.profile.contentHash, profile.contentHash);
  assert.equal(campaign.authorization.provider, provider);
  assert.equal(campaign.authorization.model, model);
  assert.deepEqual(campaign.authorization.authorizedPaths, ["src"]);
  assert.equal(campaign.authorization.riskClass, "R0");
  assert.equal(campaign.authorization.delegationId, projection.delegationId);
  assert.equal(campaign.authorization.schemaVersion, 2);
  assert.ok(campaign.authorization.policy.operations);
  assert.ok(campaign.authorization.policy.progress);
  assert.equal(projection.actionId, campaign.campaign.action_id);
  assert.equal(campaign.tasks.length, 1, "the frozen plan has one unit");
  const frozenTask = campaign.tasks[0];
  assert.equal(frozenTask.unit_id, "unit-1");
  assert.equal(frozenTask.request_id, projection.leadRequestId);
  assert.equal(frozenTask.base_commit.length, 40);
  const frozenRun = campaign.runs.find((run) => run.id === frozenTask.run_id);
  assert.ok(frozenRun, "the frozen WorkGraph has a Run");
  const frozenAttempt = campaign.attempts.find(
    (attempt) => attempt.id === frozenTask.attempt_id,
  );
  assert.ok(frozenAttempt, "the frozen WorkGraph has a Lead Attempt");

  let fullResult = null;
  if (full) {
    const supervisor = launch(supervisorBin, [], {
      cwd: temp,
      env: {
        ...process.env,
        FACTORY_SUPERVISOR_TOKEN: supervisorToken,
        FACTORY_CORE_URL: coreUrl,
        FACTORY_ATTEMPT_GRANT_KEY: attemptGrantKey,
        FACTORY_SUPERVISOR_CAPABILITY_KEY: supervisorCapabilityKey,
        FACTORY_SUPERVISOR_BIND: `127.0.0.1:${supervisorPort}`,
        FACTORY_SUPERVISOR_WORKSPACE_ROOT: supervisorWork,
        FACTORY_SUPERVISOR_STATE_ROOT: supervisorState,
        FACTORY_SUPERVISOR_PROJECT_ROOTS: repository,
        FACTORY_SUPERVISOR_IMAGES: "test/image:1",
        FACTORY_SUPERVISOR_TEST_BACKEND: "local",
        FACTORY_SUPERVISOR_TEST_VOLUME_ROOT: supervisorVolumes,
      },
    });
    await waitFor(`${supervisorUrl}/health`);
    assert.equal(supervisor.exitCode, null);

    await runToCompletion(
      workerBin,
      [],
      { cwd: temp, env: workerEnvironment() },
      "fixture Worker",
    );

    const candidate = await waitForValue(
      () => coreApi("/candidates"),
      (items) => items.length === 1,
      "Worker candidate",
    ).then((items) => items[0]);
    assert.equal(
      candidate.attempt_id,
      frozenAttempt.id,
      "candidate belongs to the Lead Attempt",
    );
    assert.equal(candidate.implementer_id, workerId);
    const inspection = await coreApi(
      `/quality/candidates/${encodeURIComponent(candidate.id)}/inspection`,
    );
    assert.equal(
      candidate.action_spec_sha256,
      inspection.action_spec_sha256,
      "candidate ActionSpec identity",
    );
    assert.equal(inspection.action_spec.provider, provider);
    assert.equal(inspection.action_spec.model, model);
    assert.deepEqual(inspection.action_spec.allowed_paths, ["src"]);
    assert.equal(inspection.action_spec.objective, objective);
    assert.equal(
      await gitOutput(["rev-parse", `${candidate.commit_sha}^`]),
      frozenTask.base_commit,
      "candidate commit is based on the frozen base",
    );
    assert.equal(
      await gitOutput(["show", "-s", "--format=%T", candidate.commit_sha]),
      candidate.tree_sha,
      "candidate tree identity",
    );
    assert.equal(
      await gitOutput(["show", `${candidate.commit_sha}:src/provider.txt`]),
      "provider candidate",
      "the recorded candidate contains the fixture change",
    );

    const eventPage = await coreApi("/events?limit=500");
    const events = eventPage.events;
    const claimEvent = events.find(
      (event) =>
        event.kind === "worker.claimed" &&
        event.subject_id === frozenAttempt.id,
    );
    assert.ok(
      claimEvent,
      "Core must record the Worker claim for the Lead Attempt",
    );
    assert.match(claimEvent.detail, /generation=1/);
    const claimedAttempt = (
      await coreApi(`/campaigns/${encodeURIComponent(campaign.campaign.id)}`)
    ).attempts.find((attempt) => attempt.id === frozenAttempt.id);
    assert.equal(claimedAttempt.status, "CANDIDATE_READY");

    // The Worker used the local deterministic fixture provider under the
    // existing request-scoped TRUSTED_LOCAL_PROVIDER authorization. Inspect
    // Core's durable session and tool-event projection; this never contacts a
    // remote provider. The fixture's final explanation includes a canary to
    // prove withheld provider detail does not reach Office.
    await page.goto(`${viteUrl}/#/agents`);
    await page
      .getByRole("heading", { name: "Agent Office", exact: true, level: 1 })
      .waitFor();
    await page
      .getByTestId("agent-filters")
      .getByLabel("Campaign", { exact: true })
      .selectOption(campaign.campaign.id);
    const providerParticipant = page.getByRole("button", {
      name: /Inspect Implementer implementer:/,
    });
    await providerParticipant.waitFor();
    await providerParticipant.click();
    const providerInspector = page.getByTestId("participant-inspector");
    await providerInspector.getByText("ses_fixture").waitFor();
    const providerToolEvents = page.getByTestId("tool-event-table");
    await providerToolEvents.getByText("write_file").first().waitFor();
    await providerToolEvents.getByText("write applied").waitFor();
    await providerToolEvents
      .getByText("provider content withheld")
      .first()
      .waitFor();
    assert.equal(
      await page.getByText("canary-secret", { exact: false }).count(),
      0,
      "free-form provider detail must remain withheld in Office",
    );
    const providerParticipantUrl = page.url();
    await page.reload();
    await page
      .getByRole("heading", { name: "Agent Office", exact: true, level: 1 })
      .waitFor();
    await page
      .getByTestId("tool-event-table")
      .getByText("write applied")
      .waitFor();
    assert.equal(
      page.url(),
      providerParticipantUrl,
      "the selected provider participant and filters must survive reload",
    );

    const diff = await coreApi(
      `/campaigns/${encodeURIComponent(campaign.campaign.id)}/candidates/${encodeURIComponent(candidate.id)}/diff`,
    );
    assert.equal(diff.commit_sha, candidate.commit_sha);
    assert.equal(diff.tree_sha, candidate.tree_sha);
    if (live) {
      assert.ok(
        diff.changed_paths.length > 0 &&
          diff.changed_paths.every((path) => path.startsWith("src/")),
        `live changed paths must stay inside src: ${diff.changed_paths}`,
      );
    } else {
      assert.deepEqual(diff.changed_paths, ["src/provider.txt"]);
    }

    await runToCompletion(
      verifierBin,
      [],
      {
        cwd: temp,
        env: {
          ...process.env,
          FACTORY_CORE_URL: coreUrl,
          FACTORY_VERIFIER_TOKEN: verifier,
          FACTORY_CANDIDATE_ID: candidate.id,
          FACTORY_VERIFIER_PRINCIPAL: verifierPrincipal,
          FACTORY_VERIFIER_WORKSPACE: join(temp, "vw"),
          FACTORY_VERIFIER_IMAGE: "test/image:1",
          FACTORY_VERIFIER_TEST_BACKEND: "local",
          FACTORY_VERIFIER_TEST_VOLUME_ROOT: join(temp, "vv"),
          FACTORY_VERIFIER_LOCAL_ENVIRONMENT_CHECKS: "1",
        },
      },
      "independent verifier",
    );
    // Core derives the reviewer role from the authenticated identity. Run one
    // independent process per role required by the frozen participant plan.
    const requiredReviewerRoles =
      readyPlanning.participantPlan?.reviewerRoles ??
      readyPlanning.participantPlan?.requiredRoles ??
      [];
    assert.ok(
      requiredReviewerRoles.length > 0,
      "the frozen plan requires reviewer roles",
    );
    for (const role of requiredReviewerRoles) {
      const identity = reviewerIdentities.find((entry) => entry.role === role);
      assert.ok(identity, `configured reviewer identity for ${role}`);
      await runToCompletion(
        reviewerBin,
        [],
        {
          cwd: temp,
          env: {
            ...process.env,
            FACTORY_CORE_URL: coreUrl,
            FACTORY_REVIEWER_TOKEN: identity.token,
            FACTORY_CANDIDATE_ID: candidate.id,
            FACTORY_REVIEWER_PRINCIPAL: identity.principalId,
            FACTORY_REVIEWER_ROLE: role,
            FACTORY_REVIEW_MECHANISM: "MODEL",
          },
        },
        `independent semantic reviewer ${role}`,
      );
      const receipt = (
        await coreApi(
          `/quality/candidates/${encodeURIComponent(candidate.id)}/receipts`,
        )
      ).find(
        (entry) =>
          entry.role === "reviewer" &&
          entry.principal_id === identity.principalId,
      );
      assert.ok(receipt, `reviewer receipt for ${role}`);
      assert.equal(receipt.reviewer_role, role);
    }

    const gate = await waitForValue(
      () =>
        coreApi(`/quality/candidates/${encodeURIComponent(candidate.id)}/gate`),
      (value) => value.outcome === "ACCEPTED",
      "Quality Gate ACCEPTED",
    );
    assert.ok(Array.isArray(gate.reasons), "gate reasons are an array");
    const receipts = await coreApi(
      `/quality/candidates/${encodeURIComponent(candidate.id)}/receipts`,
    );
    const verifierReceipt = receipts.find(
      (receipt) => receipt.role === "verifier",
    );
    const reviewerReceipts = receipts.filter(
      (receipt) => receipt.role === "reviewer",
    );
    assert.ok(verifierReceipt, "verifier receipt");
    assert.equal(verifierReceipt.principal_id, verifierPrincipal);
    assert.equal(verifierReceipt.result, "PASS");
    assert.equal(verifierReceipt.evidence, "EXECUTED");
    assert.equal(verifierReceipt.commit_sha, candidate.commit_sha);
    assert.equal(verifierReceipt.tree_sha, candidate.tree_sha);
    assert.equal(
      verifierReceipt.action_spec_sha256,
      candidate.action_spec_sha256,
    );
    assert.equal(
      reviewerReceipts.length,
      requiredReviewerRoles.length,
      "one reviewer receipt per required frozen role",
    );
    assert.deepEqual(
      new Set(reviewerReceipts.map((receipt) => receipt.reviewer_role)),
      new Set(requiredReviewerRoles),
      "reviewer receipts cover the exact frozen roles",
    );
    for (const receipt of reviewerReceipts) {
      assert.equal(receipt.result, "PASS");
      assert.equal(receipt.evidence, "EXECUTED");
      assert.equal(receipt.mechanism, "MODEL");
      assert.equal(receipt.model_provider, provider);
      assert.equal(receipt.model_name, model);
      assert.equal(receipt.usage_known, true);
      assert.ok(receipt.total_tokens > 0);
      assert.equal(receipt.commit_sha, candidate.commit_sha);
      assert.equal(receipt.tree_sha, candidate.tree_sha);
    }

    const acceptedCampaign = await coreApi(
      `/campaigns/${encodeURIComponent(campaign.campaign.id)}`,
    );
    assert.equal(acceptedCampaign.campaign.status, "AUTHORIZED");
    assert.equal(
      acceptedCampaign.runs.find((run) => run.id === frozenRun.id).status,
      "ACCEPTED",
    );
    const acceptedTask = acceptedCampaign.tasks.find(
      (task) => task.task_id === frozenTask.task_id,
    );
    assert.equal(acceptedTask.status, "SUCCEEDED");
    assert.equal(acceptedTask.candidate_id, candidate.id);
    assert.equal(acceptedTask.candidate_commit, candidate.commit_sha);
    assert.equal(acceptedTask.candidate_tree, candidate.tree_sha);

    const completed = await coreApi(
      `/intake/requests/${encodeURIComponent(requestId)}`,
    );
    assert.equal(completed.state, "COMPLETED");
    assert.equal(completed.gateOutcome, "ACCEPTED");
    assert.equal(completed.campaignStatus, "AUTHORIZED");
    assert.equal(completed.plan.plan_hash, planHash.plan.plan_hash);
    assert.equal(completed.profile.revisionId, profile.revisionId);
    assert.equal(completed.profile.contentHash, profile.contentHash);

    // Browser projection: the Campaign workspace must show the exact
    // WorkGraph, candidate diff, independent receipts and Gate outcome.
    // The Agent Office inspection above left the browser on that view, so
    // return to the request projection that owns the Open Campaign link.
    await page.goto(`${viteUrl}/#/requests/${encodeURIComponent(requestId)}`);
    await page.getByRole("heading", { name: objective }).waitFor();
    const openCampaign = page
      .getByRole("link", { name: /Open Campaign/ })
      .first();
    await openCampaign.waitFor();
    assert.equal(
      await openCampaign.getAttribute("href"),
      `#/campaigns/${encodeURIComponent(campaign.campaign.id)}`,
      "the request projection must link to the exact Core Campaign id",
    );
    await openCampaign.click();
    await page
      .getByRole("heading", {
        name: objective,
      })
      .waitFor();
    await page.getByRole("tab", { name: /WorkGraph/ }).click();
    await page.getByRole("heading", { name: /WorkGraph \(1 unit/ }).waitFor();
    const workGraphNode = page.getByTestId("workgraph-node-unit-1");
    await workGraphNode.waitFor();
    await workGraphNode
      .getByText("SUCCEEDED", { exact: false })
      .first()
      .waitFor();
    await workGraphNode
      .getByText(/gate ACCEPTED/)
      .first()
      .waitFor();
    await page
      .getByTestId("workgraph-table")
      .getByText("SUCCEEDED", { exact: false })
      .first()
      .waitFor();

    await page.getByRole("tab", { name: /Candidates/ }).click();
    const candidatePanel = page.getByTestId("candidate-panel");
    await candidatePanel
      .getByText("ACCEPTED", { exact: true })
      .first()
      .waitFor();
    await candidatePanel
      .getByText(candidate.commit_sha.slice(0, 12), { exact: true })
      .first()
      .waitFor();
    await candidatePanel
      .getByText(candidate.tree_sha.slice(0, 12), { exact: true })
      .first()
      .waitFor();
    const candidateDiff = candidatePanel.getByTestId("candidate-diff");
    await candidateDiff.getByText(/Changed files/).waitFor();
    await candidateDiff
      .getByText("src/provider.txt", { exact: true })
      .first()
      .waitFor();

    await page.getByRole("tab", { name: /Evidence/ }).click();
    const receiptTable = page.getByTestId("candidate-receipts");
    await receiptTable
      .getByRole("row", { name: /verifier\s+passed\s+executed/i })
      .waitFor();
    await receiptTable
      .getByRole("row", { name: /reviewer\s+passed\s+executed/i })
      .waitFor();
    await page
      .getByTestId("receipt-model-provenance")
      .getByText(`${provider}/${model}`, { exact: false })
      .first()
      .waitFor();

    await page.getByRole("tab", { name: /Quality Gate/ }).click();
    const gatePanel = page.getByTestId("quality-gate");
    await gatePanel.getByText("Accepted", { exact: true }).waitFor();

    await page.getByRole("tab", { name: /Execution/ }).click();
    await page.getByRole("heading", { name: "Runs and attempts" }).waitFor();
    await page
      .getByText(frozenRun.id.slice(0, 8), { exact: true })
      .first()
      .waitFor();
    await page
      .getByText(frozenAttempt.id.slice(0, 8), { exact: true })
      .first()
      .waitFor();

    // Request projection: completed, Gate badge, exact plan and Campaign
    // facts, with no invented acceptance.
    await page.goto(`${viteUrl}/#/requests/${encodeURIComponent(requestId)}`);
    await page.getByRole("heading", { name: objective }).waitFor();
    await page.getByText("Completed", { exact: true }).first().waitFor();
    await page.getByText("Gate ACCEPTED", { exact: true }).waitFor();
    // The Campaign effective status is the latest accepted Gate, rendered by
    // the localized StatusBadge; the raw Core campaign status remains
    // AUTHORIZED and is asserted through the API above.
    await page.getByText("Accepted", { exact: true }).first().waitFor();
    await page.getByText("1 / 1", { exact: true }).waitFor();
    await page
      .getByText(planHash.plan.plan_hash, { exact: true })
      .first()
      .waitFor();

    // Restart Core against the same durable database and reload the browser.
    // Request, Campaign, candidate, receipts and Gate must persist.
    await page.goto("about:blank");
    await stopProcess(core, "Core");
    core = startCoreProcess();
    await waitFor(`${coreUrl}/health`);
    assert.equal(core.exitCode, null);

    const persistedRequest = await coreApi(
      `/intake/requests/${encodeURIComponent(requestId)}`,
    );
    assert.equal(persistedRequest.state, "COMPLETED");
    assert.equal(persistedRequest.gateOutcome, "ACCEPTED");
    assert.equal(persistedRequest.campaignId, campaign.campaign.id);
    assert.equal(persistedRequest.plan.plan_hash, planHash.plan.plan_hash);
    assert.equal(persistedRequest.profile.revisionId, profile.revisionId);
    const persistedCampaign = await coreApi(
      `/campaigns/${encodeURIComponent(campaign.campaign.id)}`,
    );
    assert.equal(persistedCampaign.campaign.status, "AUTHORIZED");
    assert.deepEqual(
      persistedCampaign.tasks.map((task) => task.candidate_id),
      [candidate.id],
    );
    assert.deepEqual(
      persistedCampaign.candidates.map((item) => item.id),
      [candidate.id],
    );
    const persistedGate = await coreApi(
      `/quality/candidates/${encodeURIComponent(candidate.id)}/gate`,
    );
    assert.equal(persistedGate.outcome, "ACCEPTED");
    const persistedReceipts = await coreApi(
      `/quality/candidates/${encodeURIComponent(candidate.id)}/receipts`,
    );
    assert.equal(
      persistedReceipts.filter((receipt) => receipt.role === "verifier").length,
      1,
      "persisted verifier receipt",
    );
    assert.equal(
      persistedReceipts.filter(
        (receipt) => receipt.role === "reviewer" && receipt.result === "PASS",
      ).length,
      requiredReviewerRoles.length,
      "persisted reviewer receipts cover every frozen role",
    );
    assert.ok(
      persistedReceipts.every((receipt) => receipt.result === "PASS"),
      "every persisted receipt remains PASS",
    );
    const persistedDiff = await coreApi(
      `/campaigns/${encodeURIComponent(campaign.campaign.id)}/candidates/${encodeURIComponent(candidate.id)}/diff`,
    );
    assert.equal(persistedDiff.commit_sha, candidate.commit_sha);

    await page.goto(`${viteUrl}/#/requests/${encodeURIComponent(requestId)}`);
    await page.getByRole("heading", { name: objective }).waitFor();
    await page.getByText("Completed", { exact: true }).first().waitFor();
    await page.getByText("Gate ACCEPTED", { exact: true }).waitFor();
    await page.getByText("Accepted", { exact: true }).first().waitFor();
    await page.getByText("1 / 1", { exact: true }).waitFor();
    await page.goto(
      `${viteUrl}/#/campaigns/${encodeURIComponent(campaign.campaign.id)}`,
    );
    await page
      .getByRole("heading", {
        name: objective,
      })
      .waitFor();
    await page.getByRole("tab", { name: /Candidates/ }).click();
    const persistedPanel = page.getByTestId("candidate-panel");
    await persistedPanel
      .getByText("ACCEPTED", { exact: true })
      .first()
      .waitFor();
    await persistedPanel.getByTestId("candidate-diff").waitFor();
    await page.getByRole("tab", { name: /Evidence/ }).click();
    await page
      .getByTestId("candidate-receipts")
      .getByRole("row", { name: /reviewer\s+passed\s+executed/i })
      .waitFor();

    let followUpResult = null;
    if (w8) {
      await page.goto(`${viteUrl}/#/requests/${encodeURIComponent(requestId)}`);
      await page.getByRole("heading", { name: objective }).waitFor();
      await page.getByText("Completed", { exact: true }).first().waitFor();
      const followUpBody =
        "Document the bounded fixture follow-up regression note.";
      await page.getByLabel("Start a follow-up request").fill(followUpBody);
      await page.getByRole("button", { name: "Start follow-up" }).click();
      await page
        .getByText(
          "Core recorded the message and created one follow-up request.",
        )
        .waitFor({ timeout: 60_000 });
      const parentAfter = await coreApi(
        `/intake/requests/${encodeURIComponent(requestId)}`,
      );
      const followUpRequest = parentAfter.followUpRequest;
      assert.ok(followUpRequest?.id, "UI follow-up request id");
      const child = await coreApi(
        `/intake/requests/${encodeURIComponent(followUpRequest.id)}`,
      );
      assert.equal(child.objective, followUpBody);
      assert.equal(child.parentRequestId, requestId);
      assert.ok(
        parentAfter.messages.some(
          (message) =>
            message.body === followUpBody &&
            message.followUpRequestId === followUpRequest.id,
        ),
        "follow-up message links the child request",
      );
      await page.getByRole("link", { name: "Open follow-up" }).click();
      await page
        .getByRole("heading", { name: followUpBody })
        .waitFor({ timeout: 60_000 });
      followUpResult = {
        parentRequestId: requestId,
        childRequestId: followUpRequest.id,
        sourceMessageLinked: true,
        via: "browser_follow_up",
      };
      w8Result = { ...(w8Result ?? {}), followUp: followUpResult };
    }
    fullResult = {
      journey: "intake-full",
      request: requestId,
      campaign: campaign.campaign.id,
      profileRevision: projection.profile.revisionId,
      profileContentHash: projection.profile.contentHash,
      planHash: planHash.plan.plan_hash,
      actionId: projection.actionId,
      delegationId: projection.delegationId,
      leadRequestId: projection.leadRequestId,
      taskId: frozenTask.task_id,
      runId: frozenRun.id,
      attemptId: frozenAttempt.id,
      workerId,
      candidateId: candidate.id,
      candidateCommit: candidate.commit_sha,
      candidateTree: candidate.tree_sha,
      changedPaths: diff.changed_paths,
      verifierReceiptId: verifierReceipt.receipt_id,
      reviewerReceiptIds: reviewerReceipts.map((receipt) => receipt.receipt_id),
      reviewerRoles: requiredReviewerRoles,
      reviewerMechanism: "MODEL",
      reviewerReservationIds: reviewerReceipts.map(
        (receipt) => receipt.model_reservation_id,
      ),
      gate: gate.outcome,
      gateReasons: gate.reasons,
      campaignStatus: acceptedCampaign.campaign.status,
      persistence: "CORE_RESTART_AND_BROWSER_RELOAD",
      ...(w8Result ? { w8LeadJourney: w8Result } : {}),
    };
  }

  assert.deepEqual(
    pageErrors,
    [],
    `browser page errors: ${pageErrors.join("; ")}`,
  );
  // The first submit intentionally receives the typed 409 that asks the
  // operator to create the bounded execution policy. It is a product state,
  // not an unexplained browser error.
  const expectedPolicyConflict =
    "Failed to load resource: the server responded with a status of 409 (Conflict)";
  const unexpectedConsole = consoleErrors.filter(
    (message) =>
      message !==
        "Failed to load resource: the server responded with a status of 404 (Not Found)" &&
      message !== expectedPolicyConflict,
  );
  assert.deepEqual(
    unexpectedConsole,
    [],
    `console errors: ${unexpectedConsole.join("; ")}`,
  );
  console.log(
    JSON.stringify({
      ok: true,
      request: requestId,
      campaign: projection.campaignId,
      profileRevision: projection.profile.revisionId,
      planHash: planHash.plan.plan_hash,
      mode: live
        ? "LIVE_PROVIDER"
        : full
          ? "DETERMINISTIC_FIXTURE"
          : "DETERMINISTIC_FAKE_MODEL",
      journey: full ? (w8 ? "w8-lead-journey" : "intake-full") : "intake",
      ...(fullResult ?? {}),
    }),
  );
} finally {
  if (browser) await browser.close().catch(() => {});
  for (const process of processes.reverse()) process.kill("SIGKILL");
  if (modelServer) modelServer.close();
  rmSync(temp, { recursive: true, force: true });
}
