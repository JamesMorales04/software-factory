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
  AgentToolAcquisitionPolicy,
  AgentToolGrant,
  AgentToolGrantPolicyView,
  AgentToolOwnerRequestRecord,
} from "../coreApi";
import { I18nProvider } from "../i18n";
import {
  toolCatalogEntriesFixture,
  toolCatalogSourcesFixture,
  toolGrantsFixture,
  toolOwnerRequestsFixture,
  toolPolicyViewFixture,
  toolRequestsFixture,
} from "../test/toolGrantsFixture";
import { ToolGrants } from "./ToolGrants";

let policyView: AgentToolGrantPolicyView;
let sources = structuredClone(toolCatalogSourcesFixture);
let grants: AgentToolGrant[] = [];
let ownerRequests: AgentToolOwnerRequestRecord[] = [];
let policyPutConflict = false;
let ownerDecisionConflict = false;
let revokeStatus = 200;
let lastPolicyPut: {
  expectedRevision: number;
  policy: AgentToolAcquisitionPolicy;
  reason: string;
} | null = null;
let lastGrantQuery: URLSearchParams | null = null;
let lastOwnerQuery: URLSearchParams | null = null;

function resetState() {
  policyView = structuredClone(toolPolicyViewFixture);
  sources = structuredClone(toolCatalogSourcesFixture);
  grants = structuredClone(toolGrantsFixture);
  ownerRequests = structuredClone(toolOwnerRequestsFixture);
  policyPutConflict = false;
  ownerDecisionConflict = false;
  revokeStatus = 200;
  lastPolicyPut = null;
  lastGrantQuery = null;
  lastOwnerQuery = null;
}

