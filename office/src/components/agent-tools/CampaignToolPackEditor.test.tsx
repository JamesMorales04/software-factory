import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { HttpResponse, http } from "msw";
import { setupServer } from "msw/node";
import { afterAll, afterEach, beforeAll, describe, expect, it } from "vitest";
import { I18nProvider } from "../../i18n";
import { toolCatalogEntriesFixture } from "../../test/toolGrantsFixture";
import { CampaignToolPackEditor } from "./CampaignToolPackEditor";

let lastWrite: unknown = null;

const server = setupServer(
  http.get("*/core-api/agent-tools/catalog", () =>
    HttpResponse.json({ entries: toolCatalogEntriesFixture }),
  ),
  http.get("*/core-api/tool_gateway/status", () =>
    HttpResponse.json({
      enabled: true,
      servers: [{ id: "context7", transport: "http" }],
      tools: [
        {
          id: "context7.query-docs",
          server: "context7",
          readOnly: true,
          hint: "{}",
        },
      ],
      maxCallsPerMinute: 60,
      recentCalls: [],
    }),
  ),
  http.post(
    "*/core-api/campaigns/:campaign/agent-runtime/tool-pack",
    async ({ request }) => {
      const body = (await request.json()) as {
        role: string;
        allowedTools: string[];
        gatewayTools: Array<{
          id: string;
          server: string;
          readOnly: boolean;
          hint: string;
        }>;
        skills: unknown[];
      };
      lastWrite = body;
      return HttpResponse.json({
        campaignId: "campaign-1",
        role: body.role,
        allowedTools: body.allowedTools,
        gatewayTools: body.gatewayTools,
        skills: body.skills,
        source: "OWNER_CONFIGURED",
      });
    },
  ),
);

beforeAll(() => server.listen());
afterEach(() => {
  server.resetHandlers();
  lastWrite = null;
});
afterAll(() => server.close());

describe("CampaignToolPackEditor", () => {
  it("persists a canonical read-only gateway tool with gateway_call", async () => {
    const user = userEvent.setup();
    render(
      <I18nProvider initialLocale="en">
        <CampaignToolPackEditor campaignId="campaign-1" />
      </I18nProvider>,
    );
    await user.click(
      screen.getByRole("button", { name: "Configure V3 tool pack" }),
    );
    await screen.findByText("context7.query-docs · context7 · read-only");
    await user.click(
      screen.getByRole("checkbox", {
        name: "context7.query-docs · context7 · read-only",
      }),
    );
    await user.click(screen.getByRole("button", { name: "Save tool pack" }));
    expect(
      await screen.findByText(
        "The V3 tool pack was persisted for this Campaign.",
      ),
    ).toBeDefined();
    await waitFor(() =>
      expect(lastWrite).toEqual({
        role: "implementer",
        allowedTools: expect.arrayContaining(["write_file", "gateway_call"]),
        gatewayTools: [
          {
            id: "context7.query-docs",
            server: "context7",
            readOnly: true,
            hint: "{}",
          },
        ],
        skills: [],
      }),
    );
  });
});
