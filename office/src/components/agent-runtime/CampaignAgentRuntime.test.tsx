import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentRuntimeStatusDto } from "../../coreApi";
import { I18nProvider } from "../../i18n";
import { rolesFixture } from "../../test/agentRolesFixture";
import {
  runtimeHandoffDetailFixture,
  runtimeHandoffsFixture,
  runtimeStateFixture,
  runtimeStatusFixture,
  runtimeSupervisionFixture,
} from "../../test/agentRuntimeFixture";
import { CampaignAgentRuntime } from "./CampaignAgentRuntime";

const mocks = vi.hoisted(() => ({
  getCampaignAgentRuntime: vi.fn(),
  listCampaignAgentHandoffs: vi.fn(),
  getCampaignAgentSupervision: vi.fn(),
  listAgentRoles: vi.fn(),
  getAgenticPlan: vi.fn(),
  prepareCampaignAgentRuntime: vi.fn(),
  getCampaignAgentHandoff: vi.fn(),
  replayCampaignAgentHandoff: vi.fn(),
  cancelCampaignAgentHandoff: vi.fn(),
  decideCampaignAgentSupervision: vi.fn(),
  listToolGrants: vi.fn(),
  listToolRequests: vi.fn(),
  listToolOwnerRequests: vi.fn(),
  revokeToolGrant: vi.fn(),
  decideToolOwnerRequest: vi.fn(),
}));