const server = setupServer(
  http.get("*/core-api/agent-tools/policy", () =>
    HttpResponse.json(policyView),
  ),
  http.get("*/core-api/agent-tools/policy/audit", () =>
    HttpResponse.json({
      audit: [
        {
          scope: { kind: "DEPLOYMENT" },
          revision: 4,
          action: "PUT",
          actor: "owner:fixture",
          reason: "Fixture policy for the Office tool-grant surface.",
          createdAt: "2026-11-26T10:00:00Z",
        },
      ],
    }),
  ),
  http.put("*/core-api/agent-tools/policy", async ({ request }) => {
    const body = (await request.json()) as {
      expectedRevision: number;
      policy: AgentToolAcquisitionPolicy;
      reason: string;
    };
    lastPolicyPut = body;
    if (policyPutConflict) {
      return HttpResponse.json(
        {
          error: "agent tool policy revision changed",
          code: "AGENT_TOOL_POLICY_REVISION_CHANGED",
        },
        { status: 409 },
      );
    }
    policyView = {
      ...policyView,
      policy: body.policy,
      revision: policyView.revision + 1,
      createdBy: "owner:fixture",
      reason: body.reason,
      createdAt: "2026-11-26T11:00:00Z",
    };
    return HttpResponse.json(policyView);
  }),
  http.post("*/core-api/agent-tools/policy/reset", async ({ request }) => {
    const body = (await request.json()) as { reason: string };
    lastPolicyPut = {
      expectedRevision: policyView.revision,
      policy: policyView.defaultPolicy,
      reason: body.reason,
    };
    policyView = {
      ...policyView,
      policy: policyView.defaultPolicy,
      revision: policyView.revision + 1,
      reason: body.reason,
      createdAt: "2026-11-26T11:05:00Z",
    };
    return HttpResponse.json(policyView);
  }),
  http.get("*/core-api/agent-tools/catalog/sources", () =>
    HttpResponse.json({ sources }),
  ),
  http.post("*/core-api/agent-tools/catalog/sources", async ({ request }) => {
    const body = (await request.json()) as {
      sourceId: string;
      sourceKind: "CORE" | "ADAPTER" | "MCP_SERVER";
      displayName: string;
      sourceUri: string;
      reason: string;
    };
    const source = {
      sourceId: body.sourceId,
      sourceKind: body.sourceKind,
      displayName: body.displayName,
      sourceUri: body.sourceUri,
      trusted: false,
      revision: 1,
      registeredBy: "owner:fixture",
      registeredAt: "2026-11-26T11:10:00Z",
      reason: body.reason,
    };
    sources = [...sources, source];
    return HttpResponse.json(source, { status: 201 });
  }),
  http.post(
    "*/core-api/agent-tools/catalog/sources/:source/trust",
    async ({ params, request }) => {
      const body = (await request.json()) as { reason: string };
      const sourceId = String(params.source);
      const source = sources.find((entry) => entry.sourceId === sourceId);
      if (!source) return new HttpResponse(null, { status: 404 });
      source.trusted = true;
      source.revision += 1;
      source.reason = body.reason;
      return HttpResponse.json(source);
    },
  ),
  http.get("*/core-api/agent-tools/catalog", () =>
    HttpResponse.json({ entries: toolCatalogEntriesFixture }),
  ),
  http.get("*/core-api/agent-tools/grants", ({ request }) => {
    const url = new URL(request.url);
    lastGrantQuery = url.searchParams;
    let result = grants;
    for (const key of ["campaignId", "attemptId", "toolId"] as const) {
      const value = url.searchParams.get(key);
      if (value) result = result.filter((grant) => grant[key] === value);
    }
    const state = url.searchParams.get("state");
    if (state) result = result.filter((grant) => grant.state === state);
    return HttpResponse.json({ grants: result });
  }),
  http.post(
    "*/core-api/agent-tools/grants/:grant/revoke",
    async ({ params, request }) => {
      if (revokeStatus === 403) {
        return new HttpResponse(null, { status: 403 });
      }
      const body = (await request.json()) as { reason: string };
      const grantId = String(params.grant);
      const grant = grants.find((entry) => entry.grantId === grantId);
      if (!grant) return new HttpResponse(null, { status: 404 });
      if (grant.state !== "ACTIVE") {
        return HttpResponse.json(
          { error: "grant is not ACTIVE", code: "AGENT_TOOL_CONFLICT" },
          { status: 409 },
        );
      }
      grant.state = "REVOKED";
      grant.revokedAt = "2026-11-26T11:20:00Z";
      grant.revokeReason = body.reason;
      return HttpResponse.json(grant);
    },
  ),
  http.get("*/core-api/agent-tools/requests", ({ request }) => {
    const campaignId = new URL(request.url).searchParams.get("campaignId");
    return HttpResponse.json({
      requests: campaignId
        ? toolRequestsFixture.filter((entry) => entry.campaignId === campaignId)
        : toolRequestsFixture,
    });
  }),
  http.get("*/core-api/agent-tools/owner-requests", ({ request }) => {
    const url = new URL(request.url);
    lastOwnerQuery = url.searchParams;
    const state = url.searchParams.get("state");
    return HttpResponse.json({
      requests: state
        ? ownerRequests.filter((entry) => entry.state === state)
        : ownerRequests,
    });
  }),
  http.post(
    "*/core-api/agent-tools/owner-requests/:request/decision",
    async ({ params, request }) => {
      if (ownerDecisionConflict) {
        return HttpResponse.json(
          {
            error: "agent tool policy revision changed",
            code: "AGENT_TOOL_POLICY_REVISION_CHANGED",
          },
          { status: 409 },
        );
      }
      const body = (await request.json()) as {
        approve: boolean;
        reason: string;
      };
      const requestId = String(params.request);
      const owner = ownerRequests.find(
        (entry) => entry.ownerRequestId === requestId,
      );
      if (!owner) return new HttpResponse(null, { status: 404 });
      if (owner.state !== "PENDING") {
        return HttpResponse.json(
          {
            error: "agent tool Owner request is already decided",
            code: "AGENT_TOOL_OWNER_REQUEST_DECIDED",
          },
          { status: 409 },
        );
      }
      owner.state = body.approve ? "APPROVED" : "DENIED";
      owner.decidedBy = "owner:fixture";
      owner.decidedAt = "2026-11-26T11:25:00Z";
      owner.decisionReason = body.reason;
      return HttpResponse.json({
        request: toolRequestsFixture.find(
          (entry) => entry.requestId === owner.requestId,
        ),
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

function renderView(locale: "en" | "es" = "en") {
  return render(
    <I18nProvider initialLocale={locale}>
      <ToolGrants />
    </I18nProvider>,
  );
}

async function waitForPolicy(locale: "en" | "es" = "en") {
  await screen.findByRole("heading", {
    name:
      locale === "en"
        ? "Tool acquisition policy"
        : "Política de adquisición de herramientas",
  });
  await screen.findByRole("heading", {
    name: locale === "en" ? "Temporary grants" : "Permisos temporales",
  });
}

function confirmationFor(title: string): HTMLElement {
  const node = screen.getByText(title);
  const container = node.closest(".ui-callout");
  expect(container).not.toBeNull();
  return container as HTMLElement;
}

beforeEach(() => {
  resetState();
  localStorage.clear();
});

describe("ToolGrants policy", () => {
  it("shows every capability class, owner-only classes, sources, revision and audit", async () => {
    renderView();
    await waitForPolicy();

    for (const classId of [
      "READ_REPOSITORY",
      "WRITE_SCOPED",
      "EXECUTE_FROZEN",
      "EXECUTE_ARBITRARY",
      "MCP_READONLY",
      "NETWORK",
      "SECRETS",
      "NEW_MCP_SERVER",
      "EXTERNAL_SIDE_EFFECT",
    ]) {
      expect(screen.getAllByText(classId).length).toBeGreaterThan(0);
    }
    expect(screen.getAllByText("Owner-only by default").length).toBe(
      toolPolicyViewFixture.defaultPolicy.ownerGrantClasses.length,
    );
    expect(screen.getByText("revision 4")).toBeDefined();
    expect(screen.getAllByText("Changed by Owner").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Seeded default").length).toBeGreaterThan(0);
    expect(
      (
        screen.getByRole("checkbox", {
          name: /Acquisition enabled/,
        }) as HTMLInputElement
      ).checked,
    ).toBe(true);
    expect(
      (screen.getByLabelText(/Max grants per attempt/) as HTMLInputElement)
        .value,
    ).toBe("8");
    expect(
      (screen.getByLabelText(/Default grant TTL/) as HTMLInputElement).value,
    ).toBe("900");
    expect(
      (screen.getByLabelText(/Maximum grant TTL/) as HTMLInputElement).value,
    ).toBe("3600");
    expect(
      (screen.getByLabelText(/Replans before escalation/) as HTMLInputElement)
        .value,
    ).toBe("2");

    await userEvent.setup().click(screen.getByText(/Policy audit \(1\)/));
    expect(
      (await screen.findAllByText(/Fixture policy for the Office/)).length,
    ).toBeGreaterThan(0);
  });

  it("validates numeric bounds and TTL order before calling Core", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();

    await user.clear(screen.getByLabelText(/Max grants per attempt/));
    await user.type(screen.getByLabelText(/Max grants per attempt/), "0");
    await user.clear(screen.getByLabelText(/Maximum grant TTL/));
    await user.type(screen.getByLabelText(/Maximum grant TTL/), "60");
    await user.type(screen.getByLabelText("Change reason"), "tighten bounds");
    await user.click(screen.getByRole("button", { name: "Save revision" }));

    expect(
      await screen.findByText(
        "Max grants per attempt must be an integer between 1 and 64.",
      ),
    ).toBeDefined();
    expect(lastPolicyPut).toBeNull();
  });

  it("saves the exact expected revision and records the reason", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();

    await user.clear(screen.getByLabelText(/Max grants per attempt/));
    await user.type(screen.getByLabelText(/Max grants per attempt/), "4");
    await user.selectOptions(
      screen.getByLabelText("Disposition for Network"),
      "AUTO",
    );
    expect(screen.getByText(/Automatic Network is outside/)).toBeDefined();
    await user.type(
      screen.getByLabelText("Change reason"),
      "Owner accepts the wider local class split.",
    );
    await user.click(screen.getByRole("button", { name: "Save revision" }));

    expect(
      await screen.findByText("Core saved policy revision 5."),
    ).toBeDefined();
    expect(lastPolicyPut).toMatchObject({
      expectedRevision: 4,
      reason: "Owner accepts the wider local class split.",
      policy: {
        maxGrantsPerAttempt: 4,
        ownerGrantClasses: ["SECRETS"],
      },
    });
    expect(lastPolicyPut?.policy.autoGrantClasses).toContain("NETWORK");
  });

  it("requires a consequence confirmation before disabling acquisition", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();

    await user.click(
      screen.getByRole("checkbox", { name: /Acquisition enabled/ }),
    );
    await user.type(screen.getByLabelText("Change reason"), "stop tool grants");
    await user.click(screen.getByRole("button", { name: "Save revision" }));

    expect(screen.getByText(/Disable tool acquisition\?/)).toBeDefined();
    expect(lastPolicyPut).toBeNull();
    await user.click(
      screen.getByRole("button", { name: "Disable acquisition" }),
    );
    await waitFor(() => expect(lastPolicyPut).not.toBeNull());
    expect(lastPolicyPut?.policy.enabled).toBe(false);
  });

  it("requires a reason and confirmation before resetting to the default", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();

    await user.click(
      screen.getByRole("button", { name: "Reset to seeded default" }),
    );
    expect(
      screen.getByText(/Enter a reason before saving or resetting/),
    ).toBeDefined();
    expect(lastPolicyPut).toBeNull();

    await user.type(screen.getByLabelText("Change reason"), "restore defaults");
    await user.click(
      screen.getByRole("button", { name: "Reset to seeded default" }),
    );
    const confirmation = confirmationFor(
      "Reset the policy to the seeded default revision 1?",
    );
    await user.click(
      within(confirmation).getByRole("button", { name: "Reset policy" }),
    );
    expect(
      await screen.findByText("Core reset the policy at revision 5."),
    ).toBeDefined();
    expect(lastPolicyPut).toMatchObject({
      reason: "restore defaults",
      policy: { maxGrantsPerAttempt: 8 },
    });
  });

  it("keeps the stale revision visible and reloads on a 409", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();

    policyPutConflict = true;
    await user.type(screen.getByLabelText("Change reason"), "stale attempt");
    await user.click(screen.getByRole("button", { name: "Save revision" }));
    expect(
      await screen.findByText(
        /This policy changed in Core after you loaded it/,
      ),
    ).toBeDefined();

    policyPutConflict = false;
    policyView = {
      ...policyView,
      revision: 5,
      reason: "Newer revision from Core.",
      createdAt: "2026-11-26T11:30:00Z",
    };
    await user.click(screen.getByRole("button", { name: "Reload policy" }));
    expect(await screen.findByText("revision 5")).toBeDefined();
  });

  it("guards refresh while the policy draft has unsaved edits", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();

    await user.clear(screen.getByLabelText(/Max grants per attempt/));
    await user.type(screen.getByLabelText(/Max grants per attempt/), "3");
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    expect(screen.getByText(/You have unsaved policy edits/)).toBeDefined();
    await user.click(
      screen.getByRole("button", { name: "Discard and refresh" }),
    );
    await waitFor(() =>
      expect(
        (screen.getByLabelText(/Max grants per attempt/) as HTMLInputElement)
          .value,
      ).toBe("8"),
    );
  });

  it("surfaces a 403 CSRF denial on a policy write", async () => {
    const user = userEvent.setup();
    server.use(
      http.put(
        "*/core-api/agent-tools/policy",
        () => new HttpResponse(null, { status: 403 }),
      ),
    );
    renderView();
    await waitForPolicy();

    await user.type(screen.getByLabelText("Change reason"), "csrf check");
    await user.click(screen.getByRole("button", { name: "Save revision" }));
    expect(
      await screen.findByText(/Core rejected the request \(403\)/),
    ).toBeDefined();
  });
});

