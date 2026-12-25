import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ProviderExtraUsageView } from "../../coreApi";
import { I18nProvider } from "../../i18n";
import { ProviderExtraUsagePanel } from "./ProviderExtraUsagePanel";

const mocks = vi.hoisted(() => ({
  getProviderExtraUsage: vi.fn(),
  declareProviderExtraUsage: vi.fn(),
  revokeProviderExtraUsage: vi.fn(),
}));

vi.mock("../../coreApi", () => ({
  coreApi: mocks,
  newIdempotencyKey: () => "idem-extra-usage",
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
  provider: "opencode-go",
  baseUrl: "https://opencode.ai/inference/go/openai/v1",
  credentialBound: true,
  active: true,
  declaration: {
    declarationId: "decl-1",
    declaredAt: "2026-12-24T12:00:00Z",
    declaredBy: "local-owner",
    statement: "Owner confirms Extra Usage is OFF for this exact endpoint.",
    revokedAt: null,
  },
};

function renderPanel(onChanged = vi.fn()) {
  render(
    <I18nProvider initialLocale="en">
      <ProviderExtraUsagePanel
        provider="opencode-go"
        providerName="OpenCode Go"
        onChanged={onChanged}
      />
    </I18nProvider>,
  );
  return onChanged;
}

describe("ProviderExtraUsagePanel", () => {
  beforeEach(() => {
    mocks.getProviderExtraUsage.mockReset();
    mocks.declareProviderExtraUsage.mockReset();
    mocks.revokeProviderExtraUsage.mockReset();
  });

  it("renders nothing when Core reports the provider is not Owner-controlled", async () => {
    const { CoreApiError } = await import("../../coreApi");
    mocks.getProviderExtraUsage.mockRejectedValue(
      new CoreApiError(404, "unknown provider"),
    );
    const { container } = render(
      <I18nProvider initialLocale="en">
        <ProviderExtraUsagePanel provider="codex" />
      </I18nProvider>,
    );
    await waitFor(() =>
      expect(mocks.getProviderExtraUsage).toHaveBeenCalledWith("codex"),
    );
    expect(container.firstChild).toBeNull();
  });

  it("requires the Owner confirmation before saving and persists the statement", async () => {
    mocks.getProviderExtraUsage.mockResolvedValue(inactive);
    mocks.declareProviderExtraUsage.mockResolvedValue(active);
    const onChanged = renderPanel();

    const checkbox = await screen.findByRole("checkbox", {
      name: /I confirm Extra Usage is OFF/i,
    });
    await userEvent.click(
      screen.getByRole("button", { name: "Save Owner declaration" }),
    );
    expect(
      screen.getByText("Confirm Extra Usage is OFF before saving."),
    ).toBeDefined();
    expect(mocks.declareProviderExtraUsage).not.toHaveBeenCalled();

    await userEvent.click(checkbox);
    await userEvent.click(
      screen.getByRole("button", { name: "Save Owner declaration" }),
    );
    await waitFor(() =>
      expect(mocks.declareProviderExtraUsage).toHaveBeenCalledWith(
        "opencode-go",
        expect.objectContaining({
          extra_usage_disabled: true,
          idempotency_key: "idem-extra-usage",
        }),
      ),
    );
    const statement = mocks.declareProviderExtraUsage.mock.calls[0][1]
      .statement as string;
    expect(statement.length).toBeGreaterThanOrEqual(20);
    expect(
      await screen.findByText("Owner Extra Usage declaration saved."),
    ).toBeDefined();
    expect(onChanged).toHaveBeenCalled();
  });

  it("shows the active declaration and revokes it only after confirmation", async () => {
    mocks.getProviderExtraUsage.mockResolvedValue(active);
    mocks.revokeProviderExtraUsage.mockResolvedValue({
      ...active,
      active: false,
      declaration: {
        declarationId: "decl-1",
        declaredAt: "2026-12-24T12:00:00Z",
        declaredBy: "local-owner",
        statement: "Owner confirms Extra Usage is OFF for this exact endpoint.",
        revokedAt: "2026-12-24T13:00:00Z",
      },
    });
    renderPanel();

    expect(await screen.findByText("decl-1")).toBeDefined();
    expect(
      screen.getByText(
        "Owner confirms Extra Usage is OFF for this exact endpoint.",
      ),
    ).toBeDefined();
    expect(mocks.revokeProviderExtraUsage).not.toHaveBeenCalled();

    await userEvent.click(
      screen.getByRole("button", { name: "Revoke declaration" }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Confirm revocation" }),
    );
    await waitFor(() =>
      expect(mocks.revokeProviderExtraUsage).toHaveBeenCalledWith(
        "opencode-go",
      ),
    );
    expect(
      await screen.findByText("Owner Extra Usage declaration revoked."),
    ).toBeDefined();
  });
});
