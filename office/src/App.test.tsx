import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";
import { I18nProvider } from "./i18n";

const mocks = vi.hoisted(() => ({
  setupStatus: vi.fn(),
  getAuthSession: vi.fn(),
  bootstrapOwner: vi.fn(),
  logoutCurrentDevice: vi.fn(),
  onUnauthorized: vi.fn(),
  listener: null as null | ((error: unknown) => void),
}));

vi.mock("./coreApi", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./coreApi")>();
  return {
    ...actual,
    setupStatus: mocks.setupStatus,
    getAuthSession: mocks.getAuthSession,
    bootstrapOwner: mocks.bootstrapOwner,
    logoutCurrentDevice: mocks.logoutCurrentDevice,
    onUnauthorized: (listener: (error: unknown) => void) => {
      mocks.listener = listener;
      mocks.onUnauthorized(listener);
      return () => {
        mocks.listener = null;
      };
    },
  };
});

vi.mock("./components/AppShell", async () => {
  const { useI18n } = await import("./i18n");
  return {
    AppShell: ({ children }: { children: React.ReactNode }) => {
      const { setLocale } = useI18n();
      return (
        <div>
          <button type="button" onClick={() => setLocale("es")}>
            switch language
          </button>
          <main data-testid="app-shell">{children}</main>
        </div>
      );
    },
  };
});

vi.mock("./views/Home", async () => {
  const { useI18n } = await import("./i18n");
  return {
    Home: () => {
      const { t } = useI18n();
      return <h1>{t("home.title")}</h1>;
    },
  };
});

function renderApp() {
  return render(
    <I18nProvider initialLocale="en">
      <MemoryRouter initialEntries={["/"]}>
        <App />
      </MemoryRouter>
    </I18nProvider>,
  );
}

describe("App bootstrap and central unauthorized handling", () => {
  beforeEach(() => {
    localStorage.clear();
    document.documentElement.lang = "en";
    mocks.setupStatus.mockReset().mockResolvedValue({
      required: false,
      version: "test",
    });
    mocks.getAuthSession.mockReset().mockResolvedValue({
      authenticated: true,
      device: { id: "device-1", name: "Workstation" },
    });
    mocks.bootstrapOwner.mockReset();
    mocks.logoutCurrentDevice.mockReset().mockResolvedValue(undefined);
    mocks.onUnauthorized.mockReset();
    mocks.listener = null;
  });

  it("does not rerun bootstrap when the interface language changes", async () => {
    const user = userEvent.setup();
    renderApp();
    expect(await screen.findByRole("heading", { name: "Home" })).toBeDefined();
    expect(mocks.setupStatus).toHaveBeenCalledTimes(1);
    expect(mocks.getAuthSession).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole("button", { name: "switch language" }));
    await waitFor(() =>
      expect(screen.getByRole("heading", { name: "Inicio" })).toBeDefined(),
    );
    expect(mocks.setupStatus).toHaveBeenCalledTimes(1);
    expect(mocks.getAuthSession).toHaveBeenCalledTimes(1);
  });

  it("keeps a local retry on the initial bootstrap failure screen", async () => {
    const user = userEvent.setup();
    mocks.setupStatus
      .mockRejectedValueOnce(new Error("offline"))
      .mockResolvedValueOnce({ required: false, version: "test" });
    mocks.getAuthSession
      .mockResolvedValueOnce({
        authenticated: false,
        bootstrapAvailable: false,
      })
      .mockResolvedValueOnce({
        authenticated: true,
        device: { id: "device-1", name: "Workstation" },
      });
    renderApp();
    expect(
      await screen.findByText("Factory Core is unavailable."),
    ).toBeDefined();
    await user.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByRole("heading", { name: "Home" })).toBeDefined();
    expect(mocks.setupStatus).toHaveBeenCalledTimes(2);
    expect(mocks.getAuthSession).toHaveBeenCalledTimes(2);
  });

  it("returns to the auth gate when Core reports an expired session", async () => {
    renderApp();
    await screen.findByRole("heading", { name: "Home" });
    mocks.getAuthSession.mockResolvedValueOnce({
      authenticated: false,
      bootstrapAvailable: true,
    });
    await act(async () => {
      mocks.listener?.(new Error("401"));
    });
    expect(
      await screen.findByRole("heading", { name: "Recover local access" }),
    ).toBeDefined();
    expect(mocks.setupStatus).toHaveBeenCalledTimes(2);
    expect(mocks.getAuthSession).toHaveBeenCalledTimes(2);
  });
});
