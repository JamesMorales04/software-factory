import { HttpResponse, http } from "msw";
import { setupServer } from "msw/node";
import { afterAll, afterEach, beforeAll, describe, expect, it } from "vitest";
import { CoreApiError, coreApi } from "./coreApi";
import {
  toolGrantsFixture,
  toolOwnerRequestsFixture,
  toolPolicyFixture,
  toolPolicyViewFixture,
} from "./test/toolGrantsFixture";

const server = setupServer();

beforeAll(() => server.listen());
afterEach(() => {
  server.resetHandlers();
  // biome-ignore lint/suspicious/noDocumentCookie: jsdom lacks the Cookie Store API and the request helper reads document.cookie.
  document.cookie = "factory_csrf=; Max-Age=0; path=/";
});
afterAll(() => server.close());

describe("tool grant Core API boundary", () => {
  it("decodes the policy projection", async () => {
    server.use(
      http.get("*/core-api/agent-tools/policy", () =>
        HttpResponse.json(toolPolicyViewFixture),
      ),
    );
    await expect(coreApi.getToolGrantPolicy()).resolves.toEqual(
      toolPolicyViewFixture,
    );
  });

  it("sends the exact revision, policy and reason with CSRF on a policy write", async () => {
    // biome-ignore lint/suspicious/noDocumentCookie: jsdom lacks the Cookie Store API and the request helper reads document.cookie.
    document.cookie = "factory_csrf=csrf-token";
    let received: unknown = null;
    let csrf: string | null = null;
    server.use(
      http.put("*/core-api/agent-tools/policy", async ({ request }) => {
        received = await request.json();
        csrf = request.headers.get("x-factory-csrf");
        return HttpResponse.json({ ...toolPolicyViewFixture, revision: 5 });
      }),
    );
    const view = await coreApi.updateToolGrantPolicy(
      4,
      toolPolicyFixture,
      "reviewed the class split",
    );
    expect(view.revision).toBe(5);
    expect(csrf).toBe("csrf-token");
    expect(received).toMatchObject({
      expectedRevision: 4,
      reason: "reviewed the class split",
      policy: {
        maxGrantsPerAttempt: 8,
        ownerGrantClasses: ["NETWORK", "SECRETS", "EXECUTE_ARBITRARY"],
      },
    });
  });

  it("builds only the provided grant filters", async () => {
    let query = new URLSearchParams();
    server.use(
      http.get("*/core-api/agent-tools/grants", ({ request }) => {
        query = new URL(request.url).searchParams;
        return HttpResponse.json({ grants: toolGrantsFixture });
      }),
    );
    const result = await coreApi.listToolGrants({
      campaignId: "campaign-1",
      state: "ACTIVE",
      attemptId: "  ",
      toolId: "",
    });
    expect(result.grants).toHaveLength(toolGrantsFixture.length);
    expect(query?.get("campaignId")).toBe("campaign-1");
    expect(query?.get("state")).toBe("ACTIVE");
    expect(query?.has("attemptId")).toBe(false);
    expect(query?.has("toolId")).toBe(false);
  });

  it("omits the Owner state filter when it is not supplied", async () => {
    let query = new URLSearchParams();
    server.use(
      http.get("*/core-api/agent-tools/owner-requests", ({ request }) => {
        query = new URL(request.url).searchParams;
        return HttpResponse.json({ requests: toolOwnerRequestsFixture });
      }),
    );
    await coreApi.listToolOwnerRequests();
    expect(query?.toString()).toBe("");
  });

  it("posts the Owner decision exactly", async () => {
    let received: unknown = null;
    server.use(
      http.post(
        "*/core-api/agent-tools/owner-requests/:id/decision",
        async ({ request }) => {
          received = await request.json();
          return HttpResponse.json({
            request: null,
            grant: null,
            ownerRequest: toolOwnerRequestsFixture[0],
            fallbackPermitted: false,
          });
        },
      ),
    );
    await coreApi.decideToolOwnerRequest(
      "owner-1",
      true,
      "exact read-only need",
    );
    expect(received).toEqual({
      approve: true,
      reason: "exact read-only need",
    });
  });

  it("preserves a typed 409 policy-revision race", async () => {
    server.use(
      http.put("*/core-api/agent-tools/policy", () =>
        HttpResponse.json(
          {
            error: "agent tool policy revision changed",
            code: "AGENT_TOOL_POLICY_REVISION_CHANGED",
          },
          { status: 409 },
        ),
      ),
    );
    const error = await coreApi
      .updateToolGrantPolicy(4, toolPolicyFixture, "stale")
      .catch((cause: unknown) => cause);
    expect(error).toBeInstanceOf(CoreApiError);
    expect(error).toMatchObject({
      status: 409,
      code: "AGENT_TOOL_POLICY_REVISION_CHANGED",
    });
  });
});
