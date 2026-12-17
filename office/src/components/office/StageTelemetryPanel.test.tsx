import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  CampaignStageTelemetry,
  StageTelemetry as StageTelemetryRow,
} from "../../generated/stageTelemetry";
import { STAGE_ORDER } from "../../stageTelemetryValidation";
import { StageTelemetryPanel } from "./StageTelemetryPanel";

const mocks = vi.hoisted(() => ({
  getCampaignStageTelemetry: vi.fn(),
}));

vi.mock("../../coreApi", () => ({
  coreApi: mocks,
  CoreApiError: class CoreApiError extends Error {
    readonly status: number;
    constructor(status: number, message: string) {
      super(message);
      this.name = "CoreApiError";
      this.status = status;
    }
  },
}));

function stage(overrides: Partial<StageTelemetryRow> = {}): StageTelemetryRow {
  return {
    stage: "PLAN",
    status: "SUCCEEDED",
    cause: "NONE",
    recordId: "plan-1",
    sourceStatus: "FROZEN",
    runId: null,
    attemptId: null,
    candidateId: null,
    startedAt: "2026-11-24T10:00:00Z",
    finishedAt: "2026-11-24T10:01:00Z",
    durationMs: 60_000,
    timingBasis: "RECORD",
    wait: "NONE",
    waitingSince: null,
    cleanup: "NOT_APPLICABLE",
    records: 1,
    retries: 0,
    expectedRecords: null,
    usage: {
      attribution: "PROVIDER_FREE",
      coverage: "NOT_APPLICABLE",
      calls: 0,
      measuredCalls: 0,
      unknownCalls: 0,
      pendingCalls: 0,
      releasedCalls: 0,
      inputTokens: 0,
      outputTokens: 0,
      costMicros: 0,
      truncated: false,
    },
    inconsistent: false,
    truncated: false,
    accepted: false,
    ...overrides,
  };
}

function stageSet(
  overrides: Partial<StageTelemetryRow> = {},
): StageTelemetryRow[] {
  return STAGE_ORDER.map((name) =>
    name === "PLAN"
      ? stage(overrides)
      : stage({
          stage: name,
          status: "NO_RUN",
          cause: "NOT_REACHED",
          recordId: null,
          sourceStatus: null,
          startedAt: null,
          finishedAt: null,
          durationMs: null,
          records: 0,
          ...overrides,
        }),
  );
}

function data(
  overrides: Partial<CampaignStageTelemetry> = {},
): CampaignStageTelemetry {
  return {
    schemaVersion: 1,
    campaignId: "campaign-1",
    actionId: "action-1",
    projectId: "project-1",
    requestId: "request-1",
    effectiveStatus: "EXECUTING",
    accepted: false,
    stages: stageSet(),
    recovery: {
      openHolds: 0,
      holds: [],
      stagnantCheckpoints: 0,
      diagnoseDecisions: 0,
      replanDecisions: 0,
      escalateDecisions: 0,
      awaitingAuthorization: 0,
      awaitingReconciliation: 0,
      latestCheckpointAt: null,
      truncated: false,
    },
    coverage: "COMPLETE",
    coverageReasons: [],
    ledgerSequence: 42,
    truncated: false,
    ...overrides,
  };
}

beforeEach(() => {
  mocks.getCampaignStageTelemetry.mockReset();
});

