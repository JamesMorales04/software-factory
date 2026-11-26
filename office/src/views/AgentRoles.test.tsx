import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AgentCapabilityProbeResult,
  AgentModelCapabilities,
  AgentRoleConfigView,
} from "../coreApi";
import { I18nProvider, type Locale } from "../i18n";
import {
  capabilitiesFixture,
  policyAuditFixture,
  roleAuditFixture,
  rolesFixture,
  runtimePolicyFixture,
  supervisorPolicyFixture,
  verifiedCapability,
} from "../test/agentRolesFixture";
import { AgentRoles } from "./AgentRoles";

const mocks = vi.hoisted(() => ({
  listAgentRoles: vi.fn(),
  getAgentRole: vi.fn(),
  updateAgentRole: vi.fn(),
  updateAgentRoleDefault: vi.fn(),
  resetAgentRole: vi.fn(),
  agentRoleAudit: vi.fn(),
  listAgentModelCapabilities: vi.fn(),
  probeAgentModelCapability: vi.fn(),
  getAgentPolicies: vi.fn(),
  updateAgentRuntimePolicy: vi.fn(),
  updateAgentRuntimePolicyDefault: vi.fn(),
  resetAgentRuntimePolicy: vi.fn(),
  agentRuntimePolicyAudit: vi.fn(),
  updateAgentSupervisorPolicy: vi.fn(),
  updateAgentSupervisorPolicyDefault: vi.fn(),
  resetAgentSupervisorPolicy: vi.fn(),
  agentSupervisorPolicyAudit: vi.fn(),
}));

vi.mock("../coreApi", () => {
  class CoreApiError extends Error {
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
      this.code =
        record && typeof record.code === "string" ? record.code : null;
      this.reason = this.code;
    }
  }
  return { coreApi: mocks, CoreApiError };
});

function cloneRoles(): AgentRoleConfigView[] {
  return JSON.parse(JSON.stringify(rolesFixture)) as AgentRoleConfigView[];
}

function cloneCapabilities(): AgentModelCapabilities[] {
  return JSON.parse(
    JSON.stringify(capabilitiesFixture),
  ) as AgentModelCapabilities[];
}

function probeResult(): AgentCapabilityProbeResult {
  return {
    probe: {
      probeId: "probe-2",
      provider: "opencode-go",
      model: "deepseek-v4.1-flash",
      authorizationId: "authorization-2",
      requestDigest: "a".repeat(64),
      status: "PASSED",
      structuredOutputPassed: true,
      toolCallsPassed: true,
      calls: 2,
      inputTokens: 512,
      outputTokens: 128,
      costMicros: 42,
      usageKnown: true,
      responseDigest: "b".repeat(64),
      detail: "structured output and tool calls passed",
      actor: "owner",
      applied: true,
      startedAt: "2026-11-26T10:05:00Z",
      completedAt: "2026-11-26T10:05:10Z",
    },
    capability: {
      ...verifiedCapability,
      lastProbeId: "probe-2",
      lastProbeAt: "2026-11-26T10:05:10Z",
      verifiedAt: "2026-11-26T10:05:10Z",
      evidenceRef: "capability-probe:probe-2",
      updatedAt: "2026-11-26T10:05:10Z",
    },
    authorization: {
      authorizationId: "authorization-2",
      maxCalls: 2,
      maxInputTokens: 8192,
      maxOutputTokens: 512,
      maxCostMicros: 500000,
      issuedAt: "2026-11-26T10:05:00Z",
      expiresAt: "2026-11-26T10:10:00Z",
    },
  };
}

function renderAgentRoles(locale?: Locale) {
  const content = (
    <MemoryRouter initialEntries={["/settings?tab=agents&role=lead"]}>
      <AgentRoles />
    </MemoryRouter>
  );
  return render(
    locale ? (
      <I18nProvider initialLocale={locale}>{content}</I18nProvider>
    ) : (
      content
    ),
  );
}

