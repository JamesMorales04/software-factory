import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type {
  CampaignStageTelemetry,
  StageTelemetry as StageTelemetryRow,
  StageUsage,
} from "../../generated/stageTelemetry";
import { I18nProvider } from "../../i18n";
import { StageTelemetry } from "./StageTelemetry";

function usage(overrides: Partial<StageUsage> = {}): StageUsage {
  return {
    attribution: "COMPLETE",
    coverage: "KNOWN",
    calls: 2,
    measuredCalls: 2,
    unknownCalls: 0,
    pendingCalls: 0,
    releasedCalls: 0,
    inputTokens: 1200,
    outputTokens: 300,
    costMicros: 1500,
    truncated: false,
    ...overrides,
  };
}

function stage(overrides: Partial<StageTelemetryRow> = {}): StageTelemetryRow {
  return {
    stage: "ATTEMPT",
    status: "RUNNING",
    cause: "WAITING_FOR_MODEL",
    recordId: "attempt-1",
    sourceStatus: "ACTIVE",
    runId: "run-1",
    attemptId: "attempt-1",
    candidateId: null,
    startedAt: "2026-11-24T10:00:00Z",
    finishedAt: null,
    durationMs: null,
    timingBasis: "RECORD",
    wait: "MODEL",
    waitingSince: "2026-11-24T10:00:05Z",
    cleanup: "PENDING",
    records: 1,
    retries: 0,
    expectedRecords: null,
    usage: usage(),
    inconsistent: false,
    truncated: false,
    accepted: false,
    ...overrides,
  };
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
    stages: [stage()],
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

describe("StageTelemetry", () => {
  it("renders loading without inventing coverage", () => {
    render(<StageTelemetry state={{ status: "loading" }} />);
    expect(
      screen.getByRole("heading", { name: "Stage telemetry" }),
    ).toBeDefined();
    expect(screen.getByText("Loading stage telemetry…")).toBeDefined();
    expect(screen.queryByText(/Coverage:/)).toBeNull();
  });

  it("offers a real retry for an error state", async () => {
    const onRefresh = vi.fn();
    render(
      <StageTelemetry
        state={{ status: "error", message: "Core unavailable" }}
        onRefresh={onRefresh}
      />,
    );
    expect(screen.getByText("Core unavailable")).toBeDefined();
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(onRefresh).toHaveBeenCalledOnce();
  });

  it("explains an empty projection while preserving recovery and truncation", () => {
    render(
      <StageTelemetry
        state={{
          status: "empty",
          data: data({
            coverage: "UNKNOWN",
            coverageReasons: ["NO_DURABLE_RUN"],
            stages: [stage({ status: "NO_RUN", cause: "NOT_REACHED" })],
            recovery: {
              openHolds: 0,
              holds: [],
              stagnantCheckpoints: 2,
              diagnoseDecisions: 1,
              replanDecisions: 0,
              escalateDecisions: 0,
              awaitingAuthorization: 0,
              awaitingReconciliation: 0,
              latestCheckpointAt: null,
              truncated: true,
            },
          }),
        }}
      />,
    );
    expect(screen.getByText("No stage telemetry yet")).toBeDefined();
    expect(screen.getByText(/Telemetry coverage: Unknown/)).toBeDefined();
    expect(screen.getByText("NO_DURABLE_RUN")).toBeDefined();
    expect(screen.getByText("Recovery and waits")).toBeDefined();
    expect(screen.getByText("Stagnant checkpoints")).toBeDefined();
    expect(
      screen.getByText(
        "Recovery records were truncated; counts are lower bounds.",
      ),
    ).toBeDefined();
  });

  it("renders a recorded stage, timing, cause and measured usage", () => {
    render(
      <StageTelemetry
        state={{
          status: "ready",
          data: data({
            stages: [
              stage({
                stage: "PLAN",
                status: "SUCCEEDED",
                cause: "NONE",
                startedAt: "2026-11-24T10:00:00Z",
                finishedAt: "2026-11-24T10:02:00Z",
                durationMs: 120_000,
                wait: "NONE",
                waitingSince: null,
                cleanup: "NOT_APPLICABLE",
                records: 3,
              }),
            ],
          }),
        }}
      />,
    );
    expect(screen.getAllByText("PLAN").length).toBeGreaterThan(0);
    expect(screen.getByText("Succeeded")).toBeDefined();
    expect(screen.getByText("2 min")).toBeDefined();
    expect(screen.getByText("Ledger #42")).toBeDefined();
    expect(screen.getAllByText("2").length).toBeGreaterThan(0);
    expect(screen.getAllByText("1,500µ").length).toBeGreaterThan(0);
    expect(screen.queryByText("Recorded wait")).toBeNull();
  });

  it("shows unknown timing and waitingSince without inventing a wait duration", () => {
    render(
      <StageTelemetry
        state={{
          status: "ready",
          data: data({
            stages: [
              stage({
                startedAt: null,
                finishedAt: null,
                durationMs: null,
                waitingSince: null,
              }),
            ],
          }),
        }}
      />,
    );
    expect(screen.getAllByText("Unknown")).toHaveLength(3);
    expect(screen.queryByText("0 ms")).toBeNull();
    expect(screen.getByText("Recorded wait")).toBeDefined();
    expect(screen.queryByText("5 s")).toBeNull();
  });

  it("renders partial usage as measured subtotals without a fake total", () => {
    render(
      <StageTelemetry
        state={{
          status: "ready",
          data: data({
            coverage: "PARTIAL",
            coverageReasons: ["USAGE_UNMEASURED"],
            stages: [
              stage({
                usage: usage({
                  calls: 3,
                  measuredCalls: 2,
                  unknownCalls: 1,
                  coverage: "PARTIAL",
                }),
              }),
            ],
          }),
        }}
      />,
    );
    expect(screen.getAllByText("Partial").length).toBeGreaterThan(0);
    expect(
      screen.getByText(
        "Unknown or partially measured calls are not counted as zero.",
      ),
    ).toBeDefined();
    expect(
      screen.getByText(
        "Token and cost columns are measured subtotals, never complete totals.",
      ),
    ).toBeDefined();
  });

  it("warns when zero calls have unknown or partial coverage", () => {
    render(
      <StageTelemetry
        state={{
          status: "ready",
          data: data({
            coverage: "UNKNOWN",
            coverageReasons: ["USAGE_UNMEASURED"],
            stages: [
              stage({
                usage: usage({
                  attribution: "INCOMPLETE",
                  coverage: "UNKNOWN",
                  calls: 0,
                  measuredCalls: 0,
                  inputTokens: 0,
                  outputTokens: 0,
                  costMicros: 0,
                }),
              }),
            ],
          }),
        }}
      />,
    );
    expect(
      screen.getAllByText(
        "No calls were observed, but the source did not confirm zero. This is unknown, not an observed zero.",
      ).length,
    ).toBeGreaterThan(0);
  });

  it("hides refresh and retry for an unavailable route", () => {
    render(
      <StageTelemetry
        state={{ status: "unavailable", message: "Route missing" }}
        onRefresh={vi.fn()}
      />,
    );
    expect(screen.getByText("Stage telemetry is unavailable")).toBeDefined();
    expect(screen.getByText("Route missing")).toBeDefined();
    expect(
      screen.queryByRole("button", { name: "Refresh telemetry" }),
    ).toBeNull();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  });

  it("uses truncation-specific text when coverage is complete", () => {
    render(
      <StageTelemetry
        state={{
          status: "ready",
          data: data({ coverage: "COMPLETE", truncated: true }),
        }}
      />,
    );
    expect(screen.getByText("Telemetry read was truncated")).toBeDefined();
    expect(screen.queryByText("Telemetry coverage is incomplete")).toBeNull();
  });

  it("shows recovery counters even when there are no open holds", () => {
    render(
      <StageTelemetry
        state={{
          status: "ready",
          data: data({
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
          }),
        }}
      />,
    );
    expect(screen.getByText("Recovery and waits")).toBeDefined();
    expect(screen.getByText("Stagnant checkpoints")).toBeDefined();
  });

  it("keeps aria-labelledby ids unique across two panels", () => {
    const { container } = render(
      <>
        <StageTelemetry state={{ status: "ready", data: data() }} />
        <StageTelemetry state={{ status: "ready", data: data() }} />
      </>,
    );
    const ids = Array.from(
      container.querySelectorAll("section[aria-labelledby]"),
    ).map((section) => section.getAttribute("aria-labelledby"));
    expect(new Set(ids).size).toBe(ids.length);
    for (const id of ids) {
      expect(id).not.toBeNull();
      expect(document.getElementById(id ?? "")).not.toBeNull();
    }
  });

  it("renders incomplete zero calls as unknown, not not-applicable", () => {
    render(
      <StageTelemetry
        state={{
          status: "ready",
          data: data({
            stages: [
              stage({
                usage: usage({
                  attribution: "INCOMPLETE",
                  coverage: "UNKNOWN",
                  calls: 0,
                  measuredCalls: 0,
                  inputTokens: 0,
                  outputTokens: 0,
                  costMicros: 0,
                }),
              }),
            ],
          }),
        }}
      />,
    );
    expect(screen.getAllByText("Unknown").length).toBeGreaterThan(0);
    expect(screen.queryByText("Not applicable")).toBeNull();
  });

  it("keeps a complete zero-call source as observed zero, not not-applicable", () => {
    const { container } = render(
      <StageTelemetry
        state={{
          status: "ready",
          data: data({
            stages: [
              stage({
                usage: usage({
                  calls: 0,
                  measuredCalls: 0,
                  inputTokens: 0,
                  outputTokens: 0,
                  costMicros: 0,
                }),
              }),
            ],
          }),
        }}
      />,
    );
    expect(screen.queryByText("Not applicable")).toBeNull();
    expect(container.textContent).toContain("0");
  });

  it("exposes MISSING_SPEC as a source status with a typed cause", () => {
    render(
      <StageTelemetry
        state={{
          status: "ready",
          data: data({
            stages: [
              stage({
                stage: "ENVIRONMENT",
                status: "BLOCKED",
                cause: "ENVIRONMENT_PLAN_REQUIRED",
                sourceStatus: "MISSING_SPEC",
                wait: "OPERATOR",
                waitingSince: "2026-11-24T10:05:00Z",
              }),
            ],
          }),
        }}
      />,
    );
    expect(screen.getByText("MISSING_SPEC")).toBeDefined();
    expect(screen.getByText("ENVIRONMENT_PLAN_REQUIRED")).toBeDefined();
    expect(screen.getByText("Source status")).toBeDefined();
  });

  it("distinguishes an inconsistent UNKNOWN record without repairing it", () => {
    render(
      <StageTelemetry
        state={{
          status: "ready",
          data: data({
            coverage: "PARTIAL",
            coverageReasons: ["INCONSISTENT_RECORD"],
            stages: [
              stage({
                status: "UNKNOWN",
                cause: "INCONSISTENT_RECORD",
                inconsistent: true,
              }),
            ],
          }),
        }}
      />,
    );
    expect(screen.getAllByText("Unknown").length).toBeGreaterThan(0);
    expect(screen.getByText("Inconsistent record")).toBeDefined();
    expect(screen.getAllByText("INCONSISTENT_RECORD").length).toBeGreaterThan(
      0,
    );
  });

  it("keeps the last data visible when stale and names the ledger sequence", () => {
    render(
      <StageTelemetry
        state={{
          status: "stale",
          data: data(),
          message: "Network unavailable",
        }}
      />,
    );
    expect(
      screen.getByText("Showing the last loaded telemetry."),
    ).toBeDefined();
    expect(screen.getByText("Network unavailable")).toBeDefined();
    expect(screen.getByText(/Last loaded ledger sequence: #42/)).toBeDefined();
    expect(screen.getAllByText("ATTEMPT").length).toBeGreaterThan(0);
  });

  it("renders recovery counters and open holds without free-form reasons", () => {
    render(
      <StageTelemetry
        state={{
          status: "ready",
          data: data({
            recovery: {
              openHolds: 1,
              holds: [
                {
                  workItemId: "unit-1",
                  state: "OPEN",
                  cause: "WAITING_FOR_OPERATOR",
                  startedAt: "2026-11-24T10:00:00Z",
                },
              ],
              stagnantCheckpoints: 2,
              diagnoseDecisions: 1,
              replanDecisions: 0,
              escalateDecisions: 0,
              awaitingAuthorization: 1,
              awaitingReconciliation: 0,
              latestCheckpointAt: "2026-11-24T10:00:00Z",
              truncated: false,
            },
          }),
        }}
      />,
    );
    expect(screen.getByText("Recovery and waits")).toBeDefined();
    expect(screen.getByText("unit-1")).toBeDefined();
    expect(screen.getByText("WAITING_FOR_OPERATOR")).toBeDefined();
  });

  it("localizes the title and coverage in Spanish", () => {
    render(
      <I18nProvider initialLocale="es">
        <StageTelemetry
          state={{
            status: "ready",
            data: data({ coverage: "UNKNOWN" }),
          }}
        />
      </I18nProvider>,
    );
    expect(
      screen.getByRole("heading", { name: "Telemetría de etapas" }),
    ).toBeDefined();
    expect(
      screen.getByText(/Cobertura de telemetría: Desconocida/),
    ).toBeDefined();
  });
});
