import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ModelCallRecord } from "../coreApi";
import { I18nProvider, type Locale } from "../i18n";
import { Runtime } from "./Runtime";

const mocks = vi.hoisted(() => ({
  health: vi.fn(),
  listWorkers: vi.fn(),
  listProviderSessions: vi.fn(),
  listModelCalls: vi.fn(),
  listUnresolvedModelCalls: vi.fn(),
  getObservability: vi.fn(),
  getRuntimeSettings: vi.fn(),
  getToolGatewayStatus: vi.fn(),
  resolveModelCall: vi.fn(),
}));

vi.mock("../coreApi", () => ({
  coreApi: mocks,
  CoreApiError: class CoreApiError extends Error {},
}));

const unresolvedCall: ModelCallRecord = {
  reservation_id: "reservation-1",
  role: "reviewer",
  principal_id: "reviewer",
  project_id: "project-1",
  objective_id: "candidate-1",
  scope_id: "candidate-1",
  provider: "opencode-go",
  model: "deepseek-v4.1-flash",
  purpose: "agent:reviewer:factory.review_receipt.v1",
  request_sha256: "a".repeat(64),
  input_tokens: 0,
  output_tokens: 0,
  total_tokens: 0,
  cost_micros: 0,
  max_cost_micros: 500000,
  usage_known: false,
  state: "AMBIGUOUS",
  error: "reservation expired before settlement",
  created_at: "2026-10-27T10:00:00Z",
  updated_at: "2026-10-27T10:01:00Z",
};

