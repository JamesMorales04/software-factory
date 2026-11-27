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
} from "../../coreApi";
import { I18nProvider } from "../../i18n";
import {
  toolGrantsFixture,
  toolOwnerRequestsFixture,
  toolRequestsFixture,
} from "../../test/toolGrantsFixture";
import { AgentRuntimeToolGrants } from "./AgentRuntimeToolGrants";

let grants: AgentToolGrant[] = [];
let ownerRequests: AgentToolOwnerRequestRecord[] = [];
let grantsFail = false;

function resetState() {
  grants = structuredClone(toolGrantsFixture);
  ownerRequests = structuredClone(toolOwnerRequestsFixture);
  grantsFail = false;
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
      requests: toolRequestsFixture.filter(
        (request_) => request_.campaignId === campaignId,
      ),
    });
  }),
  http.get("*/core-api/agent-tools/owner-requests", () =>
    HttpResponse.json({ requests: ownerRequests }),
  ),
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
      owner.state = body.approve ? "APPROVED" : "DENIED";
      owner.decidedBy = "owner:fixture";
      owner.decidedAt = "2026-11-26T11:30:00Z";
      owner.decisionReason = body.reason;
      return HttpResponse.json({
        request: null,
        grant: null,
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
) {
  return render(
    <I18nProvider initialLocale={locale}>
      <AgentRuntimeToolGrants campaignId={campaignId} />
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
      1,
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
      within(requestsPanel).getByText(/does not expose a replan handoff id/),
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
        "Core approved the request and issued the temporary grant.",
      ),
    ).toBeDefined();
    await waitFor(() =>
      expect(
        ownerRequests.find((entry) => entry.ownerRequestId === "owner-1")
          ?.state,
      ).toBe("APPROVED"),
    );
  });

  it("shows the S2d replan handoff id when the request projection carries it", async () => {
    server.use(
      http.get("*/core-api/agent-tools/requests", ({ request }) => {
        const campaignId = new URL(request.url).searchParams.get("campaignId");
        const requests = toolRequestsFixture
          .filter((entry) => entry.campaignId === campaignId)
          .map((entry) =>
            entry.requestId === "request-7"
              ? { ...entry, replanHandoffId: "replan-0001" }
              : entry,
          );
        return HttpResponse.json({ requests });
      }),
    );
    renderIntegration();
    await waitForSections();
    expect(
      await screen.findByText(/dispatched replan handoff replan-0/),
    ).toBeDefined();
    expect(
      screen.queryByText(/does not expose a replan handoff id/),
    ).toBeNull();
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