describe("ToolGrants catalog", () => {
  it("lists trusted and untrusted sources with policy trust distinct from catalog trust", async () => {
    renderView();
    await waitForPolicy();
    const catalog = screen.getByTestId("tool-catalog-panel");
    expect(await within(catalog).findByText("Acme internal MCP")).toBeDefined();
    expect(within(catalog).getAllByText("Trusted").length).toBeGreaterThan(0);
    expect(within(catalog).getAllByText("Untrusted").length).toBeGreaterThan(0);
    expect(within(catalog).getAllByText("In policy").length).toBeGreaterThan(0);
    expect(
      within(catalog).getAllByText("Not in policy").length,
    ).toBeGreaterThan(0);
  });

  it("registers an untrusted source with inline validation", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();

    await user.click(screen.getByText("Register a source"));
    const form = screen
      .getByRole("button", { name: "Register untrusted source" })
      .closest("form") as HTMLFormElement;
    await user.type(within(form).getByLabelText("Source id"), "Bad ID");
    await user.click(
      within(form).getByRole("button", {
        name: "Register untrusted source",
      }),
    );
    expect(
      await within(form).findByText(/Use a lowercase source id/),
    ).toBeDefined();

    await user.clear(within(form).getByLabelText("Source id"));
    await user.type(within(form).getByLabelText("Source id"), "acme-2");
    await user.type(within(form).getByLabelText("Display name"), "Acme 2");
    await user.type(
      within(form).getByLabelText("HTTPS URI (optional)"),
      "https://mcp.acme.example/v2",
    );
    await user.type(within(form).getByLabelText("Decision reason"), "review");
    await user.click(
      within(form).getByRole("button", {
        name: "Register untrusted source",
      }),
    );

    const catalog = screen.getByTestId("tool-catalog-panel");
    expect(await within(catalog).findByText("Acme 2")).toBeDefined();
    expect(
      await within(catalog).findByText("Core registered Acme 2 as untrusted."),
    ).toBeDefined();
  });

  it("trusts a source only after an explicit audited decision with a reason", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();

    const catalog = screen.getByTestId("tool-catalog-panel");
    const acmeRow = within(catalog)
      .getByText("Acme internal MCP")
      .closest("tr");
    expect(acmeRow).not.toBeNull();
    await user.click(
      within(acmeRow as HTMLElement).getByRole("button", {
        name: "Trust source",
      }),
    );
    const confirmation = confirmationFor("Trust Acme internal MCP?");
    expect(
      within(confirmation).getByText(/one-time, audited decision/),
    ).toBeDefined();
    expect(
      (
        within(confirmation).getByRole("button", {
          name: "Trust source",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(true);
    await user.type(
      within(confirmation).getByLabelText("Decision reason"),
      "reviewed the MCP identity",
    );
    await user.click(
      within(confirmation).getByRole("button", { name: "Trust source" }),
    );

    expect(
      await within(catalog).findByText("Core trusted Acme internal MCP."),
    ).toBeDefined();
    await waitFor(() => expect(sources[3].trusted).toBe(true));
  });

  it("removes a trusted source from the policy without claiming catalog untrust", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();

    const catalog = screen.getByTestId("tool-catalog-panel");
    const coreRow = within(catalog)
      .getByText("Core tool gateway")
      .closest("tr");
    await user.click(
      within(coreRow as HTMLElement).getByRole("button", {
        name: "Remove from policy",
      }),
    );
    const confirmation = confirmationFor(
      "Remove Core tool gateway from the policy trusted sources?",
    );
    expect(
      within(confirmation).getByText(/Catalog trust is not withdrawn/),
    ).toBeDefined();
    await user.type(
      within(confirmation).getByLabelText("Decision reason"),
      "temporary removal",
    );
    await user.click(
      within(confirmation).getByRole("button", {
        name: "Remove from policy",
      }),
    );

    await waitFor(() => expect(lastPolicyPut).not.toBeNull());
    expect(lastPolicyPut?.policy.trustedSources).not.toContain("core");
    expect(
      await within(catalog).findByText(
        "Core removed core from the policy trusted sources. Catalog trust is unchanged.",
      ),
    ).toBeDefined();
    expect(sources.find((entry) => entry.sourceId === "core")?.trusted).toBe(
      true,
    );
  });
});

describe("ToolGrants grants", () => {
  it("renders every Core grant state and only offers revoke for ACTIVE", async () => {
    renderView();
    await waitForPolicy();
    const grantsPanel = screen.getByTestId("tool-grants-panel");
    expect(
      within(grantsPanel).getAllByText("Active").length,
    ).toBeGreaterThanOrEqual(2);
    expect(within(grantsPanel).getAllByText("Consumed").length).toBeGreaterThan(
      0,
    );
    expect(within(grantsPanel).getAllByText("Expired").length).toBeGreaterThan(
      0,
    );
    expect(within(grantsPanel).getAllByText("Revoked").length).toBeGreaterThan(
      0,
    );
    expect(
      within(grantsPanel).getAllByRole("button", { name: "Revoke" }),
    ).toHaveLength(2);
    expect(within(grantsPanel).getAllByText("Terminal").length).toBe(3);
    expect(
      within(grantsPanel).getByText(/native\/src\/agent_tools\.rs/),
    ).toBeDefined();
    expect(within(grantsPanel).getByText("network allowed")).toBeDefined();
  });

  it("sends Campaign, attempt, tool and state filters to Core", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();
    const grantsPanel = screen.getByTestId("tool-grants-panel");

    await user.type(
      within(grantsPanel).getByLabelText("Campaign id"),
      "campaign-1",
    );
    await user.type(
      within(grantsPanel).getByLabelText("Attempt id"),
      "attempt-1",
    );
    await user.type(
      within(grantsPanel).getByLabelText("Tool id"),
      "write_file",
    );
    await user.selectOptions(
      within(grantsPanel).getByLabelText("Grant state"),
      "ACTIVE",
    );
    await user.click(
      within(grantsPanel).getByRole("button", { name: "Apply filters" }),
    );

    await waitFor(() =>
      expect(lastGrantQuery?.get("toolId")).toBe("write_file"),
    );
    expect(lastGrantQuery?.get("campaignId")).toBe("campaign-1");
    expect(lastGrantQuery?.get("attemptId")).toBe("attempt-1");
    expect(lastGrantQuery?.get("state")).toBe("ACTIVE");
    expect(
      within(grantsPanel).getAllByText("Active").length,
    ).toBeGreaterThanOrEqual(1);
  });

  it("requires a reason and confirmation before revoking an ACTIVE grant", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();
    const grantsPanel = screen.getByTestId("tool-grants-panel");

    const writeGrantRow = within(grantsPanel)
      .getByTitle("grant-active-write-1")
      .closest("tr");
    await user.click(
      within(writeGrantRow as HTMLElement).getByRole("button", {
        name: "Revoke",
      }),
    );
    const confirmation = confirmationFor("Revoke the grant for write_file?");
    expect(
      within(confirmation).getByText(/cannot be restored or transferred/),
    ).toBeDefined();
    await user.type(
      within(confirmation).getByLabelText("Revocation reason"),
      "attempt no longer needs the write",
    );
    await user.click(
      within(confirmation).getByRole("button", { name: "Revoke grant" }),
    );

    expect(
      await screen.findByText(
        "Core revoked the grant. A new attempt needs a new grant.",
      ),
    ).toBeDefined();
    await waitFor(() =>
      expect(
        grants.find((entry) => entry.grantId === "grant-active-write-1")?.state,
      ).toBe("REVOKED"),
    );
  });

  it("surfaces a 403 on revoke without changing the visible state", async () => {
    const user = userEvent.setup();
    revokeStatus = 403;
    renderView();
    await waitForPolicy();
    const grantsPanel = screen.getByTestId("tool-grants-panel");
    const row = within(grantsPanel)
      .getByTitle("grant-active-write-1")
      .closest("tr");
    await user.click(
      within(row as HTMLElement).getByRole("button", { name: "Revoke" }),
    );
    const confirmation = confirmationFor("Revoke the grant for write_file?");
    await user.type(
      within(confirmation).getByLabelText("Revocation reason"),
      "check CSRF",
    );
    await user.click(
      within(confirmation).getByRole("button", { name: "Revoke grant" }),
    );
    expect(
      await screen.findByText(/Core rejected the request \(403\)/),
    ).toBeDefined();
    expect(
      grants.find((entry) => entry.grantId === "grant-active-write-1")?.state,
    ).toBe("ACTIVE");
  });
});

