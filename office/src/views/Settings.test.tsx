import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { CoreApiError, type ProviderView } from "../coreApi";
import { I18nProvider, type Locale } from "../i18n";
import {
  capabilitiesFixture,
  rolesFixture,
  runtimePolicyFixture,
  supervisorPolicyFixture,
} from "../test/agentRolesFixture";
import { Settings } from "./Settings";

const mocks = vi.hoisted(() => ({
  listProviders: vi.fn(),
  updateProvider: vi.fn(),
  testProvider: vi.fn(),
  listProviderModels: vi.fn(),
  revokeProviderCredential: vi.fn(),
  providerAudit: vi.fn(),
  getProviderFundingStatus: vi.fn(),
  getProviderExtraUsage: vi.fn(),
  declareProviderExtraUsage: vi.fn(),
  revokeProviderExtraUsage: vi.fn(),
  getRuntimeSettings: vi.fn(),
  updateRuntimeSettings: vi.fn(),
  exportPortableConfig: vi.fn(),
  validatePortableConfig: vi.fn(),
  importPortableConfig: vi.fn(),
  getAccessStatus: vi.fn(),
  listExecutionProfiles: vi.fn(),
  listProjects: vi.fn(),
  getProjectExecutionProfile: vi.fn(),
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

vi.mock("../coreApi", () => ({
  coreApi: mocks,
  newIdempotencyKey: () => "idem-test",
  CoreApiError: class CoreApiError extends Error {
    readonly status: number;
    readonly code: string | null = null;
    readonly reason: string | null = null;
    readonly body: unknown = null;
    constructor(status = 500, message = "core error") {
      super(message);
      this.name = "CoreApiError";
      this.status = status;
    }
  },
}));

const provider: ProviderView = {
  provider: "codex",
  kind: "codex",
  displayName: "Codex",
  defaultModel: "gpt-6-luna",
  defaultBaseUrl: "https://api.openai.com/v1",
  authModes: ["API_KEY", "CHATGPT_OAUTH"],
  chatgptOauth: "BLOCKED",
  status: "DETERMINISTIC_ONLY",
  note: "Codex App Server route",
  configured: true,
  enabled: true,
  isDefault: false,
  model: "gpt-6-luna",
  baseUrl: "https://api.openai.com/v1",
  credentialFingerprint: "fingerprint",
  revision: 3,
  updatedAt: "2026-10-27T10:00:00Z",
  modelDiscovery: null,
};

function renderSettings(path = "/settings", locale?: Locale) {
  const content = (
    <MemoryRouter initialEntries={[path]}>
      <Settings />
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

describe("Settings", () => {
  beforeEach(() => {
    localStorage.clear();
    document.documentElement.lang = "en";
    mocks.listProviders.mockReset().mockResolvedValue({
      providers: [provider],
    });
    mocks.updateProvider.mockReset().mockResolvedValue(provider);
    mocks.testProvider.mockReset().mockResolvedValue({
      provider: "codex",
      status: "UNSUPPORTED",
      source: "UNSUPPORTED",
      catalogUrl: null,
      models: [],
      model: "gpt-6-luna",
      modelAvailable: false,
      detail: "the Codex App Server adapter exposes no model catalog",
      discoveredAt: "2026-10-27T10:00:00Z",
      lastKnown: null,
      credentialSignal: "NOT_OBSERVED",
      credential: {
        presence: "CONFIGURED",
        validation: "NOT_OBSERVED",
        detail: "test fixture",
      },
      inference: { status: "NOT_TESTED", detail: "test fixture" },
    });
    mocks.listProviderModels.mockReset().mockResolvedValue({
      provider: "codex",
      status: "AVAILABLE",
      source: "OPENAI_MODELS_ENDPOINT",
      catalogUrl: "https://api.openai.com/v1/models",
      models: ["gpt-6-luna", "gpt-6-sol"],
      detail: "2 model(s) discovered",
      discoveredAt: "2026-10-27T10:00:00Z",
      lastKnown: null,
      credentialSignal: "NOT_OBSERVED",
      adapter: "codex",
      credential: {
        presence: "CONFIGURED",
        validation: "NOT_OBSERVED",
        detail: "test fixture",
      },
      inference: { status: "NOT_TESTED", detail: "test fixture" },
    });
    mocks.revokeProviderCredential.mockReset().mockResolvedValue({
      ...provider,
      configured: false,
      enabled: false,
    });
    mocks.getProviderFundingStatus.mockReset().mockResolvedValue({
      scope: "UNSCOPED_PROVIDER_STATUS",
      requestScoped: false,
      provider: "codex",
      kind: "codex",
      route: "CHATGPT_PLAN_INCLUDED",
      configured: true,
      enabled: true,
      model: "gpt-6-luna",
      settingsRevision: 3,
      authenticationClass: "API_KEY",
      coreVerifiable: false,
      admissible: false,
      entitlement: "NOT_RECORDED",
      extraUsage: "OWNER_ASSUMED_DISABLED_PENDING_ADMISSION",
      balanceFallback: "NOT_RECORDED",
      noChargeRoute: "EXACT_SUBSCRIPTION_ROUTE_ONLY",
      quota: {
        state: "UNKNOWN",
        reason: "NO_PROVIDER_QUOTA_OBSERVATION_REQUIRED",
      },
      missingEvidence: [
        "OWNER_CONFIRMED_EXTRA_USAGE_ASSUMPTION",
        "EXPLICIT_BOUNDED_SUBSCRIPTION_ADMISSION",
      ],
      note: "UNSCOPED PROVIDER STATUS: this projection cannot decide a request or Campaign.",
    });
    mocks.getProviderExtraUsage
      .mockReset()
      .mockRejectedValue(new CoreApiError(404, "record not found"));
    const runtimeSettings = {
      officePort: 8893,
      storage: {
        eventPageSize: 200,
        projectTreePageSize: 500,
        projectRefPageSize: 200,
        traceEventLimit: 200,
        stageTelemetryLimit: 500,
        maxPayloadBytes: 1_048_576,
        retentionDays: null,
      },
      progress: {
        enabled: true,
        identicalFailureThreshold: 3,
        noDeltaThreshold: 4,
        action: "DIAGNOSE" as const,
      },
      environmentBuilder: {
        defaultPlatform: "x86_64-linux",
        platforms: ["x86_64-linux"],
      },
      updatedAt: "2026-12-24T12:00:00Z",
    };
    mocks.getRuntimeSettings.mockReset().mockResolvedValue(runtimeSettings);
    mocks.updateRuntimeSettings.mockReset().mockResolvedValue(runtimeSettings);
    mocks.getAccessStatus.mockReset().mockResolvedValue({
      local: { status: "LOOPBACK" },
      tailscale: {
        enabled: false,
        status: "DISABLED",
        httpsEndpoint: null,
        error: null,
      },
    });
    mocks.providerAudit.mockReset().mockResolvedValue({
      audit: [
        {
          auditId: "audit-1",
          provider: "codex",
          revision: 3,
          action: "UPDATE",
          actor: "owner",
          detail: "route updated",
          createdAt: "2026-10-27T10:00:00Z",
        },
      ],
    });
    mocks.listExecutionProfiles.mockReset().mockResolvedValue({
      profiles: [],
      supportedRoutes: [
        { provider: "opencode-go", model: "deepseek-v4.1-flash" },
      ],
    });
    mocks.listProjects.mockReset().mockResolvedValue([]);
    mocks.getProjectExecutionProfile.mockReset().mockResolvedValue(null);
    mocks.listAgentRoles.mockReset().mockResolvedValue({ roles: rolesFixture });
    mocks.listAgentModelCapabilities
      .mockReset()
      .mockResolvedValue({ capabilities: capabilitiesFixture });
    mocks.getAgentPolicies.mockReset().mockResolvedValue({
      runtime: runtimePolicyFixture,
      supervisor: supervisorPolicyFixture,
    });
    mocks.agentRoleAudit.mockReset().mockResolvedValue({ audit: [] });
    mocks.agentRuntimePolicyAudit.mockReset().mockResolvedValue({ audit: [] });
    mocks.agentSupervisorPolicyAudit
      .mockReset()
      .mockResolvedValue({ audit: [] });
  });

  it("separates catalog, credential and proven inference", async () => {
    renderSettings();
    await screen.findByRole("heading", { name: "Settings" });
    expect(screen.getByText("Codex")).toBeDefined();
    expect(screen.getByText("Provider authorization")).toBeDefined();
    expect(screen.getByText("Blocked")).toBeDefined();
    expect(screen.getAllByText("Model catalog").length).toBeGreaterThan(0);
    expect(screen.getByText("Credential")).toBeDefined();
    expect(screen.getByText("Coding inference")).toBeDefined();
    expect(screen.getByText(/No paid inference is authorized/)).toBeDefined();
    expect(screen.getByText("credential configured")).toBeDefined();
    expect(
      screen.getByText(/No catalog endpoint has been evaluated/),
    ).toBeDefined();
    expect(screen.queryByText("Pricing metadata")).toBeNull();
    expect(screen.queryByLabelText("Max turns")).toBeNull();
    expect(screen.queryByLabelText("Max cost (micros)")).toBeNull();
    expect(screen.queryByLabelText("Input micros / million")).toBeNull();
    expect(screen.queryByLabelText("Output micros / million")).toBeNull();
    await userEvent.click(await screen.findByText("Configuration audit (1)"));
    expect(screen.getByText("route updated")).toBeDefined();
  });

  it("discovers the real provider model catalog and selects a model", async () => {
    renderSettings();
    await screen.findByRole("heading", { name: "Settings" });
    expect(screen.getByText(/No model discovery is recorded/)).toBeDefined();
    await userEvent.click(
      screen.getByRole("button", { name: "Discover models" }),
    );
    await waitFor(() =>
      expect(mocks.listProviderModels).toHaveBeenCalledWith("codex"),
    );
    expect(
      screen.getAllByText(/2 model\(s\) discovered/).length,
    ).toBeGreaterThan(0);
    await userEvent.type(
      screen.getByLabelText("Search catalogued models"),
      "sol",
    );
    const selector = screen.getByLabelText("Model") as HTMLSelectElement;
    expect(
      Array.from(selector.options).map((option) => option.value),
    ).toContain("gpt-6-sol");
    await userEvent.selectOptions(selector, "gpt-6-sol");
    expect(selector.value).toBe("gpt-6-sol");
  });

  it("keeps base URL and raw model ID in explicit advanced configuration", async () => {
    renderSettings();
    await screen.findByRole("heading", { name: "Settings" });
    expect(screen.getByLabelText("Model")).toBeDefined();
    const advanced = screen
      .getByText("Advanced manual route")
      .closest("details");
    expect(advanced?.open).toBe(false);
    expect(
      screen.getByLabelText("Advanced: manual model ID (unverified)"),
    ).toBeDefined();
    expect(screen.queryByText("Use")).toBeNull();
  });

  it("does not call a missing catalog an invalid credential", async () => {
    mocks.listProviderModels.mockResolvedValue({
      provider: "codex",
      status: "ENDPOINT_UNSUPPORTED",
      source: "OPENAI_MODELS_ENDPOINT",
      catalogUrl: "https://api.openai.com/v1/models",
      models: [],
      detail:
        "provider does not expose a model catalog at the configured catalog URL (HTTP 404); the endpoint is absent and this response does not evaluate the credential",
      discoveredAt: "2026-10-27T10:00:00Z",
      lastKnown: null,
      credentialSignal: "NOT_OBSERVED",
      adapter: "codex",
      credential: {
        presence: "CONFIGURED",
        validation: "NOT_OBSERVED",
        detail: "test fixture",
      },
      inference: { status: "NOT_TESTED", detail: "test fixture" },
    });
    renderSettings();
    await screen.findByRole("heading", { name: "Settings" });
    await userEvent.click(
      screen.getByRole("button", { name: "Discover models" }),
    );
    expect(
      await screen.findByText(/does not publish a model catalog/),
    ).toBeDefined();
    expect(screen.queryByText(/invalid credential/i)).toBeNull();
    expect(screen.queryByText(/token is invalid/i)).toBeNull();
    expect(
      screen.getAllByText(/does not evaluate the credential/).length,
    ).toBeGreaterThan(0);
  });

  it("offers an accessible language switch without leaving the Settings route", async () => {
    renderSettings("/settings?tab=runtime", "en");
    expect(
      await screen.findByRole("heading", { name: "Language" }),
    ).toBeDefined();
    const select = screen.getByLabelText("Interface language");

    for (
      let step = 0;
      step < 4 && document.activeElement !== select;
      step += 1
    ) {
      await userEvent.tab();
    }
    expect(document.activeElement).toBe(select);
    await userEvent.selectOptions(select, "es");

    expect(screen.getByRole("heading", { name: "Idioma" })).toBeDefined();
    expect(screen.getByLabelText("Idioma de la interfaz")).toBeDefined();
    expect(
      screen
        .getByRole("tab", { name: "Política del entorno" })
        .getAttribute("aria-selected"),
    ).toBe("true");
    expect(
      screen.getByRole("heading", { name: "Política de revisión y entorno" }),
    ).toBeDefined();
    expect(document.documentElement.lang).toBe("es");
    await waitFor(() =>
      expect(localStorage.getItem("factory-office-locale")).toBe("es"),
    );
  });

  it("requires inline confirmation before revoking a credential", async () => {
    renderSettings();
    await screen.findByRole("heading", { name: "Settings" });
    await userEvent.click(
      screen.getByRole("button", { name: "Revoke credential" }),
    );
    expect(
      screen.getByText(/Core will disable this provider route/),
    ).toBeDefined();
    await userEvent.click(
      screen.getByRole("button", { name: "Confirm revocation" }),
    );
    await waitFor(() =>
      expect(mocks.revokeProviderCredential).toHaveBeenCalledWith("codex"),
    );
  });

  it("saves a replacement credential without echoing it back", async () => {
    renderSettings();
    await screen.findByRole("heading", { name: "Settings" });
    const credential = screen.getByLabelText(
      "Replace credential (leave blank to keep current)",
    );
    await userEvent.type(credential, "secret-provider-key");
    await userEvent.click(
      screen.getByRole("button", { name: "Save configuration" }),
    );
    await waitFor(() =>
      expect(mocks.updateProvider).toHaveBeenCalledWith(
        "codex",
        expect.objectContaining({ credential: "secret-provider-key" }),
      ),
    );
    await waitFor(() =>
      expect(screen.queryByDisplayValue("secret-provider-key")).toBeNull(),
    );
  });

  it("shows and raises the Core provider output bound", async () => {
    const user = userEvent.setup();
    const boundedProvider: ProviderView = {
      ...provider,
      maxInputTokens: 60_000,
      maxOutputTokens: 12_000,
      leadOutputTokens: 16_384,
      leadRetryOutputTokens: 32_768,
    };
    mocks.listProviders.mockResolvedValue({ providers: [boundedProvider] });
    mocks.updateProvider.mockResolvedValue(boundedProvider);
    renderSettings();
    await screen.findByRole("heading", { name: "Settings" });
    const output = screen.getByLabelText("Max output tokens");
    expect((output as HTMLInputElement).value).toBe("12000");
    await user.clear(output);
    await user.type(output, "32768");
    await user.click(
      screen.getByRole("button", { name: "Save configuration" }),
    );
    await waitFor(() =>
      expect(mocks.updateProvider).toHaveBeenCalledWith(
        "codex",
        expect.objectContaining({ maxOutputTokens: 32_768 }),
      ),
    );
    // Only the changed bound is submitted, so an unchanged concurrent value is
    // not overwritten by this save.
    const payload = mocks.updateProvider.mock.calls[0][1] as Record<
      string,
      unknown
    >;
    expect(payload).not.toHaveProperty("maxInputTokens");
  });

  it("shows the structured Lead requirement without duplicating Core policy", async () => {
    mocks.listProviders.mockResolvedValue({
      providers: [
        {
          ...provider,
          maxOutputTokens: 12_000,
          leadOutputTokens: 16_384,
          leadRetryOutputTokens: 32_768,
        },
      ],
    });
    renderSettings();
    await screen.findByRole("heading", { name: "Settings" });
    expect(screen.getByText(/16384 output tokens per call/i)).toBeDefined();
    expect(screen.getByText(/32768-token ceiling/i)).toBeDefined();
    expect(
      screen.getByText(/accepts a positive value even below/i),
    ).toBeDefined();
  });

  it("refuses a non-positive provider bound without calling Core", async () => {
    const boundedProvider: ProviderView = {
      ...provider,
      maxOutputTokens: 12_000,
    };
    mocks.listProviders.mockResolvedValue({ providers: [boundedProvider] });
    renderSettings();
    await screen.findByRole("heading", { name: "Settings" });
    const output = screen.getByLabelText("Max output tokens");
    await userEvent.clear(output);
    await userEvent.type(output, "0");
    await userEvent.click(
      screen.getByRole("button", { name: "Save configuration" }),
    );
    expect(
      await screen.findByText(
        /must be a whole number of tokens greater than zero/i,
        undefined,
        { timeout: 5_000 },
      ),
    ).toBeDefined();
    expect(mocks.updateProvider).not.toHaveBeenCalled();
  });

  it("does not invent provider bounds Core did not report", async () => {
    renderSettings();
    await screen.findByRole("heading", { name: "Settings" });
    await userEvent.click(
      screen.getByRole("button", { name: "Save configuration" }),
    );
    await waitFor(() => expect(mocks.updateProvider).toHaveBeenCalled());
    const payload = mocks.updateProvider.mock.calls[0][1] as Record<
      string,
      unknown
    >;
    expect(payload).not.toHaveProperty("maxInputTokens");
    expect(payload).not.toHaveProperty("maxOutputTokens");
  });

  it("shows an audit read failure as unknown, not empty", async () => {
    mocks.providerAudit.mockRejectedValue(new Error("audit unavailable"));
    renderSettings();
    await screen.findByRole("heading", { name: "Settings" });
    await userEvent.click(screen.getByText("Configuration audit (0)"));
    expect(screen.getByText(/unknown, not empty/)).toBeDefined();
  });

  it("deep-links to execution profiles without rendering provider settings", async () => {
    renderSettings("/settings?tab=profiles");
    await screen.findByRole("heading", {
      name: "Execution profiles (0)",
    });
    expect(
      screen
        .getByRole("tab", { name: "Execution profiles" })
        .getAttribute("aria-selected"),
    ).toBe("true");
    expect(mocks.listExecutionProfiles).toHaveBeenCalled();
    // The profile editor needs the non-secret provider catalog to build its
    // role matrix, but the provider settings cards are not rendered here.
    expect(screen.queryByText("Model catalog")).toBeNull();
    expect(
      screen.queryByRole("button", { name: "Discover models" }),
    ).toBeNull();
  });

  it("deep-links to the runtime editor and portable configuration controls", async () => {
    renderSettings("/settings?tab=runtime");
    await screen.findByRole("heading", {
      name: "Review and runtime policy",
    });
    expect(
      screen
        .getByRole("tab", { name: "Runtime policy" })
        .getAttribute("aria-selected"),
    ).toBe("true");
    expect(
      screen.getByText(/always enabled for every candidate/i),
    ).toBeDefined();
    expect(
      screen.queryByLabelText(
        "Enable semantic Reviewer model calls (paid provider route)",
      ),
    ).toBeNull();
    expect(
      await screen.findByRole("heading", { name: "Runtime settings" }),
    ).toBeDefined();
    expect(
      screen.getByRole("button", { name: "Save runtime settings" }),
    ).toBeDefined();
    expect(
      screen.getByRole("heading", { name: "Portable configuration" }),
    ).toBeDefined();
    expect(mocks.getRuntimeSettings).toHaveBeenCalled();
    expect(mocks.listProviders).not.toHaveBeenCalled();
  });

  it("deep-links to the simplified access status without enrollment controls", async () => {
    renderSettings("/settings?tab=access");
    expect(
      await screen.findByRole("heading", { name: "Local access" }),
    ).toBeDefined();
    expect(
      screen.getByRole("tab", { name: "Access" }).getAttribute("aria-selected"),
    ).toBe("true");
    expect(screen.getByText("LOOPBACK")).toBeDefined();
    expect(screen.queryByText(/Enrolled devices/)).toBeNull();
    expect(screen.queryByText(/Pair device/)).toBeNull();
    expect(mocks.getAccessStatus).toHaveBeenCalled();
  });

  it("discovers the Agents tab and opens it from the deep link", async () => {
    renderSettings("/settings?tab=agents");
    expect(
      await screen.findByRole("heading", { name: "Agent roles and policies" }),
    ).toBeDefined();
    expect(
      screen.getByRole("tab", { name: "Agents" }).getAttribute("aria-selected"),
    ).toBe("true");
    expect(screen.getAllByText("Lead Coordinator").length).toBeGreaterThan(0);
    expect(
      screen.getByRole("heading", { name: "Runtime policy" }),
    ).toBeDefined();
    expect(
      screen.getByRole("heading", { name: "Supervisor policy" }),
    ).toBeDefined();
  });
});
