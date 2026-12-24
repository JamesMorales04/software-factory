import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { CoreApiError, type ExecutionProfile } from "../coreApi";
import { I18nProvider } from "../i18n";
import { ExecutionProfiles } from "./ExecutionProfiles";

const mocks = vi.hoisted(() => ({
  listExecutionProfiles: vi.fn(),
  getExecutionProfile: vi.fn(),
  createExecutionProfile: vi.fn(),
  updateExecutionProfile: vi.fn(),
  setExecutionProfileDefault: vi.fn(),
  clearExecutionProfileDefault: vi.fn(),
  getProjectExecutionProfile: vi.fn(),
  listProjects: vi.fn(),
}));

vi.mock("../coreApi", () => {
  class MockCoreApiError extends Error {
    readonly status: number;

    constructor(status: number, message: string) {
      super(message);
      this.name = "CoreApiError";
      this.status = status;
    }
  }
  return { coreApi: mocks, CoreApiError: MockCoreApiError };
});

const contentHash = "a".repeat(64);

const balanced: ExecutionProfile = {
  id: "profile-balanced",
  name: "Balanced",
  description: "Policy-only execution profile",
  category: "BALANCED",
  schemaVersion: 3,
  revision: 3,
  revisionId: "revision-3",
  contentHash,
  globalDefault: true,
  projectDefaults: ["project-1"],
  operations: {
    modelRequestTimeoutSecs: 300,
    toolCallTimeoutSecs: 600,
    maxRequestBytes: 2097152,
    maxResponseBytes: 2097152,
    maxGenerationTokens: 8192,
    maxInFlightOperations: 4,
  },
  progress: {
    enabled: true,
    identicalFailureThreshold: 3,
    noDeltaThreshold: 2,
    action: "DIAGNOSE",
  },
  autoStart: { enabled: false, riskClasses: [] },
  reviewPolicy: {
    minimumMode: "INDEPENDENT",
    requiredSpecializations: ["functional", "security"],
  },
  executable: true,
  warnings: [],
  createdAt: "2026-10-27T10:00:00Z",
  updatedAt: "2026-10-27T11:00:00Z",
};

const conservative: ExecutionProfile = {
  ...balanced,
  id: "profile-conservative",
  name: "Conservative",
  revision: 1,
  revisionId: "revision-1",
  contentHash: "b".repeat(64),
  globalDefault: false,
  projectDefaults: [],
};

const draft: ExecutionProfile = {
  ...balanced,
  id: "profile-draft",
  name: "Unconfigured draft",
  revision: 1,
  revisionId: "revision-draft",
  globalDefault: false,
  projectDefaults: [],
  executable: false,
  warnings: ["Core reports a warning for this profile"],
};

const project = {
  id: "project-1",
  repository: "/repo",
  base_commit: "b".repeat(40),
  created_at: "2026-10-27T10:00:00Z",
};

function mockList(profiles: ExecutionProfile[]) {
  mocks.listExecutionProfiles.mockResolvedValue({ profiles });
}

