import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../i18n";
import { AccessStatus } from "./AccessStatus";

const mocks = vi.hoisted(() => ({
  getAccessStatus: vi.fn(),
}));

vi.mock("../coreApi", () => ({
  coreApi: mocks,
  CoreApiError: class CoreApiError extends Error {},
}));

const status = {
  local: { status: "LOOPBACK" },
  tailscale: {
    enabled: true,
    status: "CONFIGURED",
    httpsEndpoint: "https://factory.example.ts.net",
    error: null,
  },
};

function renderStatus() {
  return render(
    <I18nProvider initialLocale="en">
      <AccessStatus />
    </I18nProvider>,
  );
}

describe("AccessStatus", () => {
  beforeEach(() => {
    mocks.getAccessStatus.mockReset().mockResolvedValue(status);
  });

  it("shows direct local access and non-auth Tailscale status", async () => {
    renderStatus();
    expect(await screen.findByText("Local access")).toBeDefined();
    expect(screen.getByText("LOOPBACK")).toBeDefined();
    expect(
      screen.getByText(
        /No Factory enrollment, sign-in, cookies or device sessions/,
      ),
    ).toBeDefined();
    expect(screen.getByText("CONFIGURED")).toBeDefined();
    expect(
      screen
        .getByRole("link", { name: "https://factory.example.ts.net" })
        .getAttribute("href"),
    ).toBe("https://factory.example.ts.net");
    expect(screen.queryByText(/Pair device/i)).toBeNull();
    expect(screen.queryByText(/Revoke all devices/i)).toBeNull();
    expect(
      screen.queryByRole("button", { name: /Approve|Sign out|Unlock/ }),
    ).toBeNull();
  });

  it("shows an offline error with retry", async () => {
    mocks.getAccessStatus.mockRejectedValueOnce(new Error("offline"));
    renderStatus();
    expect(await screen.findByRole("button", { name: "Retry" })).toBeDefined();
    mocks.getAccessStatus.mockResolvedValueOnce(status);
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(screen.getByText("Local access")).toBeDefined());
  });
});