describe("ToolGrants owner requests", () => {
  it("defaults to PENDING and shows the exact effect and delivery boundary", async () => {
    renderView();
    await waitForPolicy();
    expect(lastOwnerQuery?.get("state")).toBe("PENDING");
    const panel = screen.getByTestId("tool-owner-requests-panel");
    expect(within(panel).getAllByText("Pending").length).toBeGreaterThanOrEqual(
      2,
    );
    expect(
      within(panel).getByText(/NETWORK and SECRETS are Owner-granted/),
    ).toBeDefined();
  });

  it("approves a request only after confirmation and a reason, then refreshes grants", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();
    const panel = screen.getByTestId("tool-owner-requests-panel");
    const row = within(panel).getByText("fetch-docs").closest("tr");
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
    expect(
      within(confirmation).getByText(
        /Core fails approval closed with AGENT_TOOL_POLICY_REVISION_CHANGED/,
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
      await screen.findByText(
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

  it("denies a request with a reason and keeps the tool unavailable", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();
    const panel = screen.getByTestId("tool-owner-requests-panel");
    const row = within(panel).getByText("fetch-docs").closest("tr");
    await user.click(
      within(row as HTMLElement).getByRole("button", { name: "Deny" }),
    );
    const confirmation = confirmationFor("Deny Owner access for fetch-docs?");
    await user.type(
      within(confirmation).getByLabelText("Decision reason"),
      "no legitimate need",
    );
    await user.click(
      within(confirmation).getByRole("button", { name: "Deny request" }),
    );
    expect(
      await screen.findByText(
        "Core denied the request. The tool remains unavailable.",
      ),
    ).toBeDefined();
    await waitFor(() =>
      expect(
        ownerRequests.find((entry) => entry.ownerRequestId === "owner-1")
          ?.state,
      ).toBe("DENIED"),
    );
  });

  it("surfaces a policy-revision race as a closed decision", async () => {
    const user = userEvent.setup();
    ownerDecisionConflict = true;
    renderView();
    await waitForPolicy();
    const panel = screen.getByTestId("tool-owner-requests-panel");
    const row = within(panel).getByText("fetch-docs").closest("tr");
    await user.click(
      within(row as HTMLElement).getByRole("button", { name: "Approve" }),
    );
    const confirmation = confirmationFor(
      "Approve Owner access for fetch-docs?",
    );
    await user.type(
      within(confirmation).getByLabelText("Decision reason"),
      "stale policy",
    );
    await user.click(
      within(confirmation).getByRole("button", {
        name: "Approve request",
      }),
    );
    expect(
      await screen.findByText(
        /The acquisition policy revision changed after this request was created/,
      ),
    ).toBeDefined();
    expect(
      ownerRequests.find((entry) => entry.ownerRequestId === "owner-1")?.state,
    ).toBe("PENDING");
  });

  it("filters decided and expired requests and renders the durable decision", async () => {
    const user = userEvent.setup();
    renderView();
    await waitForPolicy();
    const panel = screen.getByTestId("tool-owner-requests-panel");
    await user.selectOptions(
      within(panel).getByLabelText("Decision state"),
      "APPROVED",
    );
    expect(
      await within(panel).findByText(
        "Owner approved the exact read-only documentation call.",
      ),
    ).toBeDefined();

    await user.selectOptions(
      within(panel).getByLabelText("Decision state"),
      "DENIED",
    );
    expect(
      await within(panel).findByText(
        "Owner denied secret access for this attempt.",
      ),
    ).toBeDefined();

    await user.selectOptions(
      within(panel).getByLabelText("Decision state"),
      "EXPIRED",
    );
    const expiredRow = (await within(panel).findByTitle("owner-5")).closest(
      "tr",
    );
    expect(
      within(expiredRow as HTMLElement).getByText("Expired"),
    ).toBeDefined();
    expect(
      within(expiredRow as HTMLElement).queryByRole("button", {
        name: "Approve",
      }),
    ).toBeNull();
  });
});

describe("ToolGrants states and language", () => {
  it("keeps the last projection and announces offline", async () => {
    renderView();
    await waitForPolicy();
    window.dispatchEvent(new Event("offline"));
    expect(await screen.findByText(/You are offline\./)).toBeDefined();
    expect(screen.getByText("Temporary grants")).toBeDefined();
  });

  it("renders the policy, catalog, grants and owner panels in Spanish", async () => {
    renderView("es");
    await waitForPolicy("es");
    expect(
      screen.getByRole("heading", {
        name: "Permisos y adquisición de herramientas",
      }),
    ).toBeDefined();
    expect(
      screen.getByRole("heading", { name: "Catálogo confiable" }),
    ).toBeDefined();
    expect(
      screen.getByRole("heading", { name: "Solicitudes del Owner" }),
    ).toBeDefined();
    expect(
      screen.getAllByText("Solo Owner por defecto").length,
    ).toBeGreaterThan(0);
    expect(
      screen.getByRole("button", { name: "Guardar revisión" }),
    ).toBeDefined();
  });
});
