import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  runtimeDraftFromPolicy,
  supervisorDraftFromPolicy,
  validateRuntimeDraft,
  validateSupervisorDraft,
} from "../components/agent-roles/agentPolicyDraft";
import {
  roleDraftFromRoute,
  validateAgentRoleDraft,
} from "../components/agent-roles/agentRoleDraft";
import type {
  AgentCapabilityProbeResult,
  AgentModelCapabilities,
  AgentRoleConfigView,
  AgentSupervisorPolicyView,
  ReviewerRouteOverrideInput,
  ReviewerSpecialization,
} from "../coreApi";
import { CoreApiError } from "../coreApi";
import {
  en,
  I18nProvider,
  interpolate,
  LanguageSwitcher,
  type Locale,
  type Translate,
} from "../i18n";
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
  updateAgentReviewerRouteOverride: vi.fn(),
  clearAgentReviewerRouteOverride: vi.fn(),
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

function configuredSupervisorPolicy(): AgentSupervisorPolicyView {
  const base = rolesFixture.find((role) => role.role === "operation_manager");
  if (!base) throw new Error("operation_manager fixture missing");
  const configuredRoute = {
    ...base.configuredRoute,
    enabled: true,
    provider: "opencode-go",
    model: "deepseek-v4.1-flash",
    baseUrl: "https://opencode.ai/inference/go/openai/v1",
    thinking: "medium" as const,
  };
  return {
    ...supervisorPolicyFixture,
    source: "EXPLICIT",
    isDefault: false,
    revision: 2,
    route: {
      ...base,
      configuredRoute,
      effectiveRoute: configuredRoute,
      source: "EXPLICIT",
      isDefault: false,
      revision: 2,
      capabilities: verifiedCapability,
      executable: true,
      blockers: [],
      effectiveMaxConcurrency: configuredRoute.maxConcurrency,
      concurrencyLimitSource: "ROLE",
    },
  };
}

const t: Translate = (key, params) => interpolate(en[key], params);

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((resolvePromise) => {
    resolve = resolvePromise;
  });
  return { promise, resolve };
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

async function openReviewerOverrides(
  user: ReturnType<typeof userEvent.setup>,
): Promise<HTMLElement> {
  renderAgentRoles();
  await screen.findByRole("heading", { name: "Agent roles and policies" });
  const reviewerRow = screen.getByText("Reviewer").closest("tr");
  expect(reviewerRow).not.toBeNull();
  await user.click(
    within(reviewerRow as HTMLTableRowElement).getByRole("button", {
      name: "Edit",
    }),
  );
  return screen.findByTestId("reviewer-overrides");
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
  mocks.probeAgentModelCapability.mockImplementation(async () => {
    const result = probeResult();
    const roles = cloneRoles().map((role) =>
      role.effectiveRoute.provider === result.capability.provider &&
      role.effectiveRoute.model === result.capability.model
        ? { ...role, capabilities: result.capability }
        : role,
    );
    mocks.listAgentRoles.mockResolvedValue({ roles });
    return result;
  });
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
  mocks.updateAgentReviewerRouteOverride.mockImplementation(
    async (
      specialization: ReviewerSpecialization,
      input: ReviewerRouteOverrideInput,
    ) => {
      const current = cloneRoles()
        .find((role) => role.role === "reviewer")
        ?.reviewerSpecializationOverrides?.find(
          (entry) => entry.specialization === specialization,
        );
      return {
        specialization,
        provider: input.provider,
        model: input.model,
        thinking: input.thinking,
        revision: (current?.revision ?? 0) + 1,
        source: "EXPLICIT",
        updatedAt: "2026-11-26T10:00:00Z",
      };
    },
  );
  mocks.clearAgentReviewerRouteOverride.mockResolvedValue(undefined);
});

