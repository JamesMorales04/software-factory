import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { HttpResponse, http } from "msw";
import { setupServer } from "msw/node";
import {
  afterAll,
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
} from "vitest";
import type {
  AgentToolGrant,
  AgentToolOwnerRequestRecord,
  AgentToolRequestRecord,
} from "../../coreApi";
import type { AgentToolGrantProjection } from "../../generated/agentTools";
import { I18nProvider } from "../../i18n";
import {
  toolCatalogEntriesFixture,
  toolGrantsFixture,
  toolOwnerRequestsFixture,
  toolRequestsFixture,
} from "../../test/toolGrantsFixture";
import { AgentRuntimeToolGrants } from "./AgentRuntimeToolGrants";

let grants: AgentToolGrant[] = [];
let ownerRequests: AgentToolOwnerRequestRecord[] = [];
let requests: AgentToolRequestRecord[] = [];
let grantsFail = false;
let approvalWithoutGrant = false;

function resetState() {
  grants = structuredClone(toolGrantsFixture);
  ownerRequests = structuredClone(toolOwnerRequestsFixture);
  requests = structuredClone(toolRequestsFixture);
  grantsFail = false;
  approvalWithoutGrant = false;
}

const server = setupServer(
  http.get("*/core-api/agent-tools/grants", ({ request }) => {
    if (grantsFail) {
      return HttpResponse.json({ error: "fixture failure" }, { status: 500 });
    }
    const url = new URL(request.url);
    const campaignId = url.searchParams.get("campaignId");
    const state = url.searchParams.get("state");
    return HttpResponse.json({
      grants: grants.filter(
        (grant) =>
          (!campaignId || grant.campaignId === campaignId) &&
          (!state || grant.state === state),
      ),
    });
  }),
  http.get("*/core-api/agent-tools/requests", ({ request }) => {
    const campaignId = new URL(request.url).searchParams.get("campaignId");
    return HttpResponse.json({
      requests: requests.filter(
        (request_) => request_.campaignId === campaignId,
      ),
    });
  }),
  http.get("*/core-api/agent-tools/owner-requests", () =>
    HttpResponse.json({ requests: ownerRequests }),
  ),
  http.get("*/core-api/agent-tools/catalog", () =>
    HttpResponse.json({ entries: toolCatalogEntriesFixture }),
  ),
  http.post("*/core-api/agent-tools/requests/resolve", async ({ request }) => {
    const body = (await request.json()) as {
      campaignId: string;
      role: string;
      attemptId: string;
      sessionId: string | null;
      workUnitId: string | null;
      toolId: string;
      reason: string;
    };
    const requestRecord: AgentToolRequestRecord = {
      requestId: "request-owner-pending",
      campaignId: body.campaignId,
      operationId: body.campaignId,
      role: body.role,
      sessionId: body.sessionId ?? `attempt:${body.attemptId}`,
      attemptId: body.attemptId,
      workUnitId: body.workUnitId,
      toolId: body.toolId,
      capabilityClass: "MCP_READONLY",
      requestedScope: {
        paths: [],
        argv: [],
        urls: [],
        leaseId: null,
        network: false,
      },
      requestKey: `tool:${body.toolId}`,
      reason: body.reason,
      reasonCode: "OWNER_GRANT_REQUIRED",
      state: "OWNER_PENDING",
      replanCount: 0,
      policyRevision: 4,
      grantId: null,
      ownerRequestId: "owner-new",
      replanHandoffId: null,
      createdAt: "2026-11-26T12:00:00Z",
      updatedAt: "2026-11-26T12:00:00Z",
    };
    const owner: AgentToolOwnerRequestRecord = {
      ownerRequestId: "owner-new",
      requestId: requestRecord.requestId,
      campaignId: body.campaignId,
      toolId: body.toolId,
      capabilityClass: "MCP_READONLY",
      requestedScope: requestRecord.requestedScope,
      policyRevision: 4,
      state: "PENDING",
      decidedBy: null,
      decidedAt: null,
      decisionReason: null,
      createdAt: "2026-11-26T12:00:00Z",
      expiresAt: "2026-11-27T12:00:00Z",
    };
    requests = [...requests, requestRecord];
    ownerRequests = [...ownerRequests, owner];
    return HttpResponse.json({
      request: requestRecord,
      grant: null,
      ownerRequest: owner,
      fallbackPermitted: false,
    });
  }),
  http.post(
    "*/core-api/agent-tools/grants/:grant/revoke",
    async ({ params, request }) => {
      const body = (await request.json()) as { reason: string };
      const grant = grants.find(
        (entry) => entry.grantId === String(params.grant),
      );
      if (!grant) return new HttpResponse(null, { status: 404 });
      grant.state = "REVOKED";
      grant.revokeReason = body.reason;
      return HttpResponse.json(grant);
    },
  ),
  http.post(
    "*/core-api/agent-tools/owner-requests/:request/decision",
    async ({ params, request }) => {
      const body = (await request.json()) as {
        approve: boolean;
        reason: string;
      };
      const owner = ownerRequests.find(
        (entry) => entry.ownerRequestId === String(params.request),
      );
      if (!owner) return new HttpResponse(null, { status: 404 });
      const requestRecord = requests.find(
        (entry) => entry.requestId === owner.requestId,
      );
      if (!requestRecord) return new HttpResponse(null, { status: 404 });
      owner.state = body.approve ? "APPROVED" : "DENIED";
      owner.decidedBy = "owner:fixture";
      owner.decidedAt = "2026-11-26T11:30:00Z";
      owner.decisionReason = body.reason;
      let grant: AgentToolGrantProjection | null = null;
      let updatedRequest: AgentToolRequestRecord = {
        ...requestRecord,
        state: body.approve ? "RESOLVED" : "DENIED",
        reasonCode: body.approve ? "OWNER_APPROVED" : "OWNER_DENIED",
        ownerRequestId: owner.ownerRequestId,
        grantId: null,
        updatedAt: "2026-11-26T11:30:00Z",
      };
      if (body.approve && !approvalWithoutGrant) {
        const issued: AgentToolGrant = {
          grantId: `grant-${owner.ownerRequestId}`,
          campaignId: owner.campaignId,
          operationId: requestRecord.operationId,
          role: requestRecord.role,
          sessionId: requestRecord.sessionId,
          attemptId: requestRecord.attemptId,
          workUnitId: requestRecord.workUnitId,
          toolId: owner.toolId ?? "write_file",
          sourceId: "context7",
          capabilityClass: owner.capabilityClass ?? "NETWORK",
          scope: owner.requestedScope,
          policyRevision: owner.policyRevision,
          issuedBy: "CORE",
          issuedAt: "2026-11-26T11:30:00Z",
          expiresAt: "2026-11-26T11:45:00Z",
          expiresAtMs: 1_764_159_300_000,
          state: "ACTIVE",
          requestId: owner.requestId,
          ownerRequestId: owner.ownerRequestId,
          consumedAt: null,
          revokedAt: null,
          revokeReason: null,
          grantSha256: "8".repeat(64),
        };
        grants = [...grants, issued];
        updatedRequest = { ...updatedRequest, grantId: issued.grantId };
        grant = {
          grantId: issued.grantId,
          attemptId: issued.attemptId,
          sessionId: issued.sessionId,
          workUnitId: issued.workUnitId,
          toolId: issued.toolId,
          sourceId: issued.sourceId,
          capabilityClass: issued.capabilityClass,
          scope: issued.scope,
          expiresAt: issued.expiresAt,
          expiresAtMs: issued.expiresAtMs,
        };
      }
      requests = requests.map((entry) =>
        entry.requestId === updatedRequest.requestId ? updatedRequest : entry,
      );
      return HttpResponse.json({
        request: updatedRequest,
        grant,
        ownerRequest: owner,
        fallbackPermitted: false,
      });
    },
  ),
);