vi.mock("../../coreApi", () => {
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

function statusWith(
  patch: Partial<AgentRuntimeStatusDto> = {},
): AgentRuntimeStatusDto {
  return { ...runtimeStatusFixture, ...patch };
}

function renderRuntime(
  campaignStatus = "AUTHORIZED",
  locale: "en" | "es" = "en",
  planRequestId: string | null = null,
) {
  return render(
    <I18nProvider initialLocale={locale}>
      <CampaignAgentRuntime
        campaignId="campaign-1"
        campaignStatus={campaignStatus}
        planRequestId={planRequestId}
      />
    </I18nProvider>,
  );
}

function mockHappyPath() {
  mocks.getCampaignAgentRuntime.mockResolvedValue(runtimeStatusFixture);
  mocks.listCampaignAgentHandoffs.mockResolvedValue({
    handoffs: runtimeHandoffsFixture,
  });
  mocks.getCampaignAgentSupervision.mockResolvedValue(
    runtimeSupervisionFixture,
  );
  mocks.listAgentRoles.mockResolvedValue({ roles: rolesFixture });
  mocks.getAgenticPlan.mockResolvedValue({ graph: null });
  mocks.getCampaignAgentHandoff.mockResolvedValue(runtimeHandoffDetailFixture);
  mocks.prepareCampaignAgentRuntime.mockResolvedValue(undefined);
  mocks.replayCampaignAgentHandoff.mockResolvedValue(undefined);
  mocks.cancelCampaignAgentHandoff.mockResolvedValue(undefined);
  mocks.decideCampaignAgentSupervision.mockResolvedValue(undefined);
  mocks.listToolGrants.mockResolvedValue({ grants: [] });
  mocks.listToolRequests.mockResolvedValue({ requests: [] });
  mocks.listToolOwnerRequests.mockResolvedValue({ requests: [] });
  mocks.revokeToolGrant.mockResolvedValue(undefined);
  mocks.decideToolOwnerRequest.mockResolvedValue(undefined);
}

function mockPreparableCampaign() {
  mocks.getCampaignAgentRuntime.mockResolvedValue(
    statusWith({ openHandoffCount: 0 }),
  );
  mocks.listCampaignAgentHandoffs.mockResolvedValue({ handoffs: [] });
}

describe("CampaignAgentRuntime", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockHappyPath();
  });

  it("renders the typed runtime projection with read-only role authority", async () => {
    renderRuntime();
    expect(
      await screen.findByRole("heading", { name: "Agent runtime" }),
    ).toBeDefined();
    expect(screen.getAllByText("Frozen facts").length).toBeGreaterThan(0);
    expect(screen.getByText("Role sessions")).toBeDefined();
    expect(screen.getAllByText("lead").length).toBeGreaterThan(0);
    expect(
      screen.getAllByText(/authority and tool pack come from/i).length,
    ).toBeGreaterThan(0);
    expect(screen.getByText("Write leases")).toBeDefined();
    expect(screen.getByText("Scheduler and handoff limits")).toBeDefined();
    expect(screen.getByText("Handoff ledger")).toBeDefined();
    expect(screen.getByText("Operation supervision")).toBeDefined();
    expect(screen.getByText("Per-role usage")).toBeDefined();
    expect(screen.getAllByText("SEEDED_DEFAULT").length).toBeGreaterThan(0);
    expect(screen.getAllByText("DEPLOYMENT_CEILING").length).toBeGreaterThan(0);
  });

  it("shows the frozen plan unit paths read-only", async () => {
    mocks.getAgenticPlan.mockResolvedValue({
      graph: {
        requestId: "request-1",
        graphJson: JSON.stringify({
          units: [
            {
              id: "unit-1",
              title: "Office tool grant surface",
              objective: "Add the surface",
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
          graphSha256: "a".repeat(64),
        }),
        graphSha256: "a".repeat(64),
        topologicalOrderJson: '["unit-1"]',
        plannerProvider: "opencode-go",
        plannerModel: "deepseek-v4.1-flash",
        schemaSha256: "b".repeat(64),
        requestSha256: "c".repeat(64),
        inputTokens: 10,
        outputTokens: 5,
        totalTokens: 15,
        costMicros: 0,
        usageKnown: false,
        createdAt: "2026-11-26T10:00:00Z",
      },
    });
    renderRuntime("AUTHORIZED", "en", "request-1");
    const panel = await screen.findByTestId("agent-runtime-plan-paths");
    expect(
      await within(panel).findByText(/office\/src\/views\/ToolGrants\.tsx/),
    ).toBeDefined();
    expect(within(panel).getByText("Read-only")).toBeDefined();
    expect(within(panel).queryByRole("textbox")).toBeNull();
    expect(
      within(panel).queryByRole("button", { name: /edit|save|remove/i }),
    ).toBeNull();
  });

  it("requires confirmation and explains the cost before preparing", async () => {
    mockPreparableCampaign();
    const user = userEvent.setup();
    renderRuntime();
    const prepare = await screen.findByRole("button", {
      name: "Prepare role runtime",
    });
    expect((prepare as HTMLButtonElement).disabled).toBe(false);
    await user.click(prepare);
    expect(
      screen.getByRole("heading", {
        name: "Prepare this Campaign through its role runtime?",
      }),
    ).toBeDefined();
    expect(screen.getByText(/paid inference may occur/i)).toBeDefined();
    expect(screen.getByText(/grants no new authority/i)).toBeDefined();
    expect(mocks.prepareCampaignAgentRuntime).not.toHaveBeenCalled();

    await user.click(
      screen.getByRole("button", { name: "Confirm and prepare" }),
    );
    await waitFor(() =>
      expect(mocks.prepareCampaignAgentRuntime).toHaveBeenCalledWith(
        "campaign-1",
      ),
    );
    expect(
      await screen.findByText(/Core accepted the preparation request/i),
    ).toBeDefined();
  });

  it("disables preparation outside an AUTHORIZED Campaign", async () => {
    renderRuntime("CANCELLED");
    const prepare = await screen.findByRole("button", {
      name: "Prepare role runtime",
    });
    expect((prepare as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText(/requires an AUTHORIZED Campaign/i)).toBeDefined();
  });

  it("allows preparation before facts or runtime state exist", async () => {
    mockPreparableCampaign();
    mocks.getCampaignAgentRuntime.mockResolvedValue(
      statusWith({
        facts: null,
        state: null,
        openHandoffCount: 0,
      }),
    );
    renderRuntime();
    const prepare = await screen.findByRole("button", {
      name: "Prepare role runtime",
    });
    expect((prepare as HTMLButtonElement).disabled).toBe(false);
    expect(screen.getByText(/Core freezes the facts/i)).toBeDefined();
    await userEvent.setup().click(prepare);
    expect(
      screen.getByText(/requires an AUTHORIZED Campaign and a live inference/i),
    ).toBeDefined();
  });

  it("disables preparation after the runtime stage advanced", async () => {
    mocks.getCampaignAgentRuntime.mockResolvedValue(
      statusWith({
        state: { ...runtimeStateFixture, stage: "PLANNING" },
      }),
    );
    renderRuntime();
    const prepare = await screen.findByRole("button", {
      name: "Prepare role runtime",
    });
    expect((prepare as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText(/already reached stage PLANNING/i)).toBeDefined();
  });

  it("allows retrying a TRIAGE preparation that recorded no handoff", async () => {
    mocks.getCampaignAgentRuntime.mockResolvedValue(
      statusWith({
        state: { ...runtimeStateFixture, stage: "TRIAGE" },
        openHandoffCount: 0,
      }),
    );
    mocks.listCampaignAgentHandoffs.mockResolvedValue({ handoffs: [] });
    renderRuntime();
    const prepare = await screen.findByRole("button", {
      name: "Prepare role runtime",
    });
    expect((prepare as HTMLButtonElement).disabled).toBe(false);
    expect(screen.queryByText(/already reached stage TRIAGE/i)).toBeNull();
  });

  it("allows retrying TRIAGE preparation with its idempotent handoff", async () => {
    mocks.getCampaignAgentRuntime.mockResolvedValue(
      statusWith({
        state: { ...runtimeStateFixture, stage: "TRIAGE" },
        openHandoffCount: 1,
      }),
    );
    renderRuntime();
    const prepare = await screen.findByRole("button", {
      name: "Prepare role runtime",
    });
    expect((prepare as HTMLButtonElement).disabled).toBe(false);
    expect(screen.queryByText(/already reached stage TRIAGE/i)).toBeNull();
    expect(screen.queryByText(/Handoffs already exist/i)).toBeNull();
  });

  it("shows a typed prepare failure and refreshes the projection", async () => {
    mockPreparableCampaign();
    const { CoreApiError } = await import("../../coreApi");
    mocks.prepareCampaignAgentRuntime.mockRejectedValueOnce(
      new CoreApiError(409, "intake context required", {
        code: "AGENT_INTAKE_CONTEXT_REQUIRED",
      }),
    );
    const user = userEvent.setup();
    renderRuntime();
    await user.click(
      await screen.findByRole("button", { name: "Prepare role runtime" }),
    );
    await user.click(
      screen.getByRole("button", { name: "Confirm and prepare" }),
    );
    expect(
      await screen.findByText(/AGENT_INTAKE_CONTEXT_REQUIRED/),
    ).toBeDefined();
    expect(mocks.getCampaignAgentRuntime.mock.calls.length).toBeGreaterThan(1);
  });

  it("inspects a handoff and replays its prior durable receipt", async () => {
    const user = userEvent.setup();
    renderRuntime();
    await screen.findByText("Handoff ledger");
    const inspect = screen.getAllByRole("button", { name: "Inspect" })[0];
    await user.click(inspect);
    expect(
      await screen.findByRole("heading", { name: /Handoff handoff-/ }),
    ).toBeDefined();
    expect(screen.getByText(/"objective": "fixture objective"/)).toBeDefined();
    expect(screen.getByText("handoff admitted")).toBeDefined();
    expect(screen.getByText(/browser projection is truncated/i)).toBeDefined();

    await user.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() =>
      expect(mocks.getCampaignAgentHandoff).toHaveBeenCalledTimes(2),
    );
    await waitFor(() =>
      expect(
        (screen.getByRole("button", { name: "Refresh" }) as HTMLButtonElement)
          .disabled,
      ).toBe(false),
    );

    await user.click(screen.getAllByRole("button", { name: "Replay" })[0]);
    await waitFor(() =>
      expect(mocks.replayCampaignAgentHandoff).toHaveBeenCalledWith(
        "campaign-1",
        "handoff-1",
      ),
    );
    expect(
      await screen.findByText(/returned the prior receipt/i),
    ).toBeDefined();
    expect(screen.queryByText(/cancelled/i)).toBeNull();
    await waitFor(() =>
      expect(mocks.getCampaignAgentHandoff).toHaveBeenCalledTimes(3),
    );
  });

  it("shows a typed error when a handoff detail is not in this Campaign", async () => {
    const { CoreApiError } = await import("../../coreApi");
    mocks.getCampaignAgentHandoff.mockRejectedValueOnce(
      new CoreApiError(404, "the handoff belongs to another Campaign"),
    );
    const user = userEvent.setup();
    renderRuntime();
    await screen.findByText("Handoff ledger");
    await user.click(screen.getAllByRole("button", { name: "Inspect" })[0]);
    expect(
      await screen.findByText(/404 —: the handoff belongs to another Campaign/),
    ).toBeDefined();
    expect(
      screen.queryByRole("heading", { name: /Handoff handoff-/ }),
    ).toBeNull();
  });

  it("clears a selected handoff when the Campaign changes", async () => {
    const user = userEvent.setup();
    const view = renderRuntime();
    await screen.findByText("Handoff ledger");
    await user.click(screen.getAllByRole("button", { name: "Inspect" })[0]);
    expect(
      await screen.findByRole("heading", { name: /Handoff handoff-/ }),
    ).toBeDefined();
    view.rerender(
      <I18nProvider initialLocale="en">
        <CampaignAgentRuntime
          campaignId="campaign-2"
          campaignStatus="AUTHORIZED"
        />
      </I18nProvider>,
    );
    await waitFor(() =>
      expect(mocks.getCampaignAgentRuntime).toHaveBeenLastCalledWith(
        "campaign-2",
      ),
    );
    expect(
      screen.queryByRole("heading", { name: /Handoff handoff-/ }),
    ).toBeNull();
    expect(screen.queryByText("handoff admitted")).toBeNull();
  });

  it("requires a reason and cancels only a non-terminal handoff", async () => {
    const user = userEvent.setup();
    renderRuntime();
    await screen.findByText("Handoff ledger");
    expect(
      screen.getAllByRole("button", { name: "Cancel handoff" }),
    ).toHaveLength(1);
    expect(
      screen.getAllByText(/No cancel from COMPLETED/).length,
    ).toBeGreaterThan(0);

    await user.click(screen.getByRole("button", { name: "Cancel handoff" }));
    const confirm = screen.getByRole("button", {
      name: "Confirm cancellation",
    });
    expect((confirm as HTMLButtonElement).disabled).toBe(true);
    await user.type(
      screen.getByLabelText("Cancellation reason"),
      "operator stopped the dispatch",
    );
    expect((confirm as HTMLButtonElement).disabled).toBe(false);
    await user.click(confirm);
    await waitFor(() =>
      expect(mocks.cancelCampaignAgentHandoff).toHaveBeenCalledWith(
        "campaign-1",
        "handoff-1",
        "operator stopped the dispatch",
      ),
    );
    expect(
      await screen.findByText(/recorded the handoff cancellation receipt/i),
    ).toBeDefined();
  });

  it("records an owner decision only with an explicit reason", async () => {
    const user = userEvent.setup();
    renderRuntime();
    await screen.findByText("Operation supervision");
    const decide = screen.getByRole("button", {
      name: "Record owner decision",
    });
    expect(decide).toBeDefined();
    await user.click(decide);
    const confirm = screen.getByRole("button", {
      name: "Confirm owner decision",
    });
    expect((confirm as HTMLButtonElement).disabled).toBe(true);
    await user.type(
      screen.getByLabelText("Decision reason"),
      "Owner reviewed the blocked plan.",
    );
    expect((confirm as HTMLButtonElement).disabled).toBe(false);
    await user.click(confirm);
    await waitFor(() =>
      expect(mocks.decideCampaignAgentSupervision).toHaveBeenCalledWith(
        "campaign-1",
        "proposal-1",
        "Owner reviewed the blocked plan.",
      ),
    );
    expect(
      await screen.findByText(/Core recorded the owner decision/i),
    ).toBeDefined();
    expect(screen.queryByText(/No decision control in APPLIED/)).toBeDefined();
  });

  it("renders terminal supervision states without a decision control", async () => {
    const base = runtimeSupervisionFixture.proposals[0];
    mocks.getCampaignAgentSupervision.mockResolvedValue({
      findings: runtimeSupervisionFixture.findings,
      proposals: [
        { ...base, proposalId: "proposal-expired", state: "EXPIRED" },
        { ...base, proposalId: "proposal-rejected", state: "REJECTED" },
        { ...base, proposalId: "proposal-deferred", state: "DEFERRED" },
        {
          ...base,
          proposalId: "proposal-pending",
          state: "PENDING",
          requiresOwner: false,
        },
      ],
      decisions: runtimeSupervisionFixture.decisions,
    });
    renderRuntime();
    await screen.findByText("Operation supervision");
    expect(screen.getByText("No decision control in EXPIRED")).toBeDefined();
    expect(screen.getByText("No decision control in REJECTED")).toBeDefined();
    expect(screen.getByText("No decision control in DEFERRED")).toBeDefined();
    expect(
      screen.getAllByRole("button", { name: "Record owner decision" }),
    ).toHaveLength(1);
    expect(screen.getByText("Policy permits Core")).toBeDefined();
  });

  it("shows unmeasured usage without estimating a value", async () => {
    renderRuntime();
    await screen.findByText("Per-role usage");
    expect(screen.getAllByText("UNMEASURED").length).toBeGreaterThan(0);
    expect(
      screen.getByText(/Measured totals exclude unmeasured calls/i),
    ).toBeDefined();
    expect(
      screen.getByText(/neither caps nor ranks productivity/i),
    ).toBeDefined();
  });

  it("keeps the last projection and announces staleness after a failed refresh", async () => {
    const user = userEvent.setup();
    renderRuntime();
    await screen.findByRole("heading", { name: "Frozen facts" });
    const { CoreApiError } = await import("../../coreApi");
    mocks.getCampaignAgentRuntime.mockRejectedValueOnce(
      new CoreApiError(503, "fixture offline"),
    );
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    expect(
      await screen.findByText(/displayed projection may be stale/i),
    ).toBeDefined();
    expect(screen.getAllByText("Frozen facts").length).toBeGreaterThan(0);
  });

  it("announces offline status without clearing the Core projection", async () => {
    renderRuntime();
    await screen.findByRole("heading", { name: "Frozen facts" });
    act(() => {
      window.dispatchEvent(new Event("offline"));
    });
    expect(await screen.findByText(/Office is offline/i)).toBeDefined();
    act(() => {
      window.dispatchEvent(new Event("online"));
    });
    await waitFor(() =>
      expect(screen.queryByText(/Office is offline/i)).toBeNull(),
    );
    expect(screen.getAllByText("Frozen facts").length).toBeGreaterThan(0);
  });

  it("keeps role sessions visible when the role definition request fails", async () => {
    const { CoreApiError } = await import("../../coreApi");
    mocks.listAgentRoles.mockRejectedValueOnce(
      new CoreApiError(503, "role definitions unavailable"),
    );
    renderRuntime();
    expect(
      await screen.findByText(/Role definitions could not be refreshed/i),
    ).toBeDefined();
    expect(screen.getByText("Role sessions")).toBeDefined();
    expect(screen.getAllByText("lead").length).toBeGreaterThan(0);
  });

  it("renders the empty runtime without inventing facts", async () => {
    mocks.getCampaignAgentRuntime.mockResolvedValue(
      statusWith({
        facts: null,
        state: null,
        sessions: [],
        leases: [],
        openHandoffCount: 0,
        roleUsage: [],
      }),
    );
    mocks.listCampaignAgentHandoffs.mockResolvedValue({ handoffs: [] });
    mocks.getCampaignAgentSupervision.mockResolvedValue({
      findings: [],
      proposals: [],
      decisions: [],
    });
    renderRuntime();
    expect(await screen.findByText("No frozen facts")).toBeDefined();
    expect(screen.getByText("No role sessions")).toBeDefined();
    expect(screen.getByText("No handoffs")).toBeDefined();
    expect(screen.getByText("No supervision records")).toBeDefined();
    expect(screen.getByText("No role usage")).toBeDefined();
  });

  it("shows reviewer mode/specialization, prompt bundle, schema, skills and honest empty metadata", async () => {
    renderRuntime();
    await screen.findByText("Role sessions");
    expect(
      screen.getByText(/Prompt bundle bundle-review-2026-12-23/),
    ).toBeDefined();
    expect(
      screen.getAllByText(/factory\.review_receipt\.v1/).length,
    ).toBeGreaterThan(0);
    expect(screen.getByText(/role\/reviewer\/security@/)).toBeDefined();
    expect(screen.getByText(/Reviewer: INDEPENDENT · security/)).toBeDefined();
    expect(screen.getByText("SECURITY")).toBeDefined();
    expect(screen.getByText(/Output schema not recorded/)).toBeDefined();
    expect(screen.queryByText("Independent review")).toBeNull();
    const text = document.body.textContent ?? "";
    expect(text).not.toContain(["reviewer", "Role"].join(""));
    expect(text).not.toContain(["semantic", "reviewer"].join("_"));
    expect(text).not.toContain(["semantic", "Reviewer"].join(""));
  });

  it("renders the Spanish surface", async () => {
    renderRuntime("AUTHORIZED", "es");
    expect(
      await screen.findByRole("heading", { name: "Runtime de agentes" }),
    ).toBeDefined();
    expect(
      screen.getByRole("button", { name: "Preparar el runtime por rol" }),
    ).toBeDefined();
    expect(screen.getAllByText("Hechos congelados").length).toBeGreaterThan(0);
    expect(screen.getByText("Ledger de handoffs")).toBeDefined();
  });
});
