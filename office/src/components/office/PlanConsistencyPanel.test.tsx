import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { PlanConsistencyReview } from "../../coreApi";
import { I18nProvider } from "../../i18n";
import { PlanConsistencyPanel } from "./PlanConsistencyPanel";

function review(
  overrides: Partial<PlanConsistencyReview> = {},
): PlanConsistencyReview {
  return {
    schemaVersion: 1,
    id: "review-1",
    requestId: "request-1",
    planRevision: 1,
    planSha256: "a".repeat(64),
    objectiveSha256: "b".repeat(64),
    summaryDigest: "c".repeat(64),
    status: "COMPLETED",
    verdict: "CONSISTENT",
    findings: [],
    blockingCount: 0,
    summary: "Objective, PlanSummary and PLAN are consistent.",
    role: "planner",
    routeRevision: 2,
    provider: "fixture",
    model: "planner-model",
    modelRequestSha256: "d".repeat(64),
    modelCallId: "call-1",
    inputDigest: "e".repeat(64),
    createdAt: "2026-12-23T00:00:00Z",
    digest: "f".repeat(64),
    ...overrides,
  };
}

function renderPanel(
  value: PlanConsistencyReview | null,
  props: Partial<Parameters<typeof PlanConsistencyPanel>[0]> = {},
) {
  return render(
    <I18nProvider>
      <PlanConsistencyPanel
        review={value}
        current={true}
        requiresOwner={false}
        busy={false}
        error={null}
        canRun={true}
        offline={false}
        onRun={vi.fn()}
        {...props}
      />
    </I18nProvider>,
  );
}

describe("PlanConsistencyPanel", () => {
  it("renders an explicit empty state and invokes the real Core action", async () => {
    const onRun = vi.fn();
    renderPanel(null, { onRun });
    expect(
      screen.getByText("No Planner consistency review has been recorded yet."),
    ).toBeDefined();
    screen
      .getByRole("button", { name: "Run Planner consistency review" })
      .click();
    expect(onRun).toHaveBeenCalledTimes(1);
  });

  it("shows blocking findings, digest, role route and owner requirement", () => {
    renderPanel(
      review({
        verdict: "CHANGES_REQUIRED",
        blockingCount: 1,
        findings: [
          {
            id: "F-1",
            severity: "BLOCKING",
            category: "SUMMARY_MISMATCH",
            message: "The PlanSummary omits the required negative check.",
            evidenceRefs: ["plan-summary:verification"],
          },
        ],
      }),
      { requiresOwner: true },
    );
    expect(screen.getByText("Changes required")).toBeDefined();
    expect(
      screen.getByText("Blocking findings").parentElement?.textContent,
    ).toContain("1");
    expect(screen.getByText("fixture/planner-model")).toBeDefined();
    expect(screen.getByText("f".repeat(64))).toBeDefined();
    expect(
      screen.getByText("The PlanSummary omits the required negative check."),
    ).toBeDefined();
    expect(screen.getByText(/explicit Owner plan decision/)).toBeDefined();
  });

  it("labels NOT_TESTED honestly and never as an approval", () => {
    renderPanel(
      review({
        status: "NOT_TESTED",
        verdict: null,
        summary: "Planner route is not executable.",
      }),
    );
    expect(screen.getByText("Not tested")).toBeDefined();
    expect(
      screen.getByText(/No model call was made and this is not an approval/),
    ).toBeDefined();
    expect(screen.queryByText("Consistent")).toBeNull();
  });

  it("shows stale and failed review states and disables run while offline", () => {
    renderPanel(
      review({
        status: "OUTPUT_INVALID",
        verdict: null,
        summary: "Malformed output was rejected.",
      }),
      { current: false, offline: true },
    );
    expect(screen.getByText("Output invalid")).toBeDefined();
    expect(screen.getByText(/does not bind the current plan/)).toBeDefined();
    expect(
      screen.getByText(/did not complete with valid structured output/),
    ).toBeDefined();
    expect(
      screen
        .getByRole("button", { name: "Run Planner consistency review" })
        .hasAttribute("disabled"),
    ).toBe(true);
  });
});
