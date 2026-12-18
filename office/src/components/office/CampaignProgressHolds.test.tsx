import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { type CampaignProgress, CoreApiError } from "../../coreApi";
import { I18nProvider } from "../../i18n";
import { CampaignProgressHolds } from "./CampaignProgressHolds";

const mocks = vi.hoisted(() => ({
  resolveCampaignProgressHold: vi.fn(),
}));

vi.mock("../../coreApi", () => {
  class MockCoreApiError extends Error {
    readonly status: number;
    constructor(status: number, message: string) {
      super(message);
      this.status = status;
    }
  }
  return {
    coreApi: mocks,
    CoreApiError: MockCoreApiError,
  };
});

const progress: CampaignProgress = {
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
};

function renderHolds(
  value: CampaignProgress | null = progress,
  error: string | null = null,
) {
  const onResolved = vi.fn().mockResolvedValue(undefined);
  render(
    <I18nProvider initialLocale="en">
      <CampaignProgressHolds
        campaignId="c1"
        progress={value}
        error={error}
        onResolved={onResolved}
      />
    </I18nProvider>,
  );
  return onResolved;
}

describe("CampaignProgressHolds", () => {
  beforeEach(() => {
    mocks.resolveCampaignProgressHold.mockReset();
  });

  it("shows an honest empty state and a load error without inventing holds", () => {
    const onResolved = renderHolds(
      { campaignId: "c1", state: null, openHolds: [] },
      null,
    );
    expect(screen.getByText(/No open progress holds/)).toBeDefined();
    expect(screen.queryByRole("button", { name: "Resolve hold" })).toBeNull();
    expect(onResolved).not.toHaveBeenCalled();
  });

  it("shows the load error when the projection is unavailable", () => {
    renderHolds(null, "Progress state is unavailable.");
    expect(screen.getByRole("alert").textContent).toBe(
      "Progress state is unavailable.",
    );
    expect(screen.queryByText(/No open progress holds/)).toBeNull();
  });

  it("requires a reason and submits the selected explicit resolution", async () => {
    mocks.resolveCampaignProgressHold.mockResolvedValue({
      ...progress.openHolds[0],
      resolvedAt: "2026-12-18T10:05:00Z",
      resolution: "VERIFIED_CHANGE",
      resolvedBy: "device:operator",
    });
    const onResolved = renderHolds();
    const user = userEvent.setup();
    expect(
      screen.getByText(
        "unit-1: 2 stagnant, 1 unsuccessful replans, 0 verified advances",
      ),
    ).toBeDefined();
    await user.click(screen.getByRole("button", { name: "Resolve hold" }));
    expect(screen.getByRole("alert").textContent).toBe(
      "A resolution reason of up to 2000 characters is required.",
    );
    expect(mocks.resolveCampaignProgressHold).not.toHaveBeenCalled();

    await user.selectOptions(
      screen.getByLabelText("Resolution"),
      "VERIFIED_CHANGE",
    );
    await user.type(
      screen.getByLabelText("Resolution reason"),
      "verified candidate acceptance",
    );
    await user.click(screen.getByRole("button", { name: "Resolve hold" }));
    await waitFor(() =>
      expect(mocks.resolveCampaignProgressHold).toHaveBeenCalledWith(
        "c1",
        "unit-1",
        {
          resolution: "VERIFIED_CHANGE",
          reason: "verified candidate acceptance",
        },
      ),
    );
    expect(onResolved).toHaveBeenCalledTimes(1);
  });

  it("surfaces a typed Core error and keeps the form available for retry", async () => {
    mocks.resolveCampaignProgressHold.mockRejectedValue(
      new CoreApiError(404, "hold already resolved", { code: "NOT_FOUND" }),
    );
    renderHolds();
    const user = userEvent.setup();
    await user.type(
      screen.getByLabelText("Resolution reason"),
      "retry after operator check",
    );
    await user.click(screen.getByRole("button", { name: "Resolve hold" }));
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toBe(
        "hold already resolved",
      ),
    );
    expect(
      (
        screen.getByRole("button", {
          name: "Resolve hold",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);
  });
});
