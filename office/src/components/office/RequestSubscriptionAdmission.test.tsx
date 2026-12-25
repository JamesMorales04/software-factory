import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ProviderExtraUsageView } from "../../coreApi";
import { I18nProvider } from "../../i18n";
import { RequestSubscriptionAdmission } from "./RequestSubscriptionAdmission";

const mocks = vi.hoisted(() => ({
  getProviderExtraUsage: vi.fn(),
  declareProviderExtraUsage: vi.fn(),
  createIntakeSubscriptionAdmission: vi.fn(),
}));

vi.mock("../../coreApi", () => ({
  coreApi: mocks,
  newIdempotencyKey: vi.fn(() => "idem-admission"),
  CoreApiError: class CoreApiError extends Error {
    readonly status: number;
    readonly code: string | null = null;
    readonly reason: string | null = null;
    readonly body: unknown = null;
    constructor(status: number, message: string) {
      super(message);
      this.name = "CoreApiError";
      this.status = status;
    }
  },
}));

const inactive: ProviderExtraUsageView = {
  provider: "opencode-go",
  baseUrl: "https://opencode.ai/inference/go/openai/v1",
  credentialBound: true,
  active: false,
  declaration: null,
};

const active: ProviderExtraUsageView = {
  ...inactive,
  active: true,
  declaration: {
    declarationId: "decl-7",
    declaredAt: "2026-12-24T12:00:00Z",
    declaredBy: "local-owner",
    statement: "Owner confirms Extra Usage is OFF for this exact endpoint.",
    revokedAt: null,
  },
};

function renderAdmission(onRecorded = vi.fn()) {
  render(
    <I18nProvider initialLocale="en">
      <RequestSubscriptionAdmission
        requestId="request-1"
        provider="opencode-go"
        onRecorded={onRecorded}
      />
    </I18nProvider>,
  );
  return onRecorded;
}

describe("RequestSubscriptionAdmission", () => {
  beforeEach(() => {
    mocks.getProviderExtraUsage.mockReset();
    mocks.declareProviderExtraUsage.mockReset();
    mocks.createIntakeSubscriptionAdmission.mockReset();
    mocks.createIntakeSubscriptionAdmission.mockResolvedValue({
      admissionId: "adm-1",
      state: "ACTIVE",
    });
  });

  it("declares Extra Usage once and records the bounded admission with valid timestamps", async () => {
    mocks.getProviderExtraUsage.mockResolvedValue(inactive);
    mocks.declareProviderExtraUsage.mockResolvedValue(active);
    const onRecorded = renderAdmission();

    expect(
      await screen.findByText(
        /No active Extra Usage declaration exists for opencode-go/,
      ),
    ).toBeDefined();
    const submit = screen.getByRole("button", {
      name: "Confirm and resume request",
    });
    await userEvent.click(submit);
    expect(
      screen.getByText("Confirm the Owner statement before continuing."),
    ).toBeDefined();
    expect(mocks.declareProviderExtraUsage).not.toHaveBeenCalled();

    await userEvent.click(
      screen.getByRole("checkbox", {
        name: /I confirm Extra Usage is OFF for this provider account/,
      }),
    );
    await userEvent.click(submit);
    await waitFor(() =>
      expect(mocks.declareProviderExtraUsage).toHaveBeenCalledWith(
        "opencode-go",
        expect.objectContaining({
          extra_usage_disabled: true,
          idempotency_key: "idem-admission",
        }),
      ),
    );
    await waitFor(() =>
      expect(mocks.createIntakeSubscriptionAdmission).toHaveBeenCalled(),
    );
    const [requestId, payload] =
      mocks.createIntakeSubscriptionAdmission.mock.calls[0];
    expect(requestId).toBe("request-1");
    expect(payload).toMatchObject({
      extra_usage_disabled: true,
      test_profile_id: "opencode-go-subscription",
      idempotency_key: "idem-admission",
    });
    expect(payload.valid_until_ms - payload.confirmed_at_ms).toBeGreaterThan(
      60_000,
    );
    expect(payload.confirmed_at_ms).toBeLessThanOrEqual(Date.now());
    expect(payload.statement.length).toBeGreaterThanOrEqual(20);
    expect(
      await screen.findByText(
        "Subscription admission recorded. The request resumes automatically.",
      ),
    ).toBeDefined();
    expect(onRecorded).toHaveBeenCalled();
  });

  it("reuses an active durable declaration without declaring again", async () => {
    mocks.getProviderExtraUsage.mockResolvedValue(active);
    renderAdmission();

    expect(
      await screen.findByText(/Active Owner declaration decl-7/),
    ).toBeDefined();
    await userEvent.click(
      screen.getByRole("checkbox", {
        name: /I confirm a bounded subscription admission/,
      }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Confirm and resume request" }),
    );
    await waitFor(() =>
      expect(mocks.createIntakeSubscriptionAdmission).toHaveBeenCalled(),
    );
    expect(mocks.declareProviderExtraUsage).not.toHaveBeenCalled();
  });

  it("falls back to a plain request admission for a non Owner-controlled subscription provider", async () => {
    const { CoreApiError } = await import("../../coreApi");
    mocks.getProviderExtraUsage.mockRejectedValue(
      new CoreApiError(404, "record not found"),
    );
    renderAdmission();

    expect(
      await screen.findByText(/needs this bounded request admission/),
    ).toBeDefined();
    await userEvent.click(
      screen.getByRole("checkbox", {
        name: /I confirm a bounded subscription admission/,
      }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Confirm and resume request" }),
    );
    await waitFor(() =>
      expect(mocks.createIntakeSubscriptionAdmission).toHaveBeenCalled(),
    );
    expect(mocks.declareProviderExtraUsage).not.toHaveBeenCalled();
  });

  it("shows a recoverable declaration check error instead of offering an unguarded admission", async () => {
    const { CoreApiError } = await import("../../coreApi");
    mocks.getProviderExtraUsage.mockRejectedValue(
      new CoreApiError(500, "declaration service unavailable"),
    );
    renderAdmission();

    expect(
      await screen.findByText("declaration service unavailable"),
    ).toBeDefined();
    expect(
      screen.getByRole("button", { name: "Retry declaration check" }),
    ).toBeDefined();
    expect(
      screen.queryByRole("button", { name: "Confirm and resume request" }),
    ).toBeNull();
  });
});
