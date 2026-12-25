import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FactorySettings } from "../../coreApi";
import { I18nProvider } from "../../i18n";
import { RuntimePolicyEditor } from "./RuntimePolicyEditor";

const mocks = vi.hoisted(() => ({
  getRuntimeSettings: vi.fn(),
  updateRuntimeSettings: vi.fn(),
}));

vi.mock("../../coreApi", () => ({
  coreApi: mocks,
  CoreApiError: class CoreApiError extends Error {
    readonly status = 500;
    readonly code = null;
    readonly reason = null;
    readonly body = null;
  },
}));

const settings: FactorySettings = {
  officePort: 8893,
  storage: {
    eventPageSize: 200,
    projectTreePageSize: 500,
    projectRefPageSize: 200,
    traceEventLimit: 200,
    stageTelemetryLimit: 500,
    maxPayloadBytes: 1_048_576,
    retentionDays: null,
  },
  progress: {
    enabled: true,
    identicalFailureThreshold: 3,
    noDeltaThreshold: 4,
    action: "DIAGNOSE",
    autonomy: {
      enabled: false,
      repairPointBudgets: [0, 0, 0, 0],
      repairCycleBudgets: [0, 0, 0, 0],
    },
  },
  environmentBuilder: {
    defaultPlatform: "x86_64-linux",
    platforms: ["x86_64-linux"],
  },
  updatedAt: "2026-12-24T12:00:00Z",
};

function renderEditor() {
  render(
    <I18nProvider initialLocale="en">
      <RuntimePolicyEditor />
    </I18nProvider>,
  );
}

describe("RuntimePolicyEditor", () => {
  beforeEach(() => {
    mocks.getRuntimeSettings.mockReset();
    mocks.updateRuntimeSettings.mockReset();
  });

  it("loads effective settings and saves a validated partial update including autonomy", async () => {
    mocks.getRuntimeSettings.mockResolvedValue(settings);
    mocks.updateRuntimeSettings.mockResolvedValue({
      ...settings,
      storage: { ...settings.storage, eventPageSize: 250, retentionDays: 30 },
    });
    renderEditor();

    const eventPageSize = await screen.findByLabelText("Event page size");
    await userEvent.clear(eventPageSize);
    await userEvent.type(eventPageSize, "250");
    await userEvent.type(screen.getByLabelText("Retention days"), "30");
    await userEvent.selectOptions(
      screen.getByLabelText("Action on no progress"),
      "ESCALATE",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Save runtime settings" }),
    );

    await waitFor(() =>
      expect(mocks.updateRuntimeSettings).toHaveBeenCalledTimes(1),
    );
    const payload = mocks.updateRuntimeSettings.mock.calls[0][0];
    expect(payload.storage).toMatchObject({
      eventPageSize: 250,
      retentionDays: 30,
    });
    expect(payload.progress).toMatchObject({
      enabled: true,
      identicalFailureThreshold: 3,
      noDeltaThreshold: 4,
      action: "ESCALATE",
      autonomy: settings.progress.autonomy,
    });
    expect(payload.environmentBuilder).toEqual({
      defaultPlatform: "x86_64-linux",
      platforms: ["x86_64-linux"],
    });
    expect(await screen.findByText("Runtime settings saved.")).toBeDefined();
  });

  it("rejects non-numeric edits before calling Core and surfaces Core validation errors", async () => {
    mocks.getRuntimeSettings.mockResolvedValue(settings);
    renderEditor();

    const eventPageSize = await screen.findByLabelText("Event page size");
    await userEvent.clear(eventPageSize);
    await userEvent.type(eventPageSize, "abc");
    await userEvent.click(
      screen.getByRole("button", { name: "Save runtime settings" }),
    );
    expect(
      screen.getByText(
        "Enter whole numbers within the Core bounds before saving.",
      ),
    ).toBeDefined();
    expect(mocks.updateRuntimeSettings).not.toHaveBeenCalled();

    await userEvent.clear(eventPageSize);
    await userEvent.type(eventPageSize, "999999");
    mocks.updateRuntimeSettings.mockRejectedValue(
      new Error(
        "invalid request: storage.eventPageSize must be between 1 and 5000",
      ),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Save runtime settings" }),
    );
    expect(
      await screen.findByText(
        "invalid request: storage.eventPageSize must be between 1 and 5000",
      ),
    ).toBeDefined();
  });

  it("shows a retry action when runtime settings cannot be loaded", async () => {
    mocks.getRuntimeSettings
      .mockRejectedValueOnce(new Error("runtime offline"))
      .mockResolvedValueOnce(settings);
    renderEditor();

    expect(await screen.findByText("runtime offline")).toBeDefined();
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByLabelText("Event page size")).toBeDefined();
  });
});
