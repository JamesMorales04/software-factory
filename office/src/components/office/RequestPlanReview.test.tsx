import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { PlanReviewRecord } from "../../coreApi";
import { I18nProvider } from "../../i18n";
import { RequestPlanReview } from "./RequestPlanReview";

const mocks = vi.hoisted(() => ({
  reviewAgenticPlan: vi.fn(),
  recordedPlanReview: vi.fn(() => null),
}));

vi.mock("../../coreApi", () => ({
  coreApi: mocks,
  recordedPlanReview: mocks.recordedPlanReview,
  CoreApiError: class CoreApiError extends Error {
    readonly status = 409;
    readonly code: string | null = null;
    readonly reason: string | null = null;
    readonly body: unknown = null;
  },
}));

const review: PlanReviewRecord = {
  id: "review-1",
  requestId: "request-1",
  planRevision: 2,
  planSha256: "a".repeat(64),
  status: "PENDING",
  principalId: "core:planning",
  rationale: "The plan requires an authenticated owner decision.",
  points: 0,
  reviewedAt: "2026-12-24T12:00:00Z",
};

function renderReview(onChanged = vi.fn()) {
  render(
    <I18nProvider initialLocale="en">
      <RequestPlanReview
        requestId="request-1"
        review={review}
        materialsReady
        revisitable={false}
        onChanged={onChanged}
      />
    </I18nProvider>,
  );
  return onChanged;
}

describe("RequestPlanReview", () => {
  beforeEach(() => {
    mocks.reviewAgenticPlan.mockReset();
    mocks.recordedPlanReview.mockReset().mockReturnValue(null);
  });

  it("requires a rationale and records the exact revision decision in place", async () => {
    mocks.reviewAgenticPlan.mockResolvedValue({
      reviewRecorded: true,
      review: { ...review, status: "OWNER_APPROVED" },
      environmentBlocked: false,
    });
    const onChanged = renderReview();

    await userEvent.click(screen.getByRole("button", { name: "Approve plan" }));
    expect(
      screen.getByText("Enter a rationale before reviewing the plan."),
    ).toBeDefined();
    expect(mocks.reviewAgenticPlan).not.toHaveBeenCalled();

    await userEvent.type(
      screen.getByLabelText("Review rationale"),
      "Changes stay inside src and checks are reproducible.",
    );
    await userEvent.click(screen.getByRole("button", { name: "Approve plan" }));
    await waitFor(() =>
      expect(mocks.reviewAgenticPlan).toHaveBeenCalledWith("request-1", {
        planRevision: 2,
        planSha256: "a".repeat(64),
        decision: "APPROVE",
        rationale: "Changes stay inside src and checks are reproducible.",
      }),
    );
    expect(
      await screen.findByText("The plan review was recorded."),
    ).toBeDefined();
    expect(onChanged).toHaveBeenCalled();
  });

  it("records a durable decision even when Core reports the environment is blocked", async () => {
    mocks.reviewAgenticPlan.mockResolvedValue({
      reviewRecorded: true,
      review: { ...review, status: "OWNER_APPROVED" },
      environmentBlocked: true,
    });
    const onChanged = renderReview();
    await userEvent.type(
      screen.getByLabelText("Review rationale"),
      "Proceed with the exact frozen plan.",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Request changes" }),
    );
    await waitFor(() =>
      expect(mocks.reviewAgenticPlan).toHaveBeenCalledWith(
        "request-1",
        expect.objectContaining({ decision: "CHANGES_REQUESTED" }),
      ),
    );
    expect(
      await screen.findByText(/The owner decision was recorded/),
    ).toBeDefined();
    expect(onChanged).toHaveBeenCalled();
  });
});