beforeEach(() => {
  localStorage.clear();
  document.documentElement.lang = "en";
  for (const mock of Object.values(mocks)) mock.mockReset();
  mocks.listAgentRoles.mockResolvedValue({ roles: cloneRoles() });
  mocks.listAgentModelCapabilities.mockResolvedValue({
    capabilities: cloneCapabilities(),
  });
  mocks.getAgentPolicies.mockResolvedValue({
    runtime: runtimePolicyFixture,
    supervisor: supervisorPolicyFixture,
  });
  mocks.agentRoleAudit.mockResolvedValue({ audit: roleAuditFixture });
  mocks.agentRuntimePolicyAudit.mockResolvedValue({
    audit: policyAuditFixture,
  });
  mocks.agentSupervisorPolicyAudit.mockResolvedValue({ audit: [] });
  mocks.updateAgentRole.mockImplementation(
    async (role: string, _revision: number, route: unknown) => {
      const current = cloneRoles().find((entry) => entry.role === role);
      if (!current) throw new Error("unknown role");
      return {
        ...current,
        configuredRoute: { ...current.configuredRoute, ...(route as object) },
        effectiveRoute: { ...current.effectiveRoute, ...(route as object) },
        revision: current.revision + 1,
        source: "EXPLICIT",
        isDefault: false,
      };
    },
  );
  mocks.resetAgentRole.mockImplementation(async (role: string) => {
    const current = cloneRoles().find((entry) => entry.role === role);
    if (!current) throw new Error("unknown role");
    return {
      ...current,
      configuredRoute: current.defaultRoute,
      effectiveRoute: current.defaultRoute,
      source: "DEFAULT",
      isDefault: true,
      revision: current.revision + 1,
    };
  });
  mocks.getAgentRole.mockImplementation(async (role: string) => {
    const current = cloneRoles().find((entry) => entry.role === role);
    if (!current) throw new Error("unknown role");
    return { ...current, revision: current.revision + 1 };
  });
  mocks.probeAgentModelCapability.mockResolvedValue(probeResult());
  mocks.updateAgentRuntimePolicy.mockResolvedValue({
    ...runtimePolicyFixture,
    revision: 4,
    source: "EXPLICIT",
    isDefault: false,
  });
  mocks.resetAgentRuntimePolicy.mockResolvedValue({
    ...runtimePolicyFixture,
    revision: 4,
    source: "DEFAULT",
    isDefault: true,
  });
  mocks.updateAgentSupervisorPolicy.mockResolvedValue({
    ...supervisorPolicyFixture,
    revision: 2,
    source: "EXPLICIT",
    isDefault: false,
  });
  mocks.resetAgentSupervisorPolicy.mockResolvedValue({
    ...supervisorPolicyFixture,
    revision: 2,
    source: "DEFAULT",
    isDefault: true,
  });
});

