import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n";
import { PortableConfigPanel } from "./PortableConfigPanel";

const mocks = vi.hoisted(() => ({
  exportPortableConfig: vi.fn(),
  validatePortableConfig: vi.fn(),
  importPortableConfig: vi.fn(),
}));

vi.mock("../../coreApi", () => ({
  coreApi: mocks,
  CoreApiError: class CoreApiError extends Error {
    readonly status: number;
    readonly code: string | null;
    readonly reason: string | null;
    readonly body: unknown;
    constructor(status: number, message: string, body?: { code?: string }) {
      super(message);
      this.name = "CoreApiError";
      this.status = status;
      this.code = body?.code ?? null;
      this.reason = this.code;
      this.body = body ?? null;
    }
  },
}));

function jsonFile(text: string, name = "factory.local.json"): File {
  const file = new File([text], name, { type: "application/json" });
  Object.defineProperty(file, "text", { value: async () => text });
  return file;
}

function renderPanel(onImported = vi.fn()) {
  render(
    <I18nProvider initialLocale="en">
      <PortableConfigPanel onImported={onImported} />
    </I18nProvider>,
  );
  return onImported;
}

describe("PortableConfigPanel", () => {
  beforeEach(() => {
    mocks.exportPortableConfig.mockReset();
    mocks.validatePortableConfig.mockReset();
    mocks.importPortableConfig.mockReset();
    vi.stubGlobal("URL", {
      ...URL,
      createObjectURL: vi.fn(() => "blob:portable"),
      revokeObjectURL: vi.fn(),
    });
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("downloads an export without rendering secrets and reports counts", async () => {
    const secret = "super-secret-provider-key";
    mocks.exportPortableConfig.mockResolvedValue({
      schemaVersion: 1,
      providers: [{ id: "opencode", apiKey: secret }],
      executionProfiles: [{ name: "Balanced" }],
      projects: [{ id: "p1" }, { id: "p2" }],
    });
    renderPanel();

    await userEvent.click(
      screen.getByRole("button", { name: "Download portable configuration" }),
    );
    expect(
      await screen.findByText(
        /1 provider\(s\), 1 profile\(s\), 2 project\(s\)/,
      ),
    ).toBeDefined();
    expect(screen.queryByText(new RegExp(secret))).toBeNull();
    expect(
      screen.getByText(
        /The exported file contains clear secrets \(provider, GitHub and MCP credentials\)/,
      ),
    ).toBeDefined();
  });

  it("validates a file, refuses import without confirmation, then imports atomically", async () => {
    const raw = '{"schemaVersion":1,"providers":[]}';
    mocks.validatePortableConfig.mockResolvedValue({
      valid: true,
      schemaVersion: 1,
      summary: {
        providers: 1,
        executionProfiles: 2,
        projects: 3,
      },
    });
    mocks.importPortableConfig.mockResolvedValue({
      imported: true,
      importId: "imp-1",
      contentSha256: "a".repeat(64),
      summary: { providers: 1, executionProfiles: 2, projects: 3 },
    });
    const onImported = renderPanel();

    const input = screen.getByLabelText("Portable configuration JSON file");
    await userEvent.upload(input, jsonFile(raw));
    expect(
      await screen.findByText(/Selected file: factory.local.json/),
    ).toBeDefined();

    await userEvent.click(
      screen.getByRole("button", { name: "Validate configuration" }),
    );
    expect(
      await screen.findByText(
        /Configuration is valid: 1 provider\(s\), 2 profile\(s\), 3 project\(s\)/,
      ),
    ).toBeDefined();
    expect(mocks.validatePortableConfig).toHaveBeenCalledWith(raw);

    await userEvent.click(
      screen.getByRole("button", { name: "Import configuration" }),
    );
    expect(
      screen.getByText(
        "Confirm that import replaces the current configuration before importing.",
      ),
    ).toBeDefined();
    expect(mocks.importPortableConfig).not.toHaveBeenCalled();

    await userEvent.click(
      screen.getByRole("checkbox", {
        name: /I understand import atomically replaces/,
      }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Import configuration" }),
    );
    await waitFor(() =>
      expect(mocks.importPortableConfig).toHaveBeenCalledWith(raw),
    );
    expect(
      await screen.findByText(/Configuration imported \(import imp-1/),
    ).toBeDefined();
    expect(onImported).toHaveBeenCalled();
  });

  it("explains invalid configuration errors with the typed code and recovery hint", async () => {
    const { CoreApiError } = await import("../../coreApi");
    mocks.validatePortableConfig.mockRejectedValue(
      new CoreApiError(400, "CONFIG_UNKNOWN_FIELD: unknown field roles", {
        code: "CONFIG_UNKNOWN_FIELD",
      }),
    );
    renderPanel();

    await userEvent.upload(
      screen.getByLabelText("Portable configuration JSON file"),
      jsonFile('{"schemaVersion":1,"agents":{"roles":[]}}'),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Validate configuration" }),
    );
    expect(
      await screen.findByText(/CONFIG_UNKNOWN_FIELD: unknown field roles/),
    ).toBeDefined();
    expect(
      screen.getByText(/Remove unknown or retired fields before retrying/),
    ).toBeDefined();
    expect(screen.getByText("CONFIG_UNKNOWN_FIELD")).toBeDefined();
  });

  it("reports an import conflict with actionable guidance", async () => {
    const { CoreApiError } = await import("../../coreApi");
    mocks.importPortableConfig.mockRejectedValue(
      new CoreApiError(
        409,
        "active Campaign, Run or Worker lease exists; finish or cancel work before importing configuration",
        { code: "CONFIG_IMPORT_CONFLICT" },
      ),
    );
    renderPanel();

    await userEvent.upload(
      screen.getByLabelText("Portable configuration JSON file"),
      jsonFile('{"schemaVersion":1}'),
    );
    await userEvent.click(
      screen.getByRole("checkbox", {
        name: /I understand import atomically replaces/,
      }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Import configuration" }),
    );
    expect(
      await screen.findByText(/active Campaign, Run or Worker lease exists/),
    ).toBeDefined();
    expect(
      screen.getByText(
        /Finish, cancel or remove active Campaign\/Run\/Worker work before importing/,
      ),
    ).toBeDefined();
  });
});
