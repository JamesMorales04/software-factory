import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";
import type { AutonomyExceptionRecord } from "../../coreApi";
import { I18nProvider } from "../../i18n";
import {
  PendingAutonomyExceptions,
  RequestAutonomyExceptions,
} from "./AutonomyExceptions";

const pending: AutonomyExceptionRecord = {
  id: "exception-1",
  projectId: "project-1",
  requestId: "lead-1",
  kind: "RESERVED_ACTION",
  status: "PENDING",
  effect: "merge_protected_branch",
  parameters: { candidateId: "candidate-1" },
  external: true,
  riskClass: "R0",
  estimatedCostMicros: null,
  budgetUsedMicros: null,
  draftDigest: "a".repeat(64),
  rationale: "Reserved merge requires an exact owner decision.",
  createdBy: "core:autonomy-gate",
  createdAt: "2026-12-23T00:00:00Z",
  decidedBy: null,
  decidedAt: null,
  decisionReason: null,
  expiresAt: null,
  expired: false,
  forbiddenEffect: false,
};

describe("AutonomyExceptions components", () => {
  it("renders empty and loading states for the decision list", () => {
    const props = {
      exceptions: [],
      loading: false,
      error: null,
      busyId: null,
      notices: {},
      reasons: {},
      reasonErrors: {},
      onReasonChange: vi.fn(),
      onDecide: vi.fn(),
      onRetry: vi.fn(),
    };
    const { rerender } = render(<PendingAutonomyExceptions {...props} />);
    expect(
      screen.getByText("No pending autonomy exceptions need a decision."),
    ).toBeDefined();
    rerender(<PendingAutonomyExceptions {...props} loading />);
    expect(screen.getByText("Loading autonomy exceptions…")).toBeDefined();
  });

  it("submits the exact loaded digest and surfaces validation and errors", () => {
    const onDecide = vi.fn();
    render(
      <PendingAutonomyExceptions
        exceptions={[pending]}
        loading={false}
        error="The autonomy exception decision could not be recorded."
        busyId={null}
        notices={{}}
        reasons={{}}
        reasonErrors={{ "exception-1": "Enter a decision reason." }}
        onReasonChange={vi.fn()}
        onDecide={onDecide}
        onRetry={vi.fn()}
      />,
    );
    expect(screen.getByText("Enter a decision reason.")).toBeDefined();
    expect(screen.getByText("candidateId=candidate-1")).toBeDefined();
    expect(
      screen.getByText(/Approval binds draft digest aaaaaaaaaaaaaaaa/),
    ).toBeDefined();
    screen.getByRole("button", { name: "Approve exact exception" }).click();
    expect(onDecide).toHaveBeenCalledWith(pending, "APPROVE");
  });

  it("renders request-bound exception history with a real inbox link", () => {
    render(
      <MemoryRouter>
        <I18nProvider>
          <RequestAutonomyExceptions exceptions={[pending]} />
        </I18nProvider>
      </MemoryRouter>,
    );
    expect(
      screen.getByTestId("request-autonomy-exception-exception-1"),
    ).toBeDefined();
    expect(
      screen.getByText(/Reserved merge requires an exact owner decision/),
    ).toBeDefined();
    expect(
      screen
        .getByRole("link", { name: "Review in Decision Inbox" })
        .getAttribute("href"),
    ).toBe("/inbox");
  });

  it("renders Spanish copy for exception decisions", () => {
    render(
      <I18nProvider initialLocale="es">
        <PendingAutonomyExceptions
          exceptions={[pending]}
          loading={false}
          error={null}
          busyId={null}
          notices={{}}
          reasons={{}}
          reasonErrors={{}}
          onReasonChange={vi.fn()}
          onDecide={vi.fn()}
          onRetry={vi.fn()}
        />
      </I18nProvider>,
    );
    expect(screen.getByText("Excepciones de autonomía")).toBeDefined();
    expect(
      screen.getByRole("button", { name: "Aprobar excepción exacta" }),
    ).toBeDefined();
  });
});