describe("AgentRoles", () => {
  it("renders the complete role matrix with state, route, limits and sources", async () => {
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });

    expect(screen.getByText("Implementer")).toBeDefined();
    expect(screen.getAllByText("Lead Coordinator").length).toBeGreaterThan(0);
    expect(screen.getByText("Operation Manager")).toBeDefined();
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

  it("keeps exactly the ten canonical roles and no legacy reviewer or supervisor roles", () => {
    const noStructuredOutput = new Set([
      "explorer",
      "librarian",
      "implementer",
      "repairer",
    ]);
    for (const role of rolesFixture) {
      expect(role.definition.requiresToolCalls).toBe(true);
      expect(role.definition.requiresStructuredOutput).toBe(
        !noStructuredOutput.has(role.role),
      );
    }
    expect(rolesFixture.map((role) => role.role)).toEqual([
      "lead",
      "triage",
      "planner",
      "spec_manager",
      "explorer",
      "librarian",
      "implementer",
      "repairer",
      "reviewer",
      "operation_manager",
    ]);
    const serialized = JSON.stringify(rolesFixture);
    expect(serialized).not.toContain(["semantic", "Reviewer"].join(""));
    expect(serialized).not.toContain(["semantic", "reviewer"].join("_"));
    expect(serialized).not.toMatch(
      /reviewer_(functional|architecture|code_quality|security|testing|operability)/,
    );
    expect(
      rolesFixture.some((role) => role.role === ["super", "visor"].join("")),
    ).toBe(false);
    const operationManager = rolesFixture.find(
      (role) => role.role === "operation_manager",
    );
    expect(operationManager?.definition.displayName).toBe("Operation Manager");
    expect(operationManager?.configuredRoute.enabled).toBe(false);
    expect(operationManager?.configuredRoute.provider).toBe("");
    expect(operationManager?.configuredRoute.model).toBe("");
    expect(operationManager?.capabilities).toBeNull();
    expect(operationManager?.source).toBe("SEEDED_DEFAULT");
    expect(
      supervisorPolicyFixture.effectivePolicy.triggers.noProgressPercent,
    ).toBe(80);
  });

  it("renders editable reviewer overrides for all six specializations with base-route inheritance", async () => {
    const user = userEvent.setup();
    const overrides = await openReviewerOverrides(user);
    expect(
      within(overrides).getByRole("heading", {
        name: "Reviewer specializations",
      }),
    ).toBeDefined();
    expect(
      within(overrides).getByText(
        "Reviewer base route: opencode-go/deepseek-v4.1-flash · thinking Medium",
      ),
    ).toBeDefined();

    for (const specialization of [
      "functional",
      "architecture",
      "code_quality",
      "security",
      "testing",
      "operability",
    ]) {
      const row = within(overrides).getByTestId(
        `reviewer-override-${specialization}`,
      );
      for (const label of ["Provider", "Model", "Thinking"]) {
        const control = within(row).getByLabelText(label);
        expect(control.tagName).toBe("SELECT");
        expect(control.hasAttribute("list")).toBe(false);
      }
      expect(row.querySelectorAll("input, textarea").length).toBe(0);
    }

    const security = within(overrides).getByTestId(
      "reviewer-override-security",
    );
    expect(
      (within(security).getByLabelText("Provider") as HTMLSelectElement).value,
    ).toBe("codex");
    expect(
      (within(security).getByLabelText("Model") as HTMLSelectElement).value,
    ).toBe("gpt-6-luna");
    expect(
      (within(security).getByLabelText("Thinking") as HTMLSelectElement).value,
    ).toBe("high");
    expect(within(security).getByText("Explicit override")).toBeDefined();
    expect(
      within(security).getByText("Override codex/gpt-6-luna · thinking High"),
    ).toBeDefined();

    const functional = within(overrides).getByTestId(
      "reviewer-override-functional",
    );
    expect(
      (within(functional).getByLabelText("Provider") as HTMLSelectElement)
        .value,
    ).toBe("opencode-go");
    expect(
      (within(functional).getByLabelText("Model") as HTMLSelectElement).value,
    ).toBe("deepseek-v4.1-flash");
    expect(
      (within(functional).getByLabelText("Thinking") as HTMLSelectElement)
        .value,
    ).toBe("medium");
    expect(within(functional).getByText("Inherits base route")).toBeDefined();
    expect(
      within(functional).getByText(
        "Inherits opencode-go/deepseek-v4.1-flash · thinking Medium",
      ),
    ).toBeDefined();
    expect(
      within(functional)
        .getByRole("button", {
          name: "Clear override",
        })
        .hasAttribute("disabled"),
    ).toBe(true);
    expect(overrides.textContent).not.toContain(
      ["semantic", "reviewer"].join("_"),
    );
    expect(overrides.textContent).not.toContain(
      ["reviewer", "security"].join("_"),
    );
  });

  it("selects provider, model and thinking with dropdowns and saves the exact override payload", async () => {
    const user = userEvent.setup();
    const overrides = await openReviewerOverrides(user);
    const functional = within(overrides).getByTestId(
      "reviewer-override-functional",
    );
    const provider = within(functional).getByLabelText(
      "Provider",
    ) as HTMLSelectElement;
    const model = within(functional).getByLabelText(
      "Model",
    ) as HTMLSelectElement;
    const thinking = within(functional).getByLabelText(
      "Thinking",
    ) as HTMLSelectElement;

    await user.selectOptions(provider, "codex");
    expect(model.value).toBe("gpt-6-luna");
    expect(
      within(model)
        .getAllByRole("option")
        .map((option) => (option as HTMLOptionElement).value),
    ).toEqual(["", "gpt-6-luna"]);

    await user.selectOptions(thinking, "high");
    await user.click(
      within(functional).getByRole("button", { name: "Save override" }),
    );

    await waitFor(() =>
      expect(mocks.updateAgentReviewerRouteOverride).toHaveBeenCalledWith(
        "functional",
        {
          expectedRevision: null,
          provider: "codex",
          model: "gpt-6-luna",
          thinking: "high",
        },
      ),
    );
    await within(functional).findByText("Override saved at revision 1.");
    expect(within(functional).getByText("Explicit override")).toBeDefined();
    expect(
      (within(functional).getByLabelText("Provider") as HTMLSelectElement)
        .value,
    ).toBe("codex");
    expect(
      (within(functional).getByLabelText("Model") as HTMLSelectElement).value,
    ).toBe("gpt-6-luna");
    expect(
      (within(functional).getByLabelText("Thinking") as HTMLSelectElement)
        .value,
    ).toBe("high");

    const security = within(overrides).getByTestId(
      "reviewer-override-security",
    );
    await user.selectOptions(
      within(security).getByLabelText("Thinking") as HTMLSelectElement,
      "low",
    );
    await user.click(
      within(security).getByRole("button", { name: "Save override" }),
    );
    await waitFor(() =>
      expect(mocks.updateAgentReviewerRouteOverride).toHaveBeenLastCalledWith(
        "security",
        {
          expectedRevision: 1,
          provider: "codex",
          model: "gpt-6-luna",
          thinking: "low",
        },
      ),
    );
  });

  it("clears an explicit reviewer override back to the inherited base route", async () => {
    const user = userEvent.setup();
    const overrides = await openReviewerOverrides(user);
    const security = within(overrides).getByTestId(
      "reviewer-override-security",
    );
    await user.click(
      within(security).getByRole("button", { name: "Clear override" }),
    );
    await waitFor(() =>
      expect(mocks.clearAgentReviewerRouteOverride).toHaveBeenCalledWith(
        "security",
        1,
      ),
    );
    await within(security).findByText(
      "Override cleared; inherits the base route.",
    );
    expect(within(security).getByText("Inherits base route")).toBeDefined();
    expect(
      (within(security).getByLabelText("Provider") as HTMLSelectElement).value,
    ).toBe("opencode-go");
    expect(
      (within(security).getByLabelText("Model") as HTMLSelectElement).value,
    ).toBe("deepseek-v4.1-flash");
    expect(
      (within(security).getByLabelText("Thinking") as HTMLSelectElement).value,
    ).toBe("medium");
    expect(
      within(security)
        .getByRole("button", {
          name: "Clear override",
        })
        .hasAttribute("disabled"),
    ).toBe(true);
  });

  it("shows a typed error and preserves the route when an override endpoint fails", async () => {
    const user = userEvent.setup();
    mocks.updateAgentReviewerRouteOverride.mockRejectedValueOnce(
      new CoreApiError(501, "reviewer override endpoint is not implemented", {
        code: "REVIEWER_OVERRIDE_UNAVAILABLE",
      }),
    );
    const overrides = await openReviewerOverrides(user);
    const functional = within(overrides).getByTestId(
      "reviewer-override-functional",
    );
    await user.selectOptions(
      within(functional).getByLabelText("Thinking") as HTMLSelectElement,
      "low",
    );
    await user.click(
      within(functional).getByRole("button", { name: "Save override" }),
    );
    await within(functional).findByText(
      "Core returned HTTP 501 (REVIEWER_OVERRIDE_UNAVAILABLE): reviewer override endpoint is not implemented",
    );
    expect(within(functional).getByText("Inherits base route")).toBeDefined();
    expect(
      (within(functional).getByLabelText("Thinking") as HTMLSelectElement)
        .value,
    ).toBe("low");

    mocks.clearAgentReviewerRouteOverride.mockRejectedValueOnce(
      new CoreApiError(404, "reviewer override is missing", {
        code: "AGENT_ROLE_UNKNOWN",
      }),
    );
    const security = within(overrides).getByTestId(
      "reviewer-override-security",
    );
    await user.click(
      within(security).getByRole("button", { name: "Clear override" }),
    );
    await within(security).findByText(
      "Core returned HTTP 404 (AGENT_ROLE_UNKNOWN): reviewer override is missing",
    );
    expect(within(security).getByText("Explicit override")).toBeDefined();
  });

  it("shows an honest unavailable state when Core does not expose reviewer overrides", async () => {
    mocks.listAgentRoles.mockResolvedValue({
      roles: cloneRoles().map((role) =>
        role.role === "reviewer"
          ? { ...role, reviewerSpecializationOverrides: null }
          : role,
      ),
    });
    const user = userEvent.setup();
    const overrides = await openReviewerOverrides(user);
    expect(
      within(overrides).getByText(
        /Core did not expose reviewer specialization overrides/,
      ),
    ).toBeDefined();
    expect(within(overrides).queryAllByRole("button").length).toBe(0);
    expect(within(overrides).queryAllByLabelText("Provider").length).toBe(0);
  });

  it("enforces the exact role, runtime and supervisor limit boundaries", () => {
    const triage = rolesFixture.find((role) => role.role === "triage");
    expect(triage).toBeDefined();
    const base = roleDraftFromRoute(
      (triage as AgentRoleConfigView).configuredRoute,
    );
    const roleErrors = (patch: Partial<typeof base>) =>
      validateAgentRoleDraft({ ...base, ...patch }, capabilitiesFixture, t);
    expect(
      roleErrors({ maxInputTokens: "10000000" }).maxInputTokens,
    ).toBeUndefined();
    expect(
      roleErrors({ maxInputTokens: "10000001" }).maxInputTokens,
    ).toBeDefined();
    expect(
      roleErrors({ maxOutputTokens: "1000000" }).maxOutputTokens,
    ).toBeUndefined();
    expect(
      roleErrors({ maxOutputTokens: "1000001" }).maxOutputTokens,
    ).toBeDefined();
    expect(
      roleErrors({ timeoutSeconds: "3600" }).timeoutSeconds,
    ).toBeUndefined();
    expect(roleErrors({ timeoutSeconds: "3601" }).timeoutSeconds).toBeDefined();
    expect(roleErrors({ maxRetries: "10" }).maxRetries).toBeUndefined();
    expect(roleErrors({ maxRetries: "11" }).maxRetries).toBeDefined();
    expect(roleErrors({ maxConcurrency: "32" }).maxConcurrency).toBeUndefined();
    expect(roleErrors({ maxConcurrency: "33" }).maxConcurrency).toBeDefined();

    const runtime = runtimeDraftFromPolicy(
      runtimePolicyFixture.effectivePolicy,
    );
    expect(
      validateRuntimeDraft({ ...runtime, maxImplementerConcurrency: "32" }, t)
        .maxImplementerConcurrency,
    ).toBeUndefined();
    expect(
      validateRuntimeDraft({ ...runtime, maxImplementerConcurrency: "33" }, t)
        .maxImplementerConcurrency,
    ).toBeDefined();
    expect(
      validateRuntimeDraft({ ...runtime, defaultTimeoutSeconds: "3600" }, t)
        .defaultTimeoutSeconds,
    ).toBeUndefined();
    expect(
      validateRuntimeDraft({ ...runtime, defaultTimeoutSeconds: "3601" }, t)
        .defaultTimeoutSeconds,
    ).toBeDefined();
    expect(
      validateRuntimeDraft({ ...runtime, defaultMaxRetries: "10" }, t)
        .defaultMaxRetries,
    ).toBeUndefined();
    expect(
      validateRuntimeDraft({ ...runtime, defaultMaxRetries: "11" }, t)
        .defaultMaxRetries,
    ).toBeDefined();
    expect(
      validateRuntimeDraft({ ...runtime, handoffTtlSeconds: "86400" }, t)
        .handoffTtlSeconds,
    ).toBeUndefined();
    expect(
      validateRuntimeDraft({ ...runtime, handoffTtlSeconds: "86401" }, t)
        .handoffTtlSeconds,
    ).toBeDefined();
    expect(
      validateRuntimeDraft({ ...runtime, noProgressThresholdPercent: "100" }, t)
        .noProgressThresholdPercent,
    ).toBeUndefined();
    expect(
      validateRuntimeDraft({ ...runtime, noProgressThresholdPercent: "101" }, t)
        .noProgressThresholdPercent,
    ).toBeDefined();

    const supervisor = supervisorDraftFromPolicy(
      supervisorPolicyFixture.effectivePolicy,
    );
    expect(
      validateSupervisorDraft(
        { ...supervisor, noProgressPercent: "100" },
        supervisorPolicyFixture,
        t,
      ).noProgressPercent,
    ).toBeUndefined();
    expect(
      validateSupervisorDraft(
        { ...supervisor, noProgressPercent: "101" },
        supervisorPolicyFixture,
        t,
      ).noProgressPercent,
    ).toBeDefined();
    expect(
      validateSupervisorDraft(
        { ...supervisor, maxInterventionsPerCampaign: "0" },
        supervisorPolicyFixture,
        t,
      ).maxInterventionsPerCampaign,
    ).toBeDefined();
    expect(
      validateSupervisorDraft(
        { ...supervisor, maxInterventionsPerCampaign: "100" },
        supervisorPolicyFixture,
        t,
      ).maxInterventionsPerCampaign,
    ).toBeUndefined();
    expect(
      validateSupervisorDraft(
        { ...supervisor, maxInterventionsPerCampaign: "101" },
        supervisorPolicyFixture,
        t,
      ).maxInterventionsPerCampaign,
    ).toBeDefined();
    expect(
      validateSupervisorDraft(
        { ...supervisor, cooldownSeconds: "86400" },
        supervisorPolicyFixture,
        t,
      ).cooldownSeconds,
    ).toBeUndefined();
    expect(
      validateSupervisorDraft(
        { ...supervisor, cooldownSeconds: "86401" },
        supervisorPolicyFixture,
        t,
      ).cooldownSeconds,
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
    for (const label of ["Provider", "Model", "Thinking"]) {
      const control = within(editor).getByLabelText(label);
      expect(control.tagName).toBe("SELECT");
      expect(control.hasAttribute("list")).toBe(false);
    }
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
    const enabledCheckbox = within(editor).getByRole("checkbox", {
      name: "Enabled",
    });
    expect(enabledCheckbox.getAttribute("aria-describedby")).toContain(
      "-enabled-help",
    );

    await user.selectOptions(
      within(editor).getByLabelText("Provider"),
      "codex",
    );
    await user.selectOptions(within(editor).getByLabelText("Thinking"), "high");
    fireEvent.change(within(editor).getByLabelText("Base URL"), {
      target: { value: "https://gateway.example.com/v1" },
    });
    fireEvent.change(within(editor).getByLabelText("Max input tokens"), {
      target: { value: "80000" },
    });
    fireEvent.change(within(editor).getByLabelText("Max output tokens"), {
      target: { value: "16000" },
    });
    fireEvent.change(within(editor).getByLabelText("Timeout (seconds)"), {
      target: { value: "240" },
    });
    fireEvent.change(within(editor).getByLabelText("Max retries"), {
      target: { value: "4" },
    });
    fireEvent.change(within(editor).getByLabelText("Max concurrency"), {
      target: { value: "3" },
    });
    await user.selectOptions(
      within(editor).getByLabelText("Fallback policy"),
      "DECLARED_ROUTE",
    );
    await user.selectOptions(
      within(editor).getByLabelText("Fallback provider"),
      "opencode-go",
    );
    await user.selectOptions(
      within(editor).getByLabelText("Fallback model"),
      "deepseek-v4.1-flash",
    );
    await user.selectOptions(
      within(editor).getByLabelText("Fallback thinking"),
      "low",
    );
    await user.click(
      within(editor).getByRole("button", { name: "Save revision" }),
    );

    await waitFor(() => expect(mocks.updateAgentRole).toHaveBeenCalled());
    const [role, revision, input] = mocks.updateAgentRole.mock.calls[0];
    expect(role).toBe("implementer");
    expect(revision).toBe(3);
    expect(input).toMatchObject({
      enabled: true,
      provider: "codex",
      model: "gpt-6-luna",
      baseUrl: "https://gateway.example.com/v1",
      thinking: "high",
      maxInputTokens: 80000,
      maxOutputTokens: 16000,
      timeoutSeconds: 240,
      maxRetries: 4,
      maxConcurrency: 3,
      fallbackPolicy: "DECLARED_ROUTE",
      fallback: {
        provider: "opencode-go",
        model: "deepseek-v4.1-flash",
        thinking: "low",
      },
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

  it("shows default route values and explains a disabled probe", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    await user.click(
      within(
        screen.getByText("Triage").closest("tr") as HTMLTableRowElement,
      ).getByRole("button", { name: "Edit" }),
    );
    const editor = await screen.findByTestId("agent-role-editor");
    expect(within(editor).getByText("Default route values")).toBeDefined();
    expect(within(editor).getAllByText("90,000").length).toBeGreaterThan(0);
    expect(
      (
        within(editor).getByRole("button", {
          name: "Run capability probe",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    expect(
      within(editor).getByText(/Select a provider and model before probing/),
    ).toBeDefined();
  });

  it("moves focus to the first invalid field", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");
    const input = within(editor).getByLabelText("Max input tokens");
    await user.clear(input);
    await user.type(input, "0");
    await user.click(
      within(editor).getByRole("button", { name: "Save revision" }),
    );
    await waitFor(() => expect(document.activeElement).toBe(input));
  });

  it("warns before switching roles discards unsaved edits", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");
    await user.selectOptions(within(editor).getByLabelText("Thinking"), "high");

    await user.click(
      within(
        screen.getByText("Implementer").closest("tr") as HTMLTableRowElement,
      ).getByRole("button", { name: "Edit" }),
    );
    expect(
      screen.getByText(/Switching to Implementer discards unsaved edits/),
    ).toBeDefined();
    expect(
      within(editor).getByRole("heading", { name: "Lead Coordinator" }),
    ).toBeDefined();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(
      screen.queryByText(/Switching to Implementer discards unsaved edits/),
    ).toBeNull();

    await user.click(
      within(
        screen.getByText("Implementer").closest("tr") as HTMLTableRowElement,
      ).getByRole("button", { name: "Edit" }),
    );
    await user.click(
      screen.getByRole("button", {
        name: "Switch role and discard edits",
      }),
    );
    expect(
      within(await screen.findByTestId("agent-role-editor")).getByRole(
        "heading",
        { name: "Implementer" },
      ),
    ).toBeDefined();
  });

  it("keeps the role draft when only the language changes", async () => {
    const user = userEvent.setup();
    render(
      <I18nProvider initialLocale="en">
        <MemoryRouter initialEntries={["/settings?tab=agents&role=lead"]}>
          <LanguageSwitcher />
          <AgentRoles />
        </MemoryRouter>
      </I18nProvider>,
    );
    const editor = await screen.findByTestId("agent-role-editor");
    await user.selectOptions(within(editor).getByLabelText("Thinking"), "high");
    const calls = mocks.listAgentRoles.mock.calls.length;
    await user.selectOptions(screen.getByLabelText("Interface language"), "es");
    await screen.findByRole("heading", { name: "Roles de agente y políticas" });
    expect(mocks.listAgentRoles.mock.calls.length).toBe(calls);
    expect(
      (
        within(screen.getByTestId("agent-role-editor")).getByLabelText(
          "Thinking",
        ) as HTMLSelectElement
      ).value,
    ).toBe("high");
  });

  it("warns before a refresh discards unsaved role edits", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");
    await user.selectOptions(within(editor).getByLabelText("Thinking"), "high");
    const calls = mocks.listAgentRoles.mock.calls.length;
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    expect(screen.getByText(/Refresh replaces unsaved edits/)).toBeDefined();
    expect(mocks.listAgentRoles.mock.calls.length).toBe(calls);
    await user.click(
      screen.getByRole("button", { name: "Refresh and discard edits" }),
    );
    await waitFor(() =>
      expect(mocks.listAgentRoles.mock.calls.length).toBe(calls + 1),
    );
  });

  it("keeps a role's dirty state and audit after a late save of another role", async () => {
    const user = userEvent.setup();
    const save = deferred<AgentRoleConfigView>();
    mocks.updateAgentRole.mockReturnValueOnce(save.promise);
    mocks.agentRoleAudit.mockImplementation(async (role: string) => ({
      audit: [
        {
          ...roleAuditFixture[0],
          role,
          detail: `${role} audit`,
        },
      ],
    }));
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });

    const leadEditor = await screen.findByTestId("agent-role-editor");
    await user.click(
      within(leadEditor).getByRole("button", { name: "Save revision" }),
    );
    await user.click(
      within(
        screen.getByText("Implementer").closest("tr") as HTMLTableRowElement,
      ).getByRole("button", { name: "Edit" }),
    );
    const editor = await screen.findByTestId("agent-role-editor");
    await user.selectOptions(within(editor).getByLabelText("Thinking"), "high");
    expect(
      screen.getByText("Unsaved changes in an editor below."),
    ).toBeDefined();
    expect(await screen.findByText("implementer audit")).toBeDefined();

    const lead = cloneRoles().find((role) => role.role === "lead");
    expect(lead).toBeDefined();
    await act(async () => {
      save.resolve({ ...(lead as AgentRoleConfigView), revision: 4 });
      await Promise.resolve();
    });

    await waitFor(() =>
      expect(
        screen.getByText("Unsaved changes in an editor below."),
      ).toBeDefined(),
    );
    expect(screen.getByText("implementer audit")).toBeDefined();
    expect(screen.queryByText("lead audit")).toBeNull();
    const calls = mocks.listAgentRoles.mock.calls.length;
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    expect(screen.getByText(/Refresh replaces unsaved edits/)).toBeDefined();
    expect(mocks.listAgentRoles.mock.calls.length).toBe(calls);
  });

  it("disables the editor and matrix while a refresh is in flight", async () => {
    const user = userEvent.setup();
    const refresh = deferred<{ roles: AgentRoleConfigView[] }>();
    mocks.listAgentRoles
      .mockResolvedValueOnce({ roles: cloneRoles() })
      .mockReturnValueOnce(refresh.promise);
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    let editor = await screen.findByTestId("agent-role-editor");
    const input = within(editor).getByLabelText("Max input tokens");
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() =>
      expect(
        ((input as HTMLInputElement).closest("fieldset") as HTMLFieldSetElement)
          .disabled,
      ).toBe(true),
    );
    expect(
      (screen.getAllByRole("button", { name: "Edit" })[0] as HTMLButtonElement)
        .disabled,
    ).toBe(true);

    await act(async () => {
      refresh.resolve({ roles: cloneRoles() });
      await Promise.resolve();
    });
    editor = await screen.findByTestId("agent-role-editor");
    await waitFor(() =>
      expect(
        (within(editor).getByLabelText("Max input tokens") as HTMLInputElement)
          .disabled,
      ).toBe(false),
    );
  });

  it("warns before refresh discards runtime or supervisor policy edits", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    const runtime = await screen.findByTestId("agent-runtime-policy");
    const concurrency = within(runtime).getByLabelText(
      "Max implementer concurrency",
    );
    await user.clear(concurrency);
    await user.type(concurrency, "2");
    const calls = mocks.listAgentRoles.mock.calls.length;
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    expect(screen.getByText(/Refresh replaces unsaved edits/)).toBeDefined();
    expect(mocks.listAgentRoles.mock.calls.length).toBe(calls);
    await user.click(
      screen.getByRole("button", { name: "Refresh and discard edits" }),
    );
    await waitFor(() =>
      expect(mocks.listAgentRoles.mock.calls.length).toBe(calls + 1),
    );
    expect(
      (
        within(
          await screen.findByTestId("agent-runtime-policy"),
        ).getByLabelText("Max implementer concurrency") as HTMLInputElement
      ).value,
    ).toBe("1");

    const supervisor = await screen.findByTestId("agent-supervisor-policy");
    const cooldown = within(supervisor).getByLabelText("Cooldown (seconds)");
    await user.clear(cooldown);
    await user.type(cooldown, "301");
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    expect(screen.getByText(/Refresh replaces unsaved edits/)).toBeDefined();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(
      (
        within(screen.getByTestId("agent-supervisor-policy")).getByLabelText(
          "Cooldown (seconds)",
        ) as HTMLInputElement
      ).value,
    ).toBe("301");
  });

  it("shows a typed 403 failure and recovers on retry", async () => {
    const user = userEvent.setup();
    const { CoreApiError } = await import("../coreApi");
    mocks.updateAgentRole.mockRejectedValueOnce(
      new CoreApiError(403, "Forbidden"),
    );
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");

    await user.click(
      within(editor).getByRole("button", { name: "Save revision" }),
    );
    expect(
      await screen.findByText("Core returned HTTP 403 (—): Forbidden"),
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
      new CoreApiError(409, "agent role revision is stale"),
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

  it("does not leak a stale error from another role", async () => {
    const user = userEvent.setup();
    const { CoreApiError } = await import("../coreApi");
    mocks.updateAgentRole.mockRejectedValueOnce(
      new CoreApiError(409, "agent role revision is stale"),
    );
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });

    await user.click(
      within(
        screen.getByText("Implementer").closest("tr") as HTMLTableRowElement,
      ).getByRole("button", { name: "Edit" }),
    );
    let editor = await screen.findByTestId("agent-role-editor");
    await user.click(
      within(editor).getByRole("button", { name: "Save revision" }),
    );
    expect(
      await screen.findByText(/Another operator changed this revision/),
    ).toBeDefined();

    await user.click(
      within(
        screen
          .getByText("Lead Coordinator")
          .closest("tr") as HTMLTableRowElement,
      ).getByRole("button", { name: "Edit" }),
    );
    editor = await screen.findByTestId("agent-role-editor");
    expect(
      screen.queryByText(/Another operator changed this revision/),
    ).toBeNull();

    await user.click(
      within(
        screen.getByText("Implementer").closest("tr") as HTMLTableRowElement,
      ).getByRole("button", { name: "Edit" }),
    );
    expect(
      screen.queryByText(/Another operator changed this revision/),
    ).toBeNull();

    await user.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() =>
      expect(mocks.listAgentRoles.mock.calls.length).toBeGreaterThan(1),
    );
    expect(
      screen.queryByText(/Another operator changed this revision/),
    ).toBeNull();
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
      within(editor).getByRole("button", { name: "Save revision" }),
    );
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

  it("probes the draft provider and model before saving a fresh role", async () => {
    const user = userEvent.setup();
    const draftResult = probeResult();
    mocks.probeAgentModelCapability.mockImplementationOnce(
      async (provider: string, model: string) => ({
        ...draftResult,
        capability: {
          ...draftResult.capability,
          provider,
          model,
          evidenceRef: "capability-probe:draft-probe",
          lastProbeId: "draft-probe",
        },
      }),
    );
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    await user.click(
      within(
        screen.getByText("Triage").closest("tr") as HTMLTableRowElement,
      ).getByRole("button", { name: "Edit" }),
    );
    const editor = await screen.findByTestId("agent-role-editor");
    await user.selectOptions(
      within(editor).getByLabelText("Provider"),
      "codex",
    );
    await user.selectOptions(
      within(editor).getByLabelText("Model"),
      "gpt-6-luna",
    );
    expect(
      (
        within(editor).getByRole("button", {
          name: "Run capability probe",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);
    await user.click(
      within(editor).getByRole("button", { name: "Run capability probe" }),
    );
    await waitFor(() =>
      expect(mocks.probeAgentModelCapability).toHaveBeenCalledWith(
        "codex",
        "gpt-6-luna",
      ),
    );
    expect(await screen.findByText("Probe PASSED")).toBeDefined();
    expect(
      within(editor).getAllByText(/codex\/gpt-6-luna/).length,
    ).toBeGreaterThan(0);
    expect(mocks.updateAgentRole).not.toHaveBeenCalled();
    await user.click(
      within(editor).getByRole("button", { name: "Save revision" }),
    );
    await waitFor(() => expect(mocks.updateAgentRole).toHaveBeenCalled());
    expect(mocks.updateAgentRole.mock.calls[0][2]).toMatchObject({
      provider: "codex",
      model: "gpt-6-luna",
    });
  });

  it("hides a probe result after the saved route changes", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");

    await user.click(
      within(editor).getByRole("button", { name: "Run capability probe" }),
    );
    expect(await screen.findByText("Probe PASSED")).toBeDefined();
    await user.selectOptions(
      within(editor).getByLabelText("Provider"),
      "codex",
    );
    await user.click(
      within(editor).getByRole("button", { name: "Save revision" }),
    );
    expect(await screen.findByText(/Role revision 4 saved/)).toBeDefined();
    expect(screen.queryByText("Probe PASSED")).toBeNull();
  });

  it("shows a typed probe failure without inventing a result", async () => {
    const user = userEvent.setup();
    const { CoreApiError } = await import("../coreApi");
    mocks.probeAgentModelCapability.mockRejectedValueOnce(
      new CoreApiError(409, "the stored provider credential is required", {
        code: "AGENT_CAPABILITY_PROBE_CREDENTIAL_REQUIRED",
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
        "Probe failed: HTTP 409 (AGENT_CAPABILITY_PROBE_CREDENTIAL_REQUIRED) the stored provider credential is required",
      ),
    ).toBeDefined();
    expect(screen.queryByText("Probe PASSED")).toBeNull();
  });

  it("keeps a single probe in flight and isolates its role result", async () => {
    const user = userEvent.setup();
    const running = deferred<AgentCapabilityProbeResult>();
    mocks.probeAgentModelCapability.mockReturnValueOnce(running.promise);
    renderAgentRoles();
    await screen.findByRole("heading", { name: "Agent roles and policies" });
    const editor = await screen.findByTestId("agent-role-editor");
    await user.click(
      within(editor).getByRole("button", { name: "Run capability probe" }),
    );
    expect(mocks.probeAgentModelCapability).toHaveBeenCalledTimes(1);

    await user.click(
      within(
        screen.getByText("Implementer").closest("tr") as HTMLTableRowElement,
      ).getByRole("button", { name: "Edit" }),
    );
    const implementer = await screen.findByTestId("agent-role-editor");
    await user.click(
      within(implementer).getByRole("button", {
        name: "Run capability probe",
      }),
    );
    expect(mocks.probeAgentModelCapability).toHaveBeenCalledTimes(1);

    running.resolve(probeResult());
    await waitFor(() =>
      expect(mocks.probeAgentModelCapability).toHaveBeenCalledTimes(1),
    );
  });

  it("shows a typed probe-in-flight failure", async () => {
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

  it("renders all supervision policy triggers, limits and modes without an enable toggle", async () => {
    renderAgentRoles();
    const supervisor = await screen.findByTestId("agent-supervisor-policy");
    expect(
      within(supervisor).getByText(/Operation supervision is always active/),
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
      within(supervisor).getByText(/The Operation Manager is read-only/),
    ).toBeDefined();
  });

  it("links the supervision policy to the Operation Manager route editor", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    const supervisor = await screen.findByTestId("agent-supervisor-policy");
    await user.click(
      within(supervisor).getByRole("button", {
        name: "Edit Operation Manager route",
      }),
    );
    const editor = await screen.findByTestId("agent-role-editor");
    expect(
      within(editor).getByRole("heading", { name: "Operation Manager" }),
    ).toBeDefined();
  });

  it("blocks a supervision policy without an active trigger", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    const supervisor = await screen.findByTestId("agent-supervisor-policy");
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
      within(supervisor).getByRole("checkbox", { name: "No progress" }),
    );
    await user.click(
      within(supervisor).getByRole("button", { name: "Save revision" }),
    );
    expect(
      await screen.findByText(
        "Operation supervision requires at least one trigger.",
      ),
    ).toBeDefined();
    expect(mocks.updateAgentSupervisorPolicy).not.toHaveBeenCalled();
  });

  it("saves every supervision policy field without an enabled field", async () => {
    const user = userEvent.setup();
    mocks.getAgentPolicies.mockResolvedValueOnce({
      runtime: runtimePolicyFixture,
      supervisor: configuredSupervisorPolicy(),
    });
    renderAgentRoles();
    const supervisor = await screen.findByTestId("agent-supervisor-policy");
    await user.selectOptions(
      within(supervisor).getByLabelText("Intervention mode"),
      "PROPOSAL_WITH_BOUNDED_PAUSE",
    );
    await user.click(
      within(supervisor).getByRole("button", { name: "Save revision" }),
    );
    await waitFor(() =>
      expect(mocks.updateAgentSupervisorPolicy).toHaveBeenCalledWith(
        2,
        expect.objectContaining({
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
          interventionMode: "PROPOSAL_WITH_BOUNDED_PAUSE",
          cooldownSeconds: 300,
          escalateToOwner: true,
        }),
      ),
    );
    const payload = mocks.updateAgentSupervisorPolicy.mock.calls[0]?.[1];
    expect(payload).not.toHaveProperty("enabled");
  });

  it("rejects a supervision policy when the Operation Manager route is not executable", async () => {
    const user = userEvent.setup();
    renderAgentRoles();
    const panel = await screen.findByTestId("agent-supervisor-policy");
    await user.click(
      within(panel).getByRole("button", { name: "Save revision" }),
    );
    expect(
      await screen.findByText(
        "The Operation Manager route is not executable. Configure and probe it before saving supervision policy.",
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
    expect(screen.getAllByText("Proveedor / modelo").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Explícito").length).toBeGreaterThan(0);
    expect(screen.getByText("Política de runtime")).toBeDefined();
    expect(screen.getByText("Política del supervisor")).toBeDefined();
    expect(screen.getAllByText("Fallo cerrado").length).toBeGreaterThan(0);
  });
});
