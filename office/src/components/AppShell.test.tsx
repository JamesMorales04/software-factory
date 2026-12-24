import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, useLocation } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider, LOCALE_STORAGE_KEY } from "../i18n";
import { ThemeProvider } from "../theme";
import { AppShell } from "./AppShell";

vi.mock("../coreApi", () => ({
  coreApi: {
    health: vi.fn().mockResolvedValue({ healthy: true, version: "test" }),
    listProjects: vi.fn().mockResolvedValue([
      {
        id: "project-1",
        repository: "acme/widgets",
        base_commit: "a".repeat(40),
        created_at: "2026-11-06T00:00:00Z",
      },
    ]),
    listExecutionProfiles: vi.fn().mockResolvedValue({
      profiles: [
        {
          id: "profile-1",
          name: "Balanced",
          executable: true,
          globalDefault: true,
          projectDefaults: [],
          revision: 1,
          revisionId: "revision-1",
          contentHash: "b".repeat(64),
          operations: {
            modelRequestTimeoutSecs: 300,
            toolCallTimeoutSecs: 600,
            maxRequestBytes: 2097152,
            maxResponseBytes: 2097152,
            maxGenerationTokens: 8192,
            maxInFlightOperations: 4,
          },
          progress: {
            diagnoseAfterStagnantCheckpoints: 2,
            escalateAfterUnsuccessfulReplans: 1,
            observationTimeoutSecs: 300,
          },
          autoStart: { enabled: false, riskClasses: [] },
          reviewPolicy: {
            minimumMode: "COMBINED",
            requiredSpecializations: [],
          },
          warnings: [],
        },
      ],
    }),
  },
}));

function LocationProbe() {
  const location = useLocation();
  return (
    <span data-testid="location">
      {location.pathname}
      {location.search}
    </span>
  );
}

function renderShell(pathname = "/projects", search = "") {
  return render(
    <I18nProvider initialLocale="en">
      <ThemeProvider>
        <MemoryRouter initialEntries={[`${pathname}${search}`]}>
          <AppShell>
            <LocationProbe />
          </AppShell>
        </MemoryRouter>
      </ThemeProvider>
    </I18nProvider>,
  );
}