describe("AgentRoles", () => {
  it("renders the complete role matrix with state, route, limits and sources", async () => {
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });

    expect(screen.getByText("Implementer")).toBeDefined();
    expect(screen.getAllByText("Lead Coordinator").length).toBeGreaterThan(0);
    expect(screen.getByText("Supervisor / Operation Manager")).toBeDefined();
    expect(screen.getAllByText("Explicit").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Seeded default").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Implementer policy").length).toBeGreaterThan(0);
    expect(
      screen.getAllByRole("cell", { name: /Effective 1 of 2/ }).length,
    ).toBeGreaterThan(0);
    expect(screen.getAllByText("IMPLEMENTATION").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Unverified").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Failed").length).toBeGreaterThan(0);
    expect(
      screen.getByText(/Tool packs and authority are code-owned/),
    ).toBeDefined();
  });

  it("edits every route field and never sends a tool pack", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });

    const implementerRow = screen.getByText("Implementer").closest("tr");
    expect(implementerRow).not.toBeNull();
    await user.click(
      within(implementerRow as HTMLTableRowElement).getByRole("button", {
        name: "Edit",
      }),
    );
    const editor = await screen.findByTestId("agent-role-editor");
    expect(within(editor).getByLabelText("Provider")).toBeDefined();
    expect(within(editor).getByLabelText("Model")).toBeDefined();
    expect(within(editor).getByLabelText("Thinking")).toBeDefined();
    expect(within(editor).getByLabelText("Base URL")).toBeDefined();
    expect(within(editor).getByLabelText("Max input tokens")).toBeDefined();
    expect(within(editor).getByLabelText("Max output tokens")).toBeDefined();
    expect(within(editor).getByLabelText("Timeout (seconds)")).toBeDefined();
    expect(within(editor).getByLabelText("Max retries")).toBeDefined();
    expect(within(editor).getByLabelText("Max concurrency")).toBeDefined();
    expect(within(editor).getByLabelText("Fallback policy")).toBeDefined();
    expect(
      within(editor).getAllByText("Policy ceiling").length,
    ).toBeGreaterThan(0);

    await user.selectOptions(within(editor).getByLabelText("Thinking"), "high");
    await user.clear(within(editor).getByLabelText("Max retries"));
    await user.type(within(editor).getByLabelText("Max retries"), "4");
    await user.click(
      within(editor).getByRole("button", { name: "Save revision" }),
    );

    await waitFor(() => expect(mocks.updateAgentRole).toHaveBeenCalled());
    const [role, revision, input] = mocks.updateAgentRole.mock.calls[0];
    expect(role).toBe("implementer");
    expect(revision).toBe(3);
    expect(input).toMatchObject({
      enabled: true,
      provider: "opencode-go",
      model: "deepseek-v4.1-flash",
      thinking: "high",
      maxRetries: 4,
      maxConcurrency: 2,
      fallbackPolicy: "FAIL_CLOSED",
      fallback: null,
    });
    expect(input).not.toHaveProperty("toolPack");
    expect(await screen.findByText(/Role revision 4 saved/)).toBeDefined();
  });

  it("rejects invalid values inline before calling Core", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");

    const input = within(editor).getByLabelText("Max input tokens");
    await user.clear(input);
    await user.type(input, "0");
    await user.clear(within(editor).getByLabelText("Base URL"));
    await user.type(
      within(editor).getByLabelText("Base URL"),
      "http://example.com/v1",
    );
    await user.selectOptions(
      within(editor).getByLabelText("Fallback policy"),
      "DECLARED_ROUTE",
    );
    await user.click(
      within(editor).getByRole("button", { name: "Save revision" }),
    );

    expect(
      await screen.findByText(
        "Max input tokens must be between 1 and 10000000.",
      ),
    ).toBeDefined();
    expect(
      screen.getByText(
        "Base URL must be HTTPS, or HTTP on loopback, without credentials, query or fragment.",
      ),
    ).toBeDefined();
    expect(
      screen.getByText(
        "DECLARED_ROUTE requires a fallback provider and model.",
      ),
    ).toBeDefined();
    expect(mocks.updateAgentRole).not.toHaveBeenCalled();
  });

  it("shows a typed CSRF failure and recovers on retry", async () => {
    const user = userEvent.setup();
    const { CoreApiError } = await import("../coreApi");
    mocks.updateAgentRole.mockRejectedValueOnce(
      new CoreApiError(403, "CSRF token missing or invalid", {
        code: "CSRF_FAILED",
      }),
    );
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");

    await user.click(
      within(editor).getByRole("button", { name: "Save revision" }),
    );
    expect(
      await screen.findByText(
        "Core returned HTTP 403 (CSRF_FAILED): CSRF token missing or invalid",
      ),
    ).toBeDefined();

    await user.click(
      within(editor).getByRole("button", { name: "Save revision" }),
    );
    expect(await screen.findByText(/Role revision 4 saved/)).toBeDefined();
  });

  it("surfaces a stale revision and reloads the exact current revision", async () => {
    const user = userEvent.setup();
    const { CoreApiError } = await import("../coreApi");
    mocks.updateAgentRole.mockRejectedValueOnce(
      new CoreApiError(409, "agent role revision is stale", {
        code: "AGENT_ROLE_REVISION_CONFLICT",
      }),
    );
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");

    await user.click(
      within(editor).getByRole("button", { name: "Save revision" }),
    );
    expect(
      await screen.findByText(/Another operator changed this revision/),
    ).toBeDefined();
    await user.click(
      within(editor).getByRole("button", { name: "Reload current revision" }),
    );
    expect(await screen.findByText("Loaded current revision 4.")).toBeDefined();
    expect(mocks.getAgentRole).toHaveBeenCalledWith("lead");
  });

  it("resets only after explicit confirmation", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");

    await user.click(
      within(editor).getByRole("button", { name: "Reset to default" }),
    );
    expect(
      screen.getByText(/Reset Lead Coordinator to default revision 1/),
    ).toBeDefined();
    expect(mocks.resetAgentRole).not.toHaveBeenCalled();
    await user.click(
      within(editor).getByRole("button", { name: "Reset role" }),
    );
    await waitFor(() =>
      expect(mocks.resetAgentRole).toHaveBeenCalledWith("lead"),
    );
  });

  it("requires confirmation before disabling a role", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");

    await user.click(within(editor).getByRole("checkbox", { name: "Enabled" }));
    await user.click(
      within(editor).getByRole("button", { name: "Save revision" }),
    );
    expect(
      screen.getByText(/Disabling this role stops every future dispatch/),
    ).toBeDefined();
    expect(mocks.updateAgentRole).not.toHaveBeenCalled();
    await user.click(
      within(editor).getByRole("button", {
        name: "Disable role and save",
      }),
    );
    await waitFor(() => expect(mocks.updateAgentRole).toHaveBeenCalled());
    expect(mocks.updateAgentRole.mock.calls[0][2]).toMatchObject({
      enabled: false,
    });
  });

  it("probes the selected capability and shows the bounded authorization", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");

    await user.click(
      within(editor).getByRole("button", { name: "Run capability probe" }),
    );
    await waitFor(() =>
      expect(mocks.probeAgentModelCapability).toHaveBeenCalledWith(
        "opencode-go",
        "deepseek-v4.1-flash",
      ),
    );
    expect(await screen.findByText("Probe PASSED")).toBeDefined();
    expect(screen.getByText("Applied to verification")).toBeDefined();
    expect(screen.getByText("Diagnostic authorization")).toBeDefined();
    expect(screen.getByText("8,192")).toBeDefined();
    expect(screen.getByText("500,000µ")).toBeDefined();
    expect(screen.getByText("Usage known")).toBeDefined();
    expect(screen.queryByText(/secret/i)).toBeNull();
    expect(
      screen.getByText(/No provider credential is rendered/),
    ).toBeDefined();
  });

  it("shows a typed probe failure without inventing a result", async () => {
    const user = userEvent.setup();
    const { CoreApiError } = await import("../coreApi");
    mocks.probeAgentModelCapability.mockRejectedValueOnce(
      new CoreApiError(429, "a capability probe is already in flight", {
        code: "AGENT_CAPABILITY_PROBE_IN_FLIGHT",
      }),
    );
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");

    await user.click(
      within(editor).getByRole("button", { name: "Run capability probe" }),
    );
    expect(
      await screen.findByText(
        "Probe failed: HTTP 429 (AGENT_CAPABILITY_PROBE_IN_FLIGHT) a capability probe is already in flight",
      ),
    ).toBeDefined();
    expect(screen.queryByText("Probe PASSED")).toBeNull();
  });

  it("renders and saves every runtime policy field", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    const runtime = await screen.findByTestId("agent-runtime-policy");
    expect(
      within(runtime).getByLabelText("Max implementer concurrency"),
    ).toBeDefined();
    expect(
      within(runtime).getByLabelText("Max reviewer concurrency"),
    ).toBeDefined();
    expect(
      within(runtime).getByLabelText("Default timeout (seconds)"),
    ).toBeDefined();
    expect(within(runtime).getByLabelText("Default max retries")).toBeDefined();
    expect(
      within(runtime).getByLabelText("Handoff TTL (seconds)"),
    ).toBeDefined();
    expect(
      within(runtime).getByLabelText("No-progress observation threshold (%)"),
    ).toBeDefined();
    expect(within(runtime).getByLabelText("Fallback mode")).toBeDefined();
    expect(
      within(runtime).getByText(/Timeouts, retries and TTL are visible/),
    ).toBeDefined();

    const concurrency = within(runtime).getByLabelText(
      "Max implementer concurrency",
    );
    await user.clear(concurrency);
    await user.type(concurrency, "2");
    await user.click(
      within(runtime).getByRole("button", { name: "Save revision" }),
    );
    await waitFor(() =>
      expect(mocks.updateAgentRuntimePolicy).toHaveBeenCalledWith(
        3,
        expect.objectContaining({
          maxImplementerConcurrency: 2,
          maxReviewerConcurrency: 4,
          defaultTimeoutSeconds: 300,
          defaultMaxRetries: 2,
          handoffTtlSeconds: 900,
          noProgressThresholdPercent: 70,
          fallbackMode: "FAIL_CLOSED",
        }),
      ),
    );
  });

  it("validates runtime ranges before calling Core", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    const runtime = await screen.findByTestId("agent-runtime-policy");
    const concurrency = within(runtime).getByLabelText(
      "Max implementer concurrency",
    );
    await user.clear(concurrency);
    await user.type(concurrency, "0");
    await user.click(
      within(runtime).getByRole("button", { name: "Save revision" }),
    );
    expect(
      await screen.findByText(
        "Max implementer concurrency must be between 1 and 32.",
      ),
    ).toBeDefined();
    expect(mocks.updateAgentRuntimePolicy).not.toHaveBeenCalled();
  });

  it("renders all supervisor triggers, limits and modes", async () => {
    renderAgentRoles();
    const supervisor = await screen.findByTestId("agent-supervisor-policy");
    expect(
      within(supervisor).getByRole("checkbox", {
        name: "Enable the operation supervisor",
      }),
    ).toBeDefined();
    expect(
      within(supervisor).getByRole("checkbox", { name: "Stage transition" }),
    ).toBeDefined();
    expect(
      within(supervisor).getByRole("checkbox", { name: "Reviewer blocked" }),
    ).toBeDefined();
    expect(
      within(supervisor).getByRole("checkbox", { name: "Failed attempts" }),
    ).toBeDefined();
    expect(
      within(supervisor).getByRole("checkbox", { name: "Repair threshold" }),
    ).toBeDefined();
    expect(
      within(supervisor).getByRole("checkbox", { name: "No progress" }),
    ).toBeDefined();
    expect(
      within(supervisor).getByLabelText("Max interventions per campaign"),
    ).toBeDefined();
    expect(
      within(supervisor).getByLabelText("Intervention mode"),
    ).toBeDefined();
    expect(
      within(supervisor).getByLabelText("Cooldown (seconds)"),
    ).toBeDefined();
    expect(
      within(supervisor).getByRole("checkbox", {
        name: "Escalate to the Owner",
      }),
    ).toBeDefined();
    expect(
      within(supervisor).getByText(/The Supervisor is read-only/),
    ).toBeDefined();
  });

  it("blocks an enabled supervisor without an active trigger", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    const supervisor = await screen.findByTestId("agent-supervisor-policy");
    await user.click(
      within(supervisor).getByRole("checkbox", {
        name: "Enable the operation supervisor",
      }),
    );
    await user.click(
      within(supervisor).getByRole("checkbox", { name: "Stage transition" }),
    );
    await user.click(
      within(supervisor).getByRole("checkbox", { name: "Reviewer blocked" }),
    );
    await user.click(
      within(supervisor).getByRole("checkbox", { name: "Failed attempts" }),
    );
    await user.click(
      within(supervisor).getByRole("checkbox", { name: "Repair threshold" }),
    );
    await user.click(
      within(supervisor).getByRole("button", { name: "Save revision" }),
    );
    expect(
      await screen.findByText(
        "An enabled Supervisor requires at least one trigger.",
      ),
    ).toBeDefined();
    expect(mocks.updateAgentSupervisorPolicy).not.toHaveBeenCalled();
  });

  it("confirms before enabling the supervisor and sends every policy field", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    const supervisor = await screen.findByTestId("agent-supervisor-policy");
    await user.click(
      within(supervisor).getByRole("checkbox", {
        name: "Enable the operation supervisor",
      }),
    );
    await user.selectOptions(
      within(supervisor).getByLabelText("Intervention mode"),
      "PROPOSAL_WITH_BOUNDED_PAUSE",
    );
    await user.click(
      within(supervisor).getByRole("button", { name: "Save revision" }),
    );
    expect(
      screen.getByText(/Enabling the Supervisor authorizes bounded/),
    ).toBeDefined();
    expect(mocks.updateAgentSupervisorPolicy).not.toHaveBeenCalled();
    await user.click(
      within(supervisor).getByRole("button", {
        name: "Enable supervisor and save",
      }),
    );
    await waitFor(() =>
      expect(mocks.updateAgentSupervisorPolicy).toHaveBeenCalledWith(
        1,
        expect.objectContaining({
          enabled: true,
          triggers: {
            stageTransition: true,
            failedAttemptsThreshold: 3,
            repairThreshold: 2,
            noProgressPercent: null,
            reviewerBlocked: true,
          },
          maxInterventionsPerCampaign: 3,
          interventionMode: "PROPOSAL_WITH_BOUNDED_PAUSE",
          cooldownSeconds: 300,
          escalateToOwner: true,
        }),
      ),
    );
  });

  it("rejects enabling the supervisor when its role route is not executable", async () => {
    const user = userEvent.setup();
    const supervisor = {
      ...supervisorPolicyFixture,
      route: {
        ...supervisorPolicyFixture.route,
        executable: false,
        blockers: [
          {
            code: "ROLE_CAPABILITY_UNVERIFIED",
            field: "model",
            message: "the supervisor route capability is unverified",
          },
        ],
      },
    };
    mocks.getAgentPolicies.mockResolvedValueOnce({
      runtime: runtimePolicyFixture,
      supervisor,
    });
    renderAgentRoles();
    const panel = await screen.findByTestId("agent-supervisor-policy");
    await user.click(
      within(panel).getByRole("checkbox", {
        name: "Enable the operation supervisor",
      }),
    );
    await user.click(
      within(panel).getByRole("button", { name: "Save revision" }),
    );
    expect(
      await screen.findByText(
        "The supervisor role route is not executable. Configure and probe it before enabling supervision.",
      ),
    ).toBeDefined();
    expect(mocks.updateAgentSupervisorPolicy).not.toHaveBeenCalled();
  });

  it("shows an empty role registry without inventing roles", async () => {
    mocks.listAgentRoles.mockResolvedValueOnce({ roles: [] });
    renderAgentRoles();
    expect(await screen.findByText("No agent roles returned")).toBeDefined();
    expect(screen.getByText(/does not infer a role or policy/)).toBeDefined();
  });

  it("shows the initial load error and recovers on retry", async () => {
    const user = userEvent.setup();
    mocks.listAgentRoles.mockRejectedValueOnce(new Error("Core is offline"));
    renderAgentRoles();
    expect(await screen.findByText("Core is offline")).toBeDefined();
    await user.click(screen.getByRole("button", { name: "Retry" }));
    expect(
      await screen.findByRole("heading", { name: "Agent roles and policies" }),
    ).toBeDefined();
  });

  it("keeps loaded data visible with a stale warning after a refresh failure", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    mocks.listAgentRoles.mockRejectedValueOnce(new Error("refresh failed"));
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    expect(
      await screen.findByText(
        /Agent configuration may be stale. refresh failed/,
      ),
    ).toBeDefined();
    expect(screen.getByText("Implementer")).toBeDefined();
  });

  it("loads and renders role audit entries", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    await user.click(
      await screen.findByText(/Role audit — Lead Coordinator \(1\)/),
    );
    expect(await screen.findByText("updated provider and model")).toBeDefined();
    expect(mocks.agentRoleAudit).toHaveBeenCalledWith("lead");
  });

  it("renders the full surface in Spanish", async () => {
    renderAgentRoles("es");
    expect(
      await screen.findByRole("heading", {
        name: "Roles de agente y políticas",
      }),
    ).toBeDefined();
    expect(screen.getByText("Proveedor / modelo")).toBeDefined();
    expect(screen.getAllByText("Explícito").length).toBeGreaterThan(0);
    expect(screen.getByText("Política de runtime")).toBeDefined();
    expect(screen.getByText("Política del supervisor")).toBeDefined();
  });
});
