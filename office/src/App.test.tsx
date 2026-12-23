import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";
import { I18nProvider } from "./i18n";
import { ThemeProvider } from "./theme";

const mocks = vi.hoisted(() => ({
  health: vi.fn(),
  listProjects: vi.fn(),
  listExecutionProfiles: vi.fn(),
  listIntakeRequests: vi.fn(),
  getOverview: vi.fn(),
  getIntakeRequest: vi.fn(),
}));

vi.mock("./coreApi", () => ({
  coreApi: mocks,
  newIdempotencyKey: () => "idem-test",
}));

function renderApp(path = "/") {
  return render(
    <I18nProvider initialLocale="en">
      <ThemeProvider>
        <MemoryRouter initialEntries={[path]}>
          <App />
        </MemoryRouter>
      </ThemeProvider>
    </I18nProvider>,
  );
}

describe("App access", () => {
  beforeEach(() => {
    localStorage.clear();
    mocks.health
      .mockReset()
      .mockResolvedValue({ healthy: true, version: "test" });
    mocks.listProjects.mockReset().mockResolvedValue([]);
    mocks.listExecutionProfiles.mockReset().mockResolvedValue({
      profiles: [],
      supportedRoutes: [],
    });
    mocks.listIntakeRequests.mockReset().mockResolvedValue([]);
    mocks.getOverview.mockReset().mockResolvedValue(null);
    mocks.getIntakeRequest.mockReset();
  });

  it("opens directly on Home without an enrollment or login gate", async () => {
    renderApp("/");
    expect(await screen.findByText("Register a Project first")).toBeDefined();
    expect(screen.queryByText("Set up this Factory")).toBeNull();
    expect(screen.queryByText("Recover local access")).toBeNull();
    expect(screen.queryByLabelText("One-time owner confirmation")).toBeNull();
    expect(
      screen.queryByRole("button", { name: "Enroll this device" }),
    ).toBeNull();
  });

  it("redirects the removed pairing route to Home", async () => {
    renderApp("/pair?challengeId=old");
    expect(await screen.findByText("Register a Project first")).toBeDefined();
  });
});
