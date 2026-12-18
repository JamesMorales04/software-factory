import { expect, test, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-react";
import { I18nProvider } from "../../i18n";
import { rolesFixture } from "../../test/agentRolesFixture";
import {
  runtimeHandoffsFixture,
  runtimeStatusFixture,
  runtimeSupervisionFixture,
} from "../../test/agentRuntimeFixture";
import { CampaignAgentRuntime } from "./CampaignAgentRuntime";
import "../../styles.css";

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
    readonly status = 500;
    readonly code = null;
    readonly reason = null;
    readonly body = null;
  }
  return { coreApi: mocks, CoreApiError };
});

function prepareMocks(handoffs = runtimeHandoffsFixture) {
  mocks.getCampaignAgentRuntime.mockResolvedValue({
    ...runtimeStatusFixture,
    openHandoffCount: handoffs.filter((entry) =>
      ["CREATED", "VALIDATED", "DISPATCHED", "ACCEPTED", "RUNNING"].includes(
        entry.state,
      ),
    ).length,
  });
  mocks.listCampaignAgentHandoffs.mockResolvedValue({ handoffs });
  mocks.getCampaignAgentSupervision.mockResolvedValue(
    runtimeSupervisionFixture,
  );
  mocks.listAgentRoles.mockResolvedValue({ roles: rolesFixture });
  mocks.getAgenticPlan.mockResolvedValue({ graph: null });
  mocks.prepareCampaignAgentRuntime.mockResolvedValue(undefined);
  mocks.listToolGrants.mockResolvedValue({ grants: [] });
  mocks.listToolRequests.mockResolvedValue({ requests: [] });
  mocks.listToolOwnerRequests.mockResolvedValue({ requests: [] });
  mocks.revokeToolGrant.mockResolvedValue(undefined);
  mocks.decideToolOwnerRequest.mockResolvedValue(undefined);
}

async function renderRuntime() {
  await render(
    <I18nProvider initialLocale="en">
      <CampaignAgentRuntime
        campaignId="campaign-1"
        campaignStatus="AUTHORIZED"
      />
    </I18nProvider>,
  );
  await expect
    .element(page.getByRole("heading", { name: "Agent runtime" }))
    .toBeVisible();
}

test("keeps the runtime surface usable at every viewport without page overflow", async () => {
  prepareMocks();
  await renderRuntime();

  for (const width of [1440, 834, 390, 320]) {
    await page.viewport(width, 900);
    await new Promise((resolve) => requestAnimationFrame(resolve));
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(
      window.innerWidth + 1,
    );
    await expect
      .element(page.getByRole("heading", { name: "Preparation" }))
      .toBeVisible();
    await expect
      .element(page.getByRole("heading", { name: "Handoff ledger" }))
      .toBeVisible();
    await expect
      .element(page.getByRole("heading", { name: "Per-role usage" }))
      .toBeVisible();
    await expect
      .element(page.getByRole("button", { name: "Refresh" }))
      .toBeVisible();
  }

  await page.viewport(390, 900);
  await new Promise((resolve) => requestAnimationFrame(resolve));
  const cell = document.querySelector(
    ".agent-runtime .table-responsive td",
  ) as HTMLElement;
  expect(cell).not.toBeNull();
  expect(getComputedStyle(cell).display).toBe("flex");
  expect(
    getComputedStyle(
      document.querySelector(
        ".agent-runtime .table-responsive thead",
      ) as HTMLElement,
    ).position,
  ).toBe("absolute");
});

test("moves focus to the preparation confirmation and keeps it keyboard reachable", async () => {
  prepareMocks([]);
  await renderRuntime();
  const prepare = page.getByRole("button", { name: "Prepare role runtime" });
  const prepareElement = (await prepare.element()) as HTMLButtonElement;
  expect(prepareElement.disabled).toBe(false);
  await prepare.click();
  await expect
    .element(
      page.getByRole("heading", {
        name: "Prepare this Campaign through its role runtime?",
      }),
    )
    .toBeVisible();
  const confirm = page.getByRole("button", { name: "Confirm and prepare" });
  await expect.element(confirm).toBeVisible();
  await new Promise((resolve) => requestAnimationFrame(resolve));
  expect(document.activeElement?.textContent).toContain("Confirm and prepare");
});