describe("ExecutionProfiles", () => {
  beforeEach(() => {
    mocks.listExecutionProfiles.mockReset();
    mocks.getExecutionProfile.mockReset().mockResolvedValue(balanced);
    mocks.createExecutionProfile
      .mockReset()
      .mockImplementation(
        (input: { name: string; category: ExecutionProfile["category"] }) =>
          Promise.resolve({
            ...balanced,
            id: "profile-new",
            name: input.name,
            category: input.category,
            revision: 1,
            revisionId: "revision-new",
            globalDefault: false,
            projectDefaults: [],
          }),
      );
    mocks.updateExecutionProfile.mockReset().mockResolvedValue({
      ...balanced,
      name: "Renamed",
      revision: 4,
      revisionId: "revision-4",
    });
    mocks.setExecutionProfileDefault.mockReset().mockResolvedValue({
      profileId: balanced.id,
      scope: "global",
      projectId: null,
      revisionId: "revision-3",
      revision: 3,
    });
    mocks.clearExecutionProfileDefault.mockReset().mockResolvedValue(undefined);
    mocks.getProjectExecutionProfile.mockReset().mockResolvedValue({
      projectId: "project-1",
      profileId: "profile-balanced",
      revisionId: "revision-3",
      revision: 3,
      contentHash,
      source: "GLOBAL_DEFAULT",
    });
    mocks.listProjects.mockReset().mockResolvedValue([project]);
    mockList([balanced, conservative]);
  });

  it("shows exact revision, content hash, executability, review policy and defaults", async () => {
    render(<ExecutionProfiles />);
    await screen.findByRole("heading", {
      name: "Execution profiles (2)",
    });
    expect(screen.getByText(contentHash)).toBeDefined();
    expect(screen.getByText("revision-3")).toBeDefined();
    expect(screen.getAllByText("EXECUTABLE").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("GLOBAL DEFAULT")).toBeDefined();
    expect(screen.getByText("PROJECT /repo")).toBeDefined();
    expect(
      screen.getAllByText(
        "Independent · 2 specialization(s): functional, security",
      ).length,
    ).toBeGreaterThanOrEqual(1);
    expect(screen.queryByText("Lead")).toBeNull();
    expect(screen.queryByText(["Semantic", "Reviewer"].join(" "))).toBeNull();
    expect(screen.queryByText("Campaign budgets")).toBeNull();
    await userEvent.click(screen.getAllByRole("button", { name: "Edit" })[0]);
    await waitFor(() =>
      expect(screen.getByText(/Effective for \/repo/)).toBeDefined(),
    );
  });

  it("creates a policy-only profile with reviewPolicy and no route fields", async () => {
    mockList([]);
    render(<ExecutionProfiles />);
    await screen.findByRole("heading", {
      name: "Execution profiles (0)",
    });
    await userEvent.click(screen.getByRole("button", { name: "New profile" }));
    const name = screen.getByLabelText("Name");
    await userEvent.clear(name);
    await userEvent.type(name, "Budget tight");
    await userEvent.selectOptions(screen.getByLabelText("Category"), "BUDGET");
    await userEvent.selectOptions(
      screen.getByLabelText("Minimum reviewer mode"),
      "INDEPENDENT",
    );
    await userEvent.click(screen.getByLabelText("Security"));
    expect(screen.queryByLabelText(/Max attempts/)).toBeNull();
    expect(screen.queryByLabelText(/Max sessions/)).toBeNull();
    expect(screen.queryByLabelText(/Max turns/)).toBeNull();
    expect(screen.queryByLabelText(/Campaign deadline/)).toBeNull();
    expect(screen.queryByText("Role matrix")).toBeNull();
    await userEvent.click(
      screen.getByRole("button", { name: "Create profile" }),
    );
    await waitFor(() =>
      expect(mocks.createExecutionProfile).toHaveBeenCalledWith(
        expect.objectContaining({
          name: "Budget tight",
          description: "Policy-only execution profile",
          category: "BUDGET",
          auto_start: { enabled: false, risk_classes: [] },
          review_policy: {
            minimumMode: "INDEPENDENT",
            requiredSpecializations: ["security"],
          },
          operations: expect.objectContaining({
            modelRequestTimeoutSecs: 300,
            toolCallTimeoutSecs: 600,
            maxGenerationTokens: 8192,
          }),
          progress: expect.objectContaining({
            enabled: true,
            identicalFailureThreshold: 3,
            noDeltaThreshold: 4,
            action: "DIAGNOSE",
          }),
        }),
      ),
    );
    const payload = mocks.createExecutionProfile.mock.calls[0]?.[0];
    expect(payload).not.toHaveProperty("roles");
    expect(payload).not.toHaveProperty("legacyV1");
    expect(payload).not.toHaveProperty("budgets");
    expect(payload).not.toHaveProperty("expected_revision");
    await screen.findByText(/Saved Budget tight revision 1/);
  });

  it("requires a name before calling Core", async () => {
    mockList([]);
    render(<ExecutionProfiles />);
    await screen.findByRole("heading", {
      name: "Execution profiles (0)",
    });
    await userEvent.click(screen.getByRole("button", { name: "New profile" }));
    await userEvent.clear(screen.getByLabelText("Name"));
    await userEvent.click(
      screen.getByRole("button", { name: "Create profile" }),
    );
    expect(screen.getByText("Name is required.")).toBeDefined();
    expect(mocks.createExecutionProfile).not.toHaveBeenCalled();
  });

  it("shows a stale revision conflict and can reload the exact revision", async () => {
    mocks.updateExecutionProfile.mockRejectedValue(
      new CoreApiError(409, "execution profile revision is stale"),
    );
    render(<ExecutionProfiles />);
    await screen.findByRole("heading", {
      name: "Execution profiles (2)",
    });
    await userEvent.click(screen.getAllByRole("button", { name: "Edit" })[0]);
    const name = screen.getByLabelText("Name");
    await userEvent.clear(name);
    await userEvent.type(name, "Renamed");
    await userEvent.click(
      screen.getByRole("button", { name: "Save revision" }),
    );
    expect(screen.getByText(/Core rejected this save/)).toBeDefined();
    expect(screen.getByText(/No revision was written/)).toBeDefined();
    expect(mocks.updateExecutionProfile).toHaveBeenCalledWith(
      "profile-balanced",
      expect.objectContaining({ expected_revision: 3 }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Reload current revision" }),
    );
    await waitFor(() =>
      expect(mocks.getExecutionProfile).toHaveBeenCalledWith(
        "profile-balanced",
      ),
    );
    await waitFor(() =>
      expect((screen.getByLabelText("Name") as HTMLInputElement).value).toBe(
        "Balanced",
      ),
    );
    expect(
      (screen.getByLabelText("Minimum reviewer mode") as HTMLSelectElement)
        .value,
    ).toBe("INDEPENDENT");
    expect(
      (screen.getByLabelText("Security") as HTMLInputElement).checked,
    ).toBe(true);
  });

  it("sets global and project defaults with explicit scope", async () => {
    render(<ExecutionProfiles />);
    await screen.findByRole("heading", {
      name: "Execution profiles (2)",
    });
    await userEvent.click(screen.getAllByRole("button", { name: "Edit" })[1]);
    await userEvent.click(
      screen.getByRole("button", { name: "Set global default" }),
    );
    await waitFor(() =>
      expect(mocks.setExecutionProfileDefault).toHaveBeenCalledWith(
        "profile-conservative",
        { scope: "global" },
      ),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Set project default" }),
    );
    await waitFor(() =>
      expect(mocks.setExecutionProfileDefault).toHaveBeenCalledWith(
        "profile-conservative",
        { scope: "project", project_id: "project-1" },
      ),
    );
    expect(mocks.clearExecutionProfileDefault).not.toHaveBeenCalled();
  });

  it("edits review policy and technical operation bounds", async () => {
    render(<ExecutionProfiles />);
    await screen.findByRole("heading", {
      name: "Execution profiles (2)",
    });
    await userEvent.click(screen.getAllByRole("button", { name: "Edit" })[0]);
    await userEvent.selectOptions(
      screen.getByLabelText("Minimum reviewer mode"),
      "COMBINED",
    );
    await userEvent.click(screen.getByLabelText("Architecture"));
    const maxGenerationTokens = screen.getByLabelText("Max generation tokens");
    await userEvent.clear(maxGenerationTokens);
    await userEvent.type(maxGenerationTokens, "16384");
    await userEvent.click(
      screen.getByRole("button", { name: "Save revision" }),
    );
    await waitFor(() =>
      expect(mocks.updateExecutionProfile).toHaveBeenCalledWith(
        "profile-balanced",
        expect.objectContaining({
          review_policy: {
            minimumMode: "COMBINED",
            requiredSpecializations: ["functional", "architecture", "security"],
          },
          operations: expect.objectContaining({
            maxGenerationTokens: 16384,
          }),
        }),
      ),
    );
  });

  it("shows an honest state when Core does not report reviewPolicy or executability", async () => {
    const unreported: ExecutionProfile = {
      ...balanced,
      id: "profile-unreported",
      reviewPolicy: null,
      executable: undefined,
      warnings: undefined,
    };
    mockList([unreported]);
    render(<ExecutionProfiles />);
    await screen.findByRole("heading", {
      name: "Execution profiles (1)",
    });
    expect(screen.getByText("review policy not reported")).toBeDefined();
    expect(screen.getAllByText("state not reported").length).toBeGreaterThan(0);
    await userEvent.click(screen.getByRole("button", { name: "Edit" }));
    expect(
      screen.getByText(/Core did not report reviewPolicy for this revision/),
    ).toBeDefined();
  });

  it("renders a non-executable draft warning and blocks default selection", async () => {
    mockList([draft]);
    render(<ExecutionProfiles />);
    await screen.findByRole("heading", {
      name: "Execution profiles (1)",
    });
    await userEvent.click(screen.getByRole("button", { name: "Edit" }));
    expect(
      screen.getAllByText(/Core reports a warning/).length,
    ).toBeGreaterThanOrEqual(1);
    const globalDefault = screen.getByRole("button", {
      name: "Set global default",
    }) as HTMLButtonElement;
    const projectDefault = screen.getByRole("button", {
      name: "Set project default",
    }) as HTMLButtonElement;
    expect(globalDefault.disabled).toBe(true);
    expect(projectDefault.disabled).toBe(true);
  });

  it("renders the simplified advanced profile controls in Spanish", async () => {
    mockList([]);
    render(
      <I18nProvider initialLocale="es">
        <ExecutionProfiles />
      </I18nProvider>,
    );
    await screen.findByRole("heading", {
      name: "Perfiles de ejecución (0)",
    });
    await userEvent.click(screen.getByRole("button", { name: "Nuevo perfil" }));
    expect(screen.getByText("Progreso y autonomía")).toBeDefined();
    expect(screen.getByText("Política de revisión")).toBeDefined();
    expect(screen.getByLabelText("Nombre")).toBeDefined();
    expect(screen.queryByLabelText(/Máximo de intentos/)).toBeNull();
    expect(screen.queryByLabelText(/Máximo de turnos/)).toBeNull();
    expect(screen.queryByLabelText(/fecha límite de la Campaña/)).toBeNull();
  });

  it("localizes new profile defaults instead of hardcoding English", async () => {
    mockList([]);
    render(
      <I18nProvider initialLocale="es">
        <ExecutionProfiles />
      </I18nProvider>,
    );
    await screen.findByRole("heading", {
      name: "Perfiles de ejecución (0)",
    });
    await userEvent.click(screen.getByRole("button", { name: "Nuevo perfil" }));
    expect((screen.getByLabelText("Nombre") as HTMLInputElement).value).toBe(
      "Equilibrado",
    );
    expect(
      (screen.getByLabelText("Descripción") as HTMLTextAreaElement).value,
    ).toBe("Perfil de ejecución solo-política");
  });

  it("requires a positive R0 autonomy budget before saving", async () => {
    render(<ExecutionProfiles />);
    await screen.findByRole("heading", {
      name: "Execution profiles (2)",
    });
    await userEvent.click(screen.getAllByRole("button", { name: "Edit" })[0]);
    await userEvent.click(screen.getByText("Progress and autonomy"));
    await userEvent.click(
      screen.getByLabelText("Enable autonomous diagnosis and bounded repair"),
    );
    const r0Points = screen.getByLabelText("R0 repair point budget");
    await userEvent.clear(r0Points);
    await userEvent.type(r0Points, "0");
    const save = screen.getByRole("button", { name: "Save revision" });
    const form = save.closest("form");
    if (!form) throw new Error("missing profile form");
    fireEvent.submit(form);
    expect(
      await screen.findByText(
        /Autonomous repair requires a positive R0 budget/,
      ),
    ).toBeDefined();
    expect(mocks.updateExecutionProfile).not.toHaveBeenCalled();
  });
});
