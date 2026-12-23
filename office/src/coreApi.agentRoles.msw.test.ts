import { HttpResponse, http } from "msw";
import { setupServer } from "msw/node";
import { afterAll, afterEach, beforeAll, describe, expect, it } from "vitest";
import { CoreApiError, coreApi } from "./coreApi";
import { rolesFixture } from "./test/agentRolesFixture";

const server = setupServer();

beforeAll(() => server.listen());
afterEach(() => {
  server.resetHandlers();
  // biome-ignore lint/suspicious/noDocumentCookie: jsdom lacks the Cookie Store API and the request helper reads document.cookie.
  document.cookie = "factory_csrf=; Max-Age=0; path=/";
});
afterAll(() => server.close());

const securityOverride = {
  specialization: "security" as const,
  provider: "codex",
  model: "gpt-6-luna",
  thinking: "high" as const,
  revision: 2,
  source: "EXPLICIT" as const,
  updatedAt: "2026-11-26T10:00:00Z",
};

describe("reviewer specialization override Core API boundary", () => {
  it("sends the exact PUT revision, provider, model and thinking with CSRF", async () => {
    // biome-ignore lint/suspicious/noDocumentCookie: jsdom lacks the Cookie Store API and the request helper reads document.cookie.
    document.cookie = "factory_csrf=csrf-token";
    let method = "";
    let pathname = "";
    let received: unknown = null;
    let csrf: string | null = null;
    server.use(
      http.put(
        "*/core-api/agent-roles/reviewer/overrides/security",
        async ({ request }) => {
          method = request.method;
          pathname = new URL(request.url).pathname;
          received = await request.json();
          csrf = request.headers.get("x-factory-csrf");
          return HttpResponse.json({
            ...securityOverride,
            revision: 2,
            thinking: "high",
          });
        },
      ),
    );
    const saved = await coreApi.updateAgentReviewerRouteOverride("security", {
      expectedRevision: null,
      provider: "codex",
      model: "gpt-6-luna",
      thinking: "high",
    });
    expect(saved).toEqual({ ...securityOverride, revision: 2 });
    expect(method).toBe("PUT");
    expect(pathname).toBe("/core-api/agent-roles/reviewer/overrides/security");
    expect(csrf).toBe("csrf-token");
    expect(received).toEqual({
      expectedRevision: null,
      provider: "codex",
      model: "gpt-6-luna",
      thinking: "high",
    });
  });

  it("sends the exact DELETE expected revision and accepts 204", async () => {
    // biome-ignore lint/suspicious/noDocumentCookie: jsdom lacks the Cookie Store API and the request helper reads document.cookie.
    document.cookie = "factory_csrf=csrf-token";
    let method = "";
    let pathname = "";
    let received: unknown = null;
    let csrf: string | null = null;
    server.use(
      http.delete(
        "*/core-api/agent-roles/reviewer/overrides/security",
        async ({ request }) => {
          method = request.method;
          pathname = new URL(request.url).pathname;
          received = await request.json();
          csrf = request.headers.get("x-factory-csrf");
          return new HttpResponse(null, { status: 204 });
        },
      ),
    );
    await expect(
      coreApi.clearAgentReviewerRouteOverride("security", 2),
    ).resolves.toBeUndefined();
    expect(method).toBe("DELETE");
    expect(pathname).toBe("/core-api/agent-roles/reviewer/overrides/security");
    expect(csrf).toBe("csrf-token");
    expect(received).toEqual({ expectedRevision: 2 });
  });

  it("preserves a typed stale-revision conflict on override writes", async () => {
    server.use(
      http.put("*/core-api/agent-roles/reviewer/overrides/security", () =>
        HttpResponse.json(
          {
            error: "reviewer route override revision is stale",
            code: "AGENT_ROLE_REVISION_STALE",
          },
          { status: 409 },
        ),
      ),
    );
    const error = await coreApi
      .updateAgentReviewerRouteOverride("security", {
        expectedRevision: 1,
        provider: "codex",
        model: "gpt-6-luna",
        thinking: "high",
      })
      .catch((cause: unknown) => cause);
    expect(error).toBeInstanceOf(CoreApiError);
    expect(error).toMatchObject({
      status: 409,
      code: "AGENT_ROLE_REVISION_STALE",
    });
  });

  it("decodes reviewerSpecializationOverrides including thinking", async () => {
    server.use(
      http.get("*/core-api/agent-roles", () =>
        HttpResponse.json({ roles: rolesFixture }),
      ),
    );
    const response = await coreApi.listAgentRoles();
    const reviewer = response.roles.find((role) => role.role === "reviewer");
    expect(reviewer?.reviewerSpecializationOverrides).toEqual([
      {
        specialization: "security",
        provider: "codex",
        model: "gpt-6-luna",
        thinking: "high",
        revision: 1,
        source: "EXPLICIT",
        updatedAt: "2026-11-26T10:00:00Z",
      },
    ]);
  });
});
