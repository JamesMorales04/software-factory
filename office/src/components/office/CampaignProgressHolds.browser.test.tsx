import { expect, test, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-react";
import { I18nProvider } from "../../i18n";
import { CampaignProgressHolds } from "./CampaignProgressHolds";
import "../../styles.css";

const mocks = vi.hoisted(() => ({
  resolveCampaignProgressHold: vi.fn(),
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

test("keeps the progress hold form reachable without overflow at every viewport", async () => {
  mocks.resolveCampaignProgressHold.mockResolvedValue(undefined);
  await render(
    <I18nProvider initialLocale="en">
      <CampaignProgressHolds
        campaignId="c1"
        progress={{
          campaignId: "c1",
          state: {
            schemaVersion: 1,
            workItems: {
              "unit-1": {
                workItemId: "unit-1",
                stagnantCheckpoints: 2,
                unsuccessfulReplans: 1,
                verifiedAdvances: 0,
                lastSequence: 4,
              },
            },
          },
          openHolds: [
            {
              holdId: "hold-1",
              campaignId: "c1",
              workItemId: "unit-1",
              state: "DIAGNOSE",
              reason: "deterministic progress supervision",
              checkpointId: "checkpoint-2",
              createdAt: "2026-12-18T10:00:00Z",
              resolvedAt: null,
              resolution: null,
              resolvedBy: null,
            },
          ],
        }}
        error={null}
        onResolved={() => undefined}
      />
    </I18nProvider>,
  );

  await expect
    .element(page.getByRole("heading", { name: "Progress holds" }))
    .toBeVisible();

  for (const width of [1440, 834, 390, 320]) {
    await page.viewport(width, 900);
    await new Promise((resolve) => requestAnimationFrame(resolve));
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(
      window.innerWidth + 1,
    );
    await expect.element(page.getByLabelText("Resolution")).toBeVisible();
    await expect
      .element(page.getByLabelText("Resolution reason"))
      .toBeVisible();
    await expect
      .element(page.getByRole("button", { name: "Resolve hold" }))
      .toBeVisible();
  }
});