function renderRuntime(path = "/runtime", locale?: Locale) {
  const content = (
    <MemoryRouter initialEntries={[path]}>
      <Runtime />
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

describe("Runtime", () => {
  beforeEach(() => {
    localStorage.clear();
    document.documentElement.lang = "en";
    mocks.health.mockReset().mockResolvedValue({
      healthy: true,
      version: "0.1.0",
    });
    mocks.listWorkers
      .mockReset()
      .mockResolvedValue([
        { worker_id: "worker-1", updated_at: "2026-10-27T10:00:00Z" },
      ]);
    mocks.listProviderSessions.mockReset().mockResolvedValue([]);
    mocks.listModelCalls.mockReset().mockResolvedValue([unresolvedCall]);
    mocks.listUnresolvedModelCalls
      .mockReset()
      .mockResolvedValue([unresolvedCall]);
    mocks.getObservability.mockReset().mockResolvedValue({
      enabled: false,
      cursor: 0,
      exported: 0,
      dropped: 0,
      failed_attempts: 0,
      pending: 0,
      last_error: null,
    });
    mocks.getRuntimeSettings.mockReset().mockResolvedValue({
      officePort: 8893,
      storage: {
        eventPageSize: 200,
        projectTreePageSize: 500,
        projectRefPageSize: 200,
        traceEventLimit: 200,
        stageTelemetryLimit: 500,
        maxPayloadBytes: 1048576,
        retentionDays: null,
      },
      progress: {
        enabled: true,
        identicalFailureThreshold: 3,
        noDeltaThreshold: 4,
        action: "DIAGNOSE",
      },
      environmentBuilder: {
        defaultPlatform: "x86_64-linux",
        platforms: ["x86_64-linux"],
      },
      updatedAt: "2026-10-27T10:00:00Z",
    });
    mocks.getToolGatewayStatus.mockReset().mockResolvedValue({
      enabled: false,
      servers: [],
      tools: [],
      maxCallsPerMinute: 0,
      recentCalls: [],
    });
    mocks.resolveModelCall.mockReset().mockResolvedValue(undefined);
  });

  it("separates measured, completed and unresolved runtime state", async () => {
    renderRuntime();
    await screen.findByRole("heading", { name: "Activity & telemetry" });
    expect(screen.getByText("Measured tokens")).toBeDefined();
    expect(screen.getAllByText("Completed sessions").length).toBeGreaterThan(0);
    expect(screen.getByText("Unresolved calls")).toBeDefined();
    expect(screen.getByText("Core healthy")).toBeDefined();
    expect(
      screen.getByText(/Supervisor and nested runtime state/),
    ).toBeDefined();

    await userEvent.click(screen.getByRole("tab", { name: /Sessions/ }));
    await screen.findByRole("heading", { name: "Provider sessions (0 shown)" });
    expect(screen.getByText("No matching sessions")).toBeDefined();
  });

  it("renders metrics and navigation in Spanish", async () => {
    renderRuntime("/runtime", "es");
    expect(
      await screen.findByRole("heading", { name: "Actividad y telemetría" }),
    ).toBeDefined();
    expect(screen.getByText("Tokens medidos")).toBeDefined();
    expect(screen.getAllByText("Sesiones completadas").length).toBeGreaterThan(
      0,
    );
    expect(screen.getByRole("tab", { name: /Sesiones/ })).toBeDefined();
    expect(
      screen.getByRole("link", { name: "Bandeja de decisiones" }),
    ).toBeDefined();
    expect(
      screen.getByRole("link", { name: "Abrir llamadas a modelos" }),
    ).toBeDefined();
    expect(document.documentElement.lang).toBe("es");
  });

  it("shows a configured MCP gateway catalog and durable recent calls", async () => {
    mocks.getToolGatewayStatus.mockResolvedValue({
      enabled: true,
      servers: [{ id: "context7", transport: "http" }],
      tools: [
        {
          id: "context7.query-docs",
          server: "context7",
          readOnly: true,
          hint: '{"query": string}',
        },
      ],
      maxCallsPerMinute: 60,
      recentCalls: [
        {
          callId: "call-1",
          workerId: "worker-1",
          attemptId: "attempt-1",
          generation: 1,
          role: "IMPLEMENTER",
          tool: "context7.query-docs",
          argsSha256: "a".repeat(64),
          decision: "ALLOW",
          responseBytes: 128,
          durationMs: 12,
          error: null,
          createdAt: "2026-10-27T10:00:00Z",
        },
      ],
    });
    renderRuntime("/runtime?tab=diagnostics");
    await screen.findByRole("heading", { name: "MCP tool gateway" });
    expect(screen.getAllByText("context7.query-docs").length).toBeGreaterThan(
      0,
    );
    expect(screen.getByText("Read-only")).toBeDefined();
    expect(screen.getByText("Allowed")).toBeDefined();
    expect(screen.getByText("worker-1 · gen 1")).toBeDefined();
  });

  it("explains when the MCP gateway is not configured", async () => {
    renderRuntime("/runtime?tab=diagnostics");
    await screen.findByRole("heading", { name: "MCP tool gateway" });
    expect(
      screen.getByText("MCP tool gateway is not configured"),
    ).toBeDefined();
  });

  it("deep-links directly to Diagnostics", async () => {
    renderRuntime("/runtime?tab=diagnostics");
    await screen.findByRole("heading", { name: "Service boundaries" });
    expect(
      screen
        .getByRole("tab", { name: "Diagnostics" })
        .getAttribute("aria-selected"),
    ).toBe("true");
  });

  it("offers only canonical model roles in the call filter", async () => {
    renderRuntime("/runtime?tab=model-calls");
    await screen.findByRole("heading", {
      name: "Unresolved reservations (1)",
    });
    const select = screen.getByLabelText("Role") as HTMLSelectElement;
    const values = Array.from(select.options).map((option) => option.value);
    expect(values).toEqual(
      expect.arrayContaining([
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
        "evaluation",
      ]),
    );
    expect(values).not.toContain(["semantic", "reviewer"].join("_"));
    expect(
      values.some((value) => value.startsWith(["reviewer", ""].join("_"))),
    ).toBe(false);
  });

  it("shows unresolved reservations and releases only after an explicit reason", async () => {
    renderRuntime("/runtime?tab=model-calls");
    await screen.findByRole("heading", {
      name: "Unresolved reservations (1)",
    });
    const table = screen.getByRole("table");
    expect(table.closest(".table-responsive")).not.toBeNull();
    expect(table.querySelectorAll("tbody td[data-label]").length).toBe(6);
    const reason = screen.getByLabelText("Release reason");
    const release = screen.getByRole("button", { name: "Release reservation" });
    expect(release.hasAttribute("disabled")).toBe(true);
    await userEvent.type(reason, "reservation expired before settlement");
    await userEvent.click(release);
    await waitFor(() =>
      expect(mocks.resolveModelCall).toHaveBeenCalledWith(
        "reservation-1",
        "office-operator",
        "reservation expired before settlement",
      ),
    );
  });
});