beforeAll(() => server.listen());
afterEach(() => server.resetHandlers());
afterAll(() => server.close());
beforeEach(resetState);

function renderIntegration(
  campaignId = "campaign-1",
  locale: "en" | "es" = "en",
  attempts: Array<{ unitId: string; attemptId: string; status: string }> = [],
) {
  return render(
    <I18nProvider initialLocale={locale}>
      <AgentRuntimeToolGrants campaignId={campaignId} attempts={attempts} />
    </I18nProvider>,
  );
}

async function waitForSections(locale: "en" | "es" = "en") {
  await screen.findByRole("heading", {
    name:
      locale === "en"
        ? "Tool grants for this Campaign"
        : "Permisos de herramientas de esta Campaña",
  });
}

function confirmationFor(title: string): HTMLElement {
  const node = screen.getByText(title);
  const container = node.closest(".ui-callout");
  expect(container).not.toBeNull();
  return container as HTMLElement;
}

describe("AgentRuntimeToolGrants", () => {
  it("renders only this Campaign's grants, acquisition states and owner requests", async () => {
    renderIntegration();
    await waitForSections();

    const grantsPanel = screen.getByTestId("campaign-tool-grants");
    expect(
      await within(grantsPanel).findByTitle("grant-active-write-1"),
    ).toBeDefined();
    expect(within(grantsPanel).getAllByText("Active").length).toBeGreaterThan(
      0,
    );
    expect(within(grantsPanel).getByTitle("grant-consumed-1")).toBeDefined();
    expect(within(grantsPanel).queryByTitle("grant-expired-1")).toBeNull();
    expect(within(grantsPanel).queryByTitle("grant-revoked-1")).toBeNull();

    const requestsPanel = screen.getByTestId("campaign-tool-requests");
    expect(
      await within(requestsPanel).findByText("Replan required"),
    ).toBeDefined();
    expect(within(requestsPanel).getByText("Escalated")).toBeDefined();
    expect(within(requestsPanel).getByText("Owner pending")).toBeDefined();
    expect(within(requestsPanel).getByText("Resolved")).toBeDefined();
    expect(within(requestsPanel).getByText("Denied")).toBeDefined();
    expect(within(requestsPanel).getByText("Blocked")).toBeDefined();
    expect(
      within(requestsPanel).getByText(/dispatched replan handoff replan-0/),
    ).toBeDefined();
    expect(
      within(requestsPanel).getByText(/Core recorded ESCALATED/),
    ).toBeDefined();

    const ownerPanel = screen.getByTestId("campaign-owner-requests");
    expect(await within(ownerPanel).findByTitle("owner-1")).toBeDefined();
    expect(
      within(ownerPanel).getAllByText("fetch-docs").length,
    ).toBeGreaterThan(0);
    expect(within(ownerPanel).getAllByText("Pending").length).toBeGreaterThan(
      0,
    );
    expect(within(ownerPanel).queryByTitle("owner-2")).toBeNull();
  });

  it("filters grants by the Core state without inferring expiry", async () => {
    const user = userEvent.setup();
    renderIntegration();
    await waitForSections();

    const grantsPanel = screen.getByTestId("campaign-tool-grants");
    await within(grantsPanel).findByTitle("grant-consumed-1");
    await user.selectOptions(
      within(grantsPanel).getByLabelText("Grant state"),
      "ACTIVE",
    );
    await waitFor(() =>
      expect(within(grantsPanel).queryByTitle("grant-consumed-1")).toBeNull(),
    );
    expect(
      within(grantsPanel).getByTitle("grant-active-write-1"),
    ).toBeDefined();
  });

  it("revokes an exact ACTIVE grant with a required reason and refreshes the ledger", async () => {
    const user = userEvent.setup();
    renderIntegration();
    await waitForSections();
    const grantsPanel = screen.getByTestId("campaign-tool-grants");
    const row = (
      await within(grantsPanel).findByTitle("grant-active-write-1")
    ).closest("tr");
    await user.click(
      within(row as HTMLElement).getByRole("button", { name: "Revoke" }),
    );
    const confirmation = confirmationFor("Revoke the grant for write_file?");
    expect(
      within(confirmation).getByText(/cannot be restored or transferred/),
    ).toBeDefined();
    await user.type(
      within(confirmation).getByLabelText("Revocation reason"),
      "Campaign no longer needs the write",
    );
    await user.click(
      within(confirmation).getByRole("button", { name: "Revoke grant" }),
    );

    expect(
      await within(grantsPanel).findByText(
        "Core revoked the grant. A new attempt needs a new grant.",
      ),
    ).toBeDefined();
    await waitFor(() =>
      expect(
        grants.find((entry) => entry.grantId === "grant-active-write-1")?.state,
      ).toBe("REVOKED"),
    );
  });

  it("approves a Campaign NETWORK request only with a reason and keeps the delivery boundary", async () => {
    const user = userEvent.setup();
    renderIntegration();
    await waitForSections();
    const ownerPanel = screen.getByTestId("campaign-owner-requests");
    const row = (await within(ownerPanel).findByTitle("owner-1")).closest("tr");
    await user.click(
      within(row as HTMLElement).getByRole("button", { name: "Approve" }),
    );
    const confirmation = confirmationFor(
      "Approve Owner access for fetch-docs?",
    );
    expect(
      within(confirmation).getByText(
        /does not grant delivery, PR or merge authorization/,
      ),
    ).toBeDefined();
    await user.type(
      within(confirmation).getByLabelText("Decision reason"),
      "exact read-only documentation need",
    );
    await user.click(
      within(confirmation).getByRole("button", {
        name: "Approve request",
      }),
    );

    expect(
      await within(ownerPanel).findByText(
        "Core approved the request and returned a temporary grant.",
      ),
    ).toBeDefined();
    const grantsPanel = screen.getByTestId("campaign-tool-grants");
    expect(
      await within(grantsPanel).findByTitle("grant-owner-1"),
    ).toBeDefined();
    await waitFor(() =>
      expect(
        ownerRequests.find((entry) => entry.ownerRequestId === "owner-1")
          ?.state,
      ).toBe("APPROVED"),
    );
    expect(
      requests.find((entry) => entry.requestId === "request-2")?.grantId,
    ).toBe("grant-owner-1");
  });

  it("never claims a Campaign grant when Core approves without returning one", async () => {
    const user = userEvent.setup();
    approvalWithoutGrant = true;
    renderIntegration();
    await waitForSections();
    const ownerPanel = screen.getByTestId("campaign-owner-requests");
    const row = (await within(ownerPanel).findByTitle("owner-1")).closest("tr");
    await user.click(
      within(row as HTMLElement).getByRole("button", { name: "Approve" }),
    );
    const confirmation = confirmationFor(
      "Approve Owner access for fetch-docs?",
    );
    await user.type(
      within(confirmation).getByLabelText("Decision reason"),
      "approval without a returned grant",
    );
    await user.click(
      within(confirmation).getByRole("button", {
        name: "Approve request",
      }),
    );

    expect(
      await within(ownerPanel).findByText(
        /Core recorded the Owner approval, but this response returned no grant/,
      ),
    ).toBeDefined();
    expect(
      within(ownerPanel).queryByText(/returned a temporary grant/),
    ).toBeNull();
    const grantsPanel = screen.getByTestId("campaign-tool-grants");
    expect(within(grantsPanel).queryByTitle("grant-owner-1")).toBeNull();
    expect(
      grants.find((entry) => entry.ownerRequestId === "owner-1"),
    ).toBeUndefined();
    expect(
      requests.find((entry) => entry.requestId === "request-2")?.grantId,
    ).toBeNull();
  });

  it("shows an explicit fallback when the replan projection has no handoff id", async () => {
    server.use(
      http.get("*/core-api/agent-tools/requests", ({ request }) => {
        const campaignId = new URL(request.url).searchParams.get("campaignId");
        const fallbackRequests = requests
          .filter((entry) => entry.campaignId === campaignId)
          .map((entry) =>
            entry.requestId === "request-7"
              ? { ...entry, replanHandoffId: null }
              : entry,
          );
        return HttpResponse.json({ requests: fallbackRequests });
      }),
    );
    renderIntegration();
    await waitForSections();
    expect(
      await screen.findByText(/does not expose a replan handoff id/),
    ).toBeDefined();
    expect(screen.queryByText(/dispatched replan handoff replan-0/)).toBeNull();
  });

  it("keeps acquisition requests visible when the grant query fails", async () => {
    grantsFail = true;
    renderIntegration();
    await waitForSections();

    const grantsPanel = screen.getByTestId("campaign-tool-grants");
    expect(
      await within(grantsPanel).findByText(
        /Core request failed \(500, —\): fixture failure/,
      ),
    ).toBeDefined();
    const requestsPanel = screen.getByTestId("campaign-tool-requests");
    expect(
      await within(requestsPanel).findByText("Replan required"),
    ).toBeDefined();
    const ownerPanel = screen.getByTestId("campaign-owner-requests");
    expect(await within(ownerPanel).findByTitle("owner-1")).toBeDefined();
  });

  it("shows honest empty states for a Campaign without tool activity", async () => {
    renderIntegration("campaign-empty");
    await waitForSections();
    expect(
      await screen.findByText(
        /No temporary grants are recorded for this Campaign/,
      ),
    ).toBeDefined();
    expect(
      screen.getByText(
        /No tool acquisition requests are recorded for this Campaign/,
      ),
    ).toBeDefined();
    expect(
      screen.getByText(/No Owner requests are recorded for this Campaign/),
    ).toBeDefined();
  });

  it("submits an exact-attempt MCP tool request and shows the pending Owner request", async () => {
    const user = userEvent.setup();
    renderIntegration("campaign-1", "en", [
      { unitId: "unit-1", attemptId: "attempt-1", status: "RUNNING" },
    ]);
    await waitForSections();
    await user.click(
      screen.getByRole("button", { name: "Request tool access" }),
    );
    await user.selectOptions(
      screen.getByLabelText("Catalog MCP tool"),
      "context7.query-docs",
    );
    await user.type(screen.getByLabelText("Reason"), "consult exact docs");
    await user.click(
      screen.getByRole("button", { name: "Submit tool request" }),
    );
    expect(
      await screen.findByText(
        "Core recorded the request as PENDING. An Owner must approve it before a grant exists.",
      ),
    ).toBeDefined();
    const ownerPanel = screen.getByTestId("campaign-owner-requests");
    expect(await within(ownerPanel).findByTitle("owner-new")).toBeDefined();
    expect(
      requests.find((entry) => entry.requestId === "request-owner-pending")
        ?.sessionId,
    ).toBe("attempt:attempt-1");
  });

  it("renders the Campaign tool surface in Spanish", async () => {
    renderIntegration("campaign-1", "es");
    await waitForSections("es");
    expect(
      screen.getByRole("heading", {
        name: "Solicitudes de adquisición de herramientas",
      }),
    ).toBeDefined();
    expect(
      screen.getByRole("heading", {
        name: "Aprobaciones del Owner para esta Campaña",
      }),
    ).toBeDefined();
    expect(await screen.findByText("Replanificación requerida")).toBeDefined();
  });
});
