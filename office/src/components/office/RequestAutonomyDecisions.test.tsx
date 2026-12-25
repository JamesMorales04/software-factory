import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AutonomyExceptionRecord } from "../../coreApi";
import { I18nProvider } from "../../i18n";
import { RequestAutonomyDecisions } from "./RequestAutonomyDecisions";

const mocks = vi.hoisted(() => ({
  decideAutonomyException: vi.fn(),
}));

vi.mock("../../coreApi", () => ({
  coreApi: mocks,
  CoreApiError: class CoreApiError extends Error {
    readonly status = 409;
    readonly code: string | null = null;
    readonly reason: string | null = null;
    readonly body: unknown = null;
  },
}));

const exception: AutonomyExceptionRecord = {
  id: "exc-1",
  projectId: "project-1",
  requestId: "request-1",
  effect: "open_pr",
  kind: "EXTERNAL_EFFECT",
  status: "PENDING",
  riskClass: "R0",
  external: true,
  parameters: {},
  draftDigest: "b".repeat(64),
  rationale: "External effect requires an exact Owner exception.",
  createdBy: "core:planning",
  forbiddenEffect: false,
  expiresAt: null,
  expired: false,
  estimatedCostMicros: null,
  budgetUsedMicros: null,
  decidedBy: null,
  decidedAt: null,
  decisionReason: null,
  createdAt: "2026-12-24T12:00:00Z",
};

function renderPanel(exceptions = [exception], onChanged = vi.fn()) {
  render(
    <I18nProvider initialLocale="en">
      <RequestAutonomyDecisions exceptions={exceptions} onChanged={onChanged} />
    </I18nProvider>,
  );
  return onChanged;
}

describe("RequestAutonomyDecisions", () => {
  beforeEach(() => {
    mocks.decideAutonomyException.mockReset();
  });

  it("renders nothing when no request exception is pending", () => {
    const { container } = render(
      <I18nProvider initialLocale="en">
        <RequestAutonomyDecisions exceptions={[]} />
      </I18nProvider>,
    );
    expect(container.firstChild).toBeNull();
  });

  it("requires a reason and records the exact digest-bound Owner decision in place", async () => {
    mocks.decideAutonomyException.mockResolvedValue({
      exception: { ...exception, status: "APPROVED" },
    });
    const onChanged = renderPanel();

    const approve = screen.getByRole("button", {
      name: "Approve exact exception",
    });
    await userEvent.click(approve);
    expect(screen.getByText("Enter a decision reason.")).toBeDefined();
    expect(mocks.decideAutonomyException).not.toHaveBeenCalled();

    await userEvent.type(
      screen.getByLabelText("Decision reason"),
      "Owner reviewed the exact draft digest for this request.",
    );
    await userEvent.click(approve);
    await waitFor(() =>
      expect(mocks.decideAutonomyException).toHaveBeenCalledWith("exc-1", {
        expectedDigest: "b".repeat(64),
        decision: "APPROVE",
        reason: "Owner reviewed the exact draft digest for this request.",
      }),
    );
    expect(
      await screen.findByText(
        "Exception approved. Core will re-evaluate the exact flow.",
      ),
    ).toBeDefined();
    expect(onChanged).toHaveBeenCalled();
  });
});