describe("AppShell", () => {
  beforeEach(() => {
    localStorage.clear();
    document.documentElement.dataset.theme = "system";
    document.documentElement.dataset.density = "comfortable";
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("keeps grouped navigation named, skip-link safe and main focusable", async () => {
    renderShell();
    const projects = screen.getByRole("link", { name: "Projects" });
    expect(projects.getAttribute("aria-label")).toBe("Projects");
    await userEvent.click(
      screen.getByRole("button", { name: "Skip to main content" }),
    );
    expect(document.activeElement?.id).toBe("main");
    expect(screen.getByTestId("location").textContent).toBe("/projects");
  });

  it("marks only the current route active", () => {
    renderShell("/inbox");
    expect(
      screen
        .getByRole("link", { name: "Decisions" })
        .getAttribute("aria-current"),
    ).toBe("page");
    expect(
      screen
        .getByRole("link", { name: "New request" })
        .getAttribute("aria-current"),
    ).toBeNull();
    expect(
      screen
        .getByRole("link", { name: "Campaigns" })
        .getAttribute("aria-current"),
    ).toBeNull();
  });

  it("preserves every existing deep link in primary and advanced areas", () => {
    renderShell("/projects");
    const destinations: Array<[string, string]> = [
      ["New request", "/"],
      ["Requests", "/requests"],
      ["Projects", "/projects"],
      ["Campaigns", "/campaigns"],
      ["Decisions", "/inbox"],
      ["Tool grants", "/tool-grants"],
      ["Agent Office", "/agents"],
      ["Settings", "/settings"],
      ["Activity & telemetry", "/runtime"],
    ];
    for (const [name, href] of destinations) {
      expect(screen.getByRole("link", { name }).getAttribute("href")).toBe(
        href,
      );
    }
  });

  it("labels request workspaces, access routes and their owning section", () => {
    renderShell("/requests/request-1");
    expect(screen.getByText("Request")).toBeDefined();
    expect(
      screen
        .getByRole("link", { name: "Requests" })
        .getAttribute("aria-current"),
    ).toBe("page");
  });

  it("distinguishes Settings from the query-backed Access status route", () => {
    renderShell("/settings", "?tab=access");
    expect(document.querySelector(".topbar-title")?.textContent).toBe(
      "Access status",
    );
    expect(
      screen
        .getByRole("link", { name: "Settings" })
        .getAttribute("aria-current"),
    ).toBe("page");
  });

  it("shows local access without session or lock controls", () => {
    renderShell();
    expect(screen.getByText("Local access")).toBeDefined();
    expect(screen.queryByRole("button", { name: "Lock Office" })).toBeNull();
  });

  it("can collapse and expand the desktop sidebar without losing names", async () => {
    renderShell();
    await userEvent.click(
      screen.getByRole("button", { name: "Collapse navigation" }),
    );
    expect(
      screen.getByRole("button", { name: "Expand navigation" }),
    ).toBeDefined();
    expect(
      screen.getByRole("link", { name: "Projects" }).getAttribute("aria-label"),
    ).toBe("Projects");
    await userEvent.click(
      screen.getByRole("button", { name: "Expand navigation" }),
    );
    expect(
      screen.getByRole("button", { name: "Collapse navigation" }),
    ).toBeDefined();
  });

  it("recovers a collapsed shell from the visible topbar toggle", async () => {
    renderShell();
    const toggle = screen.getByRole("button", { name: "Toggle navigation" });
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    await userEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(
      screen.getByRole("link", { name: "Projects" }).getAttribute("aria-label"),
    ).toBe("Projects");
    await userEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
  });

  it("opens and closes the mobile drawer with correct state and focus", async () => {
    vi.stubGlobal("matchMedia", (query: string) => ({
      matches: true,
      media: query,
      onchange: null,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
      addListener: () => undefined,
      removeListener: () => undefined,
      dispatchEvent: () => false,
    }));
    renderShell();
    const toggle = screen.getByRole("button", { name: "Toggle navigation" });
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole("link", { name: "New request" }),
      ),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Close navigation" }),
    );
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    await waitFor(() => expect(document.activeElement).toBe(toggle));
  });

  it("keeps every destination reachable in the narrow drawer", async () => {
    vi.stubGlobal("matchMedia", (query: string) => ({
      matches: true,
      media: query,
      onchange: null,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
      addListener: () => undefined,
      removeListener: () => undefined,
      dispatchEvent: () => false,
    }));
    renderShell("/settings");
    await userEvent.click(
      screen.getByRole("button", { name: "Toggle navigation" }),
    );
    for (const name of [
      "New request",
      "Requests",
      "Projects",
      "Campaigns",
      "Decisions",
      "Agent Office",
      "Settings",
      "Activity & telemetry",
    ]) {
      expect(screen.getByRole("link", { name })).toBeDefined();
    }
    const preferences = screen.getByRole("group", {
      name: "Display preferences",
    });
    expect(
      within(preferences).getByRole("button", { name: /switch theme/ }),
    ).toBeDefined();
    expect(
      within(preferences).getByRole("button", { name: /switch density/ }),
    ).toBeDefined();
    await userEvent.click(
      screen.getByRole("button", { name: "Close navigation drawer" }),
    );
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole("button", { name: "Toggle navigation" }),
      ),
    );
  });

  it("closes an open mobile drawer when the viewport becomes desktop", async () => {
    let mobile = true;
    const listeners = new Set<() => void>();
    vi.stubGlobal("matchMedia", (query: string) => ({
      get matches() {
        return mobile;
      },
      media: query,
      onchange: null,
      addEventListener: (_event: string, listener: () => void) => {
        listeners.add(listener);
      },
      removeEventListener: (_event: string, listener: () => void) => {
        listeners.delete(listener);
      },
      addListener: (listener: () => void) => listeners.add(listener),
      removeListener: (listener: () => void) => listeners.delete(listener),
      dispatchEvent: () => false,
    }));
    renderShell();
    await userEvent.click(
      screen.getByRole("button", { name: "Toggle navigation" }),
    );
    expect(document.querySelector(".app-shell--mobile-open")).not.toBeNull();
    mobile = false;
    act(() => {
      for (const listener of listeners) listener();
    });
    await waitFor(() =>
      expect(document.querySelector(".app-shell--mobile-open")).toBeNull(),
    );
    expect(document.querySelector(".workspace")?.hasAttribute("inert")).toBe(
      false,
    );
  });

  it("switches language from the global header without losing route context", async () => {
    const user = userEvent.setup();
    renderShell("/campaigns", "?status=BLOCKED_AUTHORIZATION");
    const select = screen.getByLabelText("Display language");

    await user.selectOptions(select, "es");

    expect(await screen.findByRole("link", { name: "Campañas" })).toBeDefined();
    const trigger = screen.getByRole("button", {
      name: "Buscar K: abrir la navegación por comandos",
    });
    expect(trigger.textContent).toContain("Buscar K");
    expect(document.querySelector(".topbar-title")?.textContent).toBe(
      "Campañas",
    );
    expect(screen.getByTestId("location").textContent).toBe(
      "/campaigns?status=BLOCKED_AUTHORIZATION",
    );
    await waitFor(() => expect(document.documentElement.lang).toBe("es"));
    expect(localStorage.getItem(LOCALE_STORAGE_KEY)).toBe("es");
    expect(screen.getByRole("link", { name: "Nueva solicitud" })).toBeDefined();
  });

  it("gives the command trigger an accessible name that includes its visible label and shortcut", async () => {
    renderShell("/");
    // WCAG label-content-name-mismatch: the visible text renders as
    // "Search\nK" (innerText), so the accessible name must contain the
    // contiguous sequence "Search K", not only the two words separately.
    const trigger = screen.getByRole("button", {
      name: "Search K: open command navigation",
    });
    expect(trigger.getAttribute("aria-label")).toContain("Search K");
    // WCAG label-content-name-mismatch: axe reads the visible DOM text, so the
    // contiguous "Search K" sequence must exist in textContent/innerText too,
    // not only in the accessible name.
    expect(trigger.textContent).toContain("Search K");
    trigger.focus();
    expect(document.activeElement).toBe(trigger);

    await userEvent.keyboard("{Enter}");
    expect(
      await screen.findByRole("dialog", { name: "Command navigation" }),
    ).toBeDefined();
  });

  it("opens command navigation with the keyboard and selects a page", async () => {
    renderShell("/");
    await userEvent.keyboard("{Control>}k{/Control}");
    const search = screen.getByPlaceholderText("Search implemented pages…");
    await userEvent.type(search, "projects");
    await userEvent.keyboard("{Enter}");
    expect(screen.getByTestId("location").textContent).toBe("/projects");
  });
});