describe("StageTelemetryPanel", () => {
  it("loads the frozen projection and renders the ledger sequence", async () => {
    mocks.getCampaignStageTelemetry.mockResolvedValue(data());
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    expect(await screen.findByText("Ledger #42")).toBeDefined();
    expect(mocks.getCampaignStageTelemetry).toHaveBeenCalledWith("campaign-1");
  });

  it("renders an error with retry when the first read fails", async () => {
    mocks.getCampaignStageTelemetry.mockRejectedValue(new Error("boom"));
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    expect(await screen.findByText("boom")).toBeDefined();
    expect(screen.getByRole("button", { name: "Retry" })).toBeDefined();
  });

  it("stops polling after a terminal 404", async () => {
    vi.useFakeTimers();
    try {
      mocks.getCampaignStageTelemetry.mockRejectedValue(
        Object.assign(new Error("not found"), { status: 404 }),
      );
      render(<StageTelemetryPanel campaignId="campaign-1" pollMs={10} />);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(100);
      });
      expect(mocks.getCampaignStageTelemetry).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("disables refresh while a request is in flight", async () => {
    let resolve: (value: CampaignStageTelemetry) => void = () => undefined;
    const pending = new Promise<CampaignStageTelemetry>((done) => {
      resolve = done;
    });
    mocks.getCampaignStageTelemetry.mockReturnValueOnce(pending);
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    await act(async () => {
      await Promise.resolve();
    });
    const refresh = screen.getByRole("button", { name: "Refresh telemetry" });
    expect(refresh.hasAttribute("disabled")).toBe(true);
    expect(refresh.getAttribute("aria-busy")).toBe("true");
    resolve(data());
    expect(await screen.findByText("Ledger #42")).toBeDefined();
  });

  it("reports a missing route honestly without a retry action", async () => {
    mocks.getCampaignStageTelemetry.mockRejectedValue(
      Object.assign(new Error("not found"), { status: 404 }),
    );
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    expect(
      await screen.findByText("Stage telemetry is unavailable"),
    ).toBeDefined();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
    expect(
      screen.queryByRole("button", { name: "Refresh telemetry" }),
    ).toBeNull();
  });

  it("keeps the last data and marks it stale after a failed refresh", async () => {
    mocks.getCampaignStageTelemetry.mockResolvedValue(data());
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    expect(await screen.findByText("Ledger #42")).toBeDefined();
    mocks.getCampaignStageTelemetry.mockRejectedValueOnce(
      new Error("network down"),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Refresh telemetry" }),
    );
    expect(
      await screen.findByText("Showing the last loaded telemetry."),
    ).toBeDefined();
    expect(screen.getByText("network down")).toBeDefined();
  });

  it("classifies an all-NO_RUN projection as empty", async () => {
    mocks.getCampaignStageTelemetry.mockResolvedValue(
      data({
        stages: STAGE_ORDER.map((name) =>
          stage({
            stage: name,
            status: "NO_RUN",
            cause: "NOT_REACHED",
            recordId: null,
            sourceStatus: null,
            startedAt: null,
            finishedAt: null,
            durationMs: null,
            records: 0,
          }),
        ),
        coverage: "UNKNOWN",
        coverageReasons: ["NO_DURABLE_RUN"],
      }),
    );
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    expect(await screen.findByText("No stage telemetry yet")).toBeDefined();
    expect(screen.getByText("NO_DURABLE_RUN")).toBeDefined();
  });

  it("rejects an unknown schema version instead of rendering it", async () => {
    mocks.getCampaignStageTelemetry.mockResolvedValue({
      ...data(),
      schemaVersion: 2,
    });
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    expect(
      await screen.findByText(/invalid stage telemetry payload/i),
    ).toBeDefined();
  });

  it("rejects stages outside the canonical order", async () => {
    const swapped = stageSet();
    [swapped[0], swapped[1]] = [swapped[1], swapped[0]];
    mocks.getCampaignStageTelemetry.mockResolvedValue(
      data({ stages: swapped }),
    );
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    expect(
      await screen.findByText(/invalid stage telemetry payload/i),
    ).toBeDefined();
  });

  it("keeps the last data stale when a refresh returns an invalid payload", async () => {
    mocks.getCampaignStageTelemetry
      .mockResolvedValueOnce(data())
      .mockResolvedValueOnce(
        data({ coverageReasons: ["NO_DURABLE_RUN", "NO_DURABLE_RUN"] }),
      );
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    expect(await screen.findByText("Ledger #42")).toBeDefined();
    await userEvent.click(
      screen.getByRole("button", { name: "Refresh telemetry" }),
    );
    expect(
      await screen.findByText("Showing the last loaded telemetry."),
    ).toBeDefined();
    expect(screen.getByText(/invalid stage telemetry payload/i)).toBeDefined();
    expect(screen.getByText("Ledger #42")).toBeDefined();
  });

  it("rejects usage counters that exceed the call count", async () => {
    const invalid = stageSet().map((row) =>
      row.stage === "PLAN"
        ? {
            ...row,
            usage: {
              ...row.usage,
              calls: 1,
              measuredCalls: 1,
              unknownCalls: 2,
            },
          }
        : row,
    );
    mocks.getCampaignStageTelemetry.mockResolvedValue(
      data({ stages: invalid }),
    );
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    expect(
      await screen.findByText(/invalid stage telemetry payload/i),
    ).toBeDefined();
  });

  it("rejects a recovery hold with a non-RFC3339 start", async () => {
    mocks.getCampaignStageTelemetry.mockResolvedValue(
      data({
        recovery: {
          ...data().recovery,
          openHolds: 1,
          holds: [
            {
              workItemId: "unit-1",
              state: "OPEN",
              cause: "WAITING_FOR_OPERATOR",
              startedAt: "not-a-timestamp",
            },
          ],
        },
      }),
    );
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    expect(
      await screen.findByText(/invalid stage telemetry payload/i),
    ).toBeDefined();
  });

  it("rejects a u64 counter above the JavaScript safe integer range", async () => {
    const unsafe = stageSet().map((row) =>
      row.stage === "PLAN"
        ? {
            ...row,
            usage: { ...row.usage, costMicros: Number.MAX_SAFE_INTEGER + 1 },
          }
        : row,
    );
    mocks.getCampaignStageTelemetry.mockResolvedValue(data({ stages: unsafe }));
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    expect(
      await screen.findByText(/invalid stage telemetry payload/i),
    ).toBeDefined();
  });

  it("rejects duplicate stages at the boundary", async () => {
    const duplicated = stageSet();
    duplicated[1] = { ...duplicated[0] };
    mocks.getCampaignStageTelemetry.mockResolvedValue(
      data({ stages: duplicated }),
    );
    render(<StageTelemetryPanel campaignId="campaign-1" pollMs={60_000} />);
    expect(
      await screen.findByText(/invalid stage telemetry payload/i),
    ).toBeDefined();
  });
});
