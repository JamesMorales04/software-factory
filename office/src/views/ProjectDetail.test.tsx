import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AutonomyCharter,
  ProjectDiscoveryRecord,
  ProjectDiscoveryView,
  ProjectSummary,
} from "../coreApi";
import { I18nProvider } from "../i18n";
import { ProjectDetail } from "./ProjectDetail";

const mocks = vi.hoisted(() => ({
  getProjectSummary: vi.fn(),
  getProjectDiscovery: vi.fn(),
  scanProjectDiscovery: vi.fn(),
  updateProjectConfig: vi.fn(),
  getProjectSync: vi.fn(),
  syncProject: vi.fn(),
  configureProject: vi.fn(),
  getProjectDeliveryPolicy: vi.fn(),
  getAutonomyCharter: vi.fn(),
  saveAutonomyCharter: vi.fn(),
}));

vi.mock("../coreApi", () => ({
  coreApi: mocks,
  CoreApiError: class CoreApiError extends Error {},
}));

const summary: ProjectSummary = {
  as_of: "2026-10-28T12:00:00Z",
  project: {
    id: "project-1",
    name: "Widgets",
    source_kind: "github",
    source_url: "https://github.com/acme/widgets",
    source_visibility: "private",
    default_branch: "main",
    base_commit: "0123456789abcdef0123456789abcdef01234567",
    created_at: "2026-10-27T10:00:00Z",
    last_activity_at: "2026-10-28T09:00:00Z",
    remote_origin: "https://github.com/acme/widgets.git",
    technical: {
      id: "project-1",
      repository_path: "/projects/project-abc",
      identity: "a".repeat(64),
      source_key: "github:acme/widgets",
      remote_origin: "https://github.com/acme/widgets.git",
    },
  },
  github: {
    health: "CONNECTED",
    connection: {
      configured: true,
      enabled: true,
      login: "acme-bot",
      scopes: [],
      scopes_reported: false,
      credential_fingerprint: "fingerprint",
      revision: 2,
      verified_at: "2026-10-28T10:00:00Z",
      revoked_at: null,
      updated_at: "2026-10-28T10:00:00Z",
      detail: "credential verified",
    },
    binding: {
      project_id: "project-1",
      owner: "acme",
      repo: "widgets",
      repo_full_name: "acme/widgets",
      default_branch: "main",
      repository_github_id: null,
      bound_at: "2026-10-27T10:00:00Z",
      updated_at: "2026-10-27T10:00:00Z",
    },
    sync_state: {
      project_id: "project-1",
      repo_full_name: "acme/widgets",
      status: "OK",
      detail: "Issues synchronized",
      etag: null,
      last_synced_at: "2026-10-28T09:00:00Z",
      last_attempt_at: "2026-10-28T09:00:00Z",
      next_allowed_at: null,
      last_status_code: 200,
      fetched: 2,
      created: 1,
      updated: 1,
      removed: 0,
      total_known: 2,
      truncated: false,
      stale: false,
      updated_at: "2026-10-28T09:00:00Z",
    },
  },
  config: {
    revision: 1,
    configHash: "b".repeat(64),
    allowedPaths: ["."],
    excludedPaths: ["generated"],
    capabilities: ["repository-edit"],
    qualityProfile: {
      requiredKinds: ["build", "test", "functional", "negative"],
      requiredTags: [],
    },
    licensePolicy: {
      allowed: ["MIT", "Apache-2.0", "BSD-3-Clause"],
      denied: [],
      allowUnfree: false,
    },
    active: true,
    updatedAt: "2026-10-28T09:00:00Z",
  },
  campaigns: {
    active: [
      {
        id: "campaign-1",
        actionId: "action-1",
        objective: "Implement the widget",
        status: "AUTHORIZED",
        effectiveStatus: "AUTHORIZED",
        createdAt: "2026-10-28T08:00:00Z",
      },
    ],
    active_count: 1,
    recent: [],
    total: 1,
  },
  pending_decisions: [
    {
      id: "campaign-authorization:campaign-1",
      kind: "campaign.authorization",
      severity: "attention",
      actionable: true,
      title: "Campaign awaiting authorization",
      detail: "Campaign campaign-1 is blocked.",
      target: "/campaigns/campaign-1",
      subject_id: "campaign-1",
      updated_at: "2026-10-28T08:00:00Z",
    },
  ],
  pending_decision_count: 1,
  tooling: null,
};

const discoveryRecord: ProjectDiscoveryRecord = {
  projectId: "project-1",
  baseCommit: summary.project.base_commit,
  scannedAt: "2026-10-28T11:00:00Z",
  discovery: {
    baseCommit: summary.project.base_commit,
    toolchains: [
      {
        id: "rust",
        label: "Rust (Cargo)",
        manifests: ["Cargo.toml"],
        evidence: ["Cargo manifest detected"],
        suggestedCapability: "generic-toolchain",
        suggestedChecks: [],
      },
    ],
    suggestedCapabilities: ["repository-edit", "generic-toolchain"],
    suggestedChecks: [
      {
        id: "rust-test",
        kind: "test",
        description: "Run the Cargo test suite",
        command: ["cargo", "test", "--all-targets"],
        expectExit: 0,
        timeoutSecs: 300,
      },
    ],
    scannedManifests: ["Cargo.toml"],
    truncated: false,
    skippedEntries: 0,
    provenance: "git-tree-manifest-scan-v1",
    scannedAt: "2026-10-28T11:00:00Z",
  },
};

const charter: AutonomyCharter = {
  schemaVersion: 1,
  projectId: "project-1",
  revision: 1,
  scopeSummary: "Widgets project",
  excludedPaths: ["generated"],
  budgets: {
    maxCostMicros: null,
    maxWallClockSecs: null,
    maxRepairCycles: null,
    maxToolInstalls: null,
  },
  allowedExternalEffects: ["open_pr"],
  reservedActions: [
    "merge_protected_branch",
    "deployment",
    "data_deletion",
    "secret_access",
    "spend_over_budget",
  ],
  active: true,
  contentHash: "d".repeat(64),
  createdAt: "2026-10-28T12:00:00Z",
};

const noDiscovery: ProjectDiscoveryView = {
  discovery: null,
  current_base_commit: summary.project.base_commit,
  stale: false,
};

function renderDetail() {
  return render(
    <MemoryRouter initialEntries={["/projects/project-1"]}>
      <I18nProvider initialLocale="en">
        <Routes>
          <Route path="/projects/:projectId" element={<ProjectDetail />} />
        </Routes>
      </I18nProvider>
    </MemoryRouter>,
  );
}

describe("ProjectDetail", () => {
  beforeEach(() => {
    localStorage.clear();
    document.documentElement.lang = "en";
    mocks.getProjectSummary.mockReset().mockResolvedValue(summary);
    mocks.getProjectDiscovery.mockReset().mockResolvedValue(noDiscovery);
    mocks.scanProjectDiscovery.mockReset();
    mocks.updateProjectConfig.mockReset();
    mocks.getProjectSync.mockReset().mockResolvedValue({
      projectId: "project-1",
      remoteUrl: "https://github.com/acme/widgets",
      branch: "main",
      localBaseCommit: summary.project.base_commit,
      remoteCommit: summary.project.base_commit,
      state: "UP_TO_DATE",
      lastFetchedAt: "2026-10-28T12:00:00Z",
      lastError: null,
    });
    mocks.syncProject.mockReset();
    mocks.configureProject.mockReset().mockResolvedValue({
      project: summary.project,
      config: summary.config,
      discovery: null,
      summary: "configured",
    });
    mocks.getProjectDeliveryPolicy.mockReset().mockResolvedValue({
      policy: null,
      revisions: [],
      binding: summary.github.binding,
      default_branch: "main",
      merge_method: "squash",
      source: "test",
    });
    mocks.getAutonomyCharter.mockReset().mockResolvedValue(null);
    mocks.saveAutonomyCharter.mockReset().mockResolvedValue(charter);
  });

  it("renders the Core-backed project summary and technical details", async () => {
    renderDetail();

    expect(
      await screen.findByRole("heading", { name: "Widgets" }),
    ).toBeTruthy();
    expect(screen.getAllByText("acme/widgets").length).toBeGreaterThan(0);
    expect(screen.getAllByText("CONNECTED").length).toBeGreaterThan(0);
    expect(screen.getByText("Active Campaigns: 1")).toBeTruthy();
    expect(screen.getByText("Pending decisions: 1")).toBeTruthy();
    expect(screen.getByText("Campaign awaiting authorization")).toBeTruthy();
    expect(screen.getByText("Toolchain discovery")).toBeTruthy();
    expect(
      screen.getByText("Required kinds: build, test, functional, negative"),
    ).toBeTruthy();
    expect(
      screen.getByText("Allowed: MIT, Apache-2.0, BSD-3-Clause"),
    ).toBeTruthy();
    expect(screen.getByText("Unfree packages denied")).toBeTruthy();
    const technical = screen.getByText("Technical details").closest("details");
    expect(technical).not.toBeNull();
    expect(technical?.textContent).toContain("/projects/project-abc");
    expect(technical?.textContent).toContain("github:acme/widgets");
  });

  it("uses Gate-effective status for the active Campaign list and badge", async () => {
    mocks.getProjectSummary.mockResolvedValue({
      ...summary,
      campaigns: {
        active: [
          {
            id: "campaign-accepted",
            actionId: "action-1",
            objective: "Accepted widget",
            status: "AUTHORIZED",
            effectiveStatus: "ACCEPTED",
            createdAt: "2026-10-28T09:00:00Z",
          },
          {
            id: "campaign-repair",
            actionId: "action-2",
            objective: "Repair widget",
            status: "AUTHORIZED",
            effectiveStatus: "REPAIR_REQUIRED",
            createdAt: "2026-10-28T10:00:00Z",
          },
        ],
        active_count: 2,
        recent: [],
        total: 2,
      },
    });
    renderDetail();

    expect(await screen.findByText("Active Campaigns: 1")).toBeTruthy();
    expect(screen.queryByText("Accepted widget")).toBeNull();
    expect(screen.getByText("Repair widget")).toBeTruthy();
    expect(screen.getByText("Repair required")).toBeTruthy();
    expect(screen.queryByText("Authorized")).toBeNull();
  });

  it("configures the project automatically and reloads discovery", async () => {
    mocks.getProjectDiscovery.mockResolvedValue({
      discovery: discoveryRecord,
      current_base_commit: summary.project.base_commit,
      stale: false,
    });
    const user = userEvent.setup();
    renderDetail();

    await screen.findByRole("heading", { name: "Widgets" });
    await user.click(screen.getByRole("button", { name: "Configure project" }));
    await waitFor(() =>
      expect(mocks.configureProject).toHaveBeenCalledWith("project-1"),
    );
    expect(
      await screen.findByText("Project configured automatically."),
    ).toBeTruthy();
    expect(await screen.findByText("Rust (Cargo)")).toBeTruthy();
  });

  it("updates the project from a synced remote and reports the new state", async () => {
    mocks.syncProject.mockResolvedValue({
      projectId: "project-1",
      remoteUrl: "https://github.com/acme/widgets",
      branch: "main",
      localBaseCommit: "f".repeat(40),
      remoteCommit: "f".repeat(40),
      state: "BEHIND",
      lastFetchedAt: "2026-10-28T12:05:00Z",
      lastError: null,
    });
    const user = userEvent.setup();
    renderDetail();

    await screen.findByRole("heading", { name: "Widgets" });
    await user.click(screen.getByRole("button", { name: "Update project" }));
    await waitFor(() =>
      expect(mocks.syncProject).toHaveBeenCalledWith("project-1"),
    );
    expect(
      await screen.findByText(
        "Project base updated to the latest remote commit.",
      ),
    ).toBeTruthy();
  });

  it("saves exclusions while preserving the configured project policy", async () => {
    mocks.updateProjectConfig.mockResolvedValue({
      projectId: "project-1",
      revision: 2,
      configHash: "c".repeat(64),
      repository: "/projects/project-abc",
      baseCommit: summary.project.base_commit,
      allowedPaths: ["."],
      excludedPaths: ["generated", "docs/private.md"],
      capabilities: ["repository-edit"],
      qualityProfile: {
        requiredKinds: ["build", "test", "functional", "negative"],
        requiredTags: [],
      },
      licensePolicy: {
        allowed: ["MIT", "Apache-2.0", "BSD-3-Clause"],
        denied: [],
        allowUnfree: false,
      },
      active: true,
      updatedAt: "2026-10-28T12:00:00Z",
    });
    const user = userEvent.setup();
    renderDetail();

    const excluded = (await screen.findByLabelText(
      "Excluded paths",
    )) as HTMLInputElement;
    expect(excluded.value).toBe("generated");
    await user.clear(excluded);
    await user.type(excluded, "generated, docs/private.md");
    await user.click(
      screen.getByRole("button", { name: "Save configuration" }),
    );
    await waitFor(() =>
      expect(mocks.updateProjectConfig).toHaveBeenCalledWith("project-1", {
        expectedRevision: 1,
        allowedPaths: ["."],
        excludedPaths: ["generated", "docs/private.md"],
        capabilities: ["repository-edit"],
        qualityProfile: {
          requiredKinds: ["build", "test", "functional", "negative"],
          requiredTags: [],
        },
        licensePolicy: {
          allowed: ["MIT", "Apache-2.0", "BSD-3-Clause"],
          denied: [],
          allowUnfree: false,
        },
        documentationBaseline: "none",
        platforms: [],
        planning: {
          openspecRequired: false,
          requiredArtifacts: [],
          requiredReviewers: [],
          maxPlanRepairAttempts: null,
        },
        active: true,
      }),
    );
    expect(
      await screen.findByText("Project configuration saved."),
    ).toBeTruthy();
  });

  it("saves the exact planning policy with canonical roles and preserves unedited fields", async () => {
    const planningSummary: ProjectSummary = {
      ...summary,
      config: {
        ...summary.config,
        revision: 3,
        configHash: "e".repeat(64),
        planning: {
          openspecRequired: false,
          requiredArtifacts: ["DOD"],
          requiredReviewers: ["FUNCTIONAL"],
          maxPlanRepairAttempts: null,
        },
      },
    };
    mocks.getProjectSummary.mockResolvedValue(planningSummary);
    mocks.updateProjectConfig.mockResolvedValue({
      projectId: "project-1",
      revision: 4,
      configHash: "f".repeat(64),
      repository: "/projects/project-abc",
      baseCommit: summary.project.base_commit,
      allowedPaths: ["."],
      excludedPaths: ["generated"],
      capabilities: ["repository-edit"],
      qualityProfile: {
        requiredKinds: ["build", "test", "functional", "negative"],
        requiredTags: [],
      },
      licensePolicy: {
        allowed: ["MIT", "Apache-2.0", "BSD-3-Clause"],
        denied: [],
        allowUnfree: false,
      },
      documentationBaseline: "none",
      platforms: [],
      planning: {
        openspecRequired: true,
        requiredArtifacts: ["DOD", "OPEN_SPEC"],
        requiredReviewers: ["FUNCTIONAL", "SECURITY"],
        maxPlanRepairAttempts: 2,
      },
      active: true,
      updatedAt: "2026-10-28T12:10:00Z",
    });
    const user = userEvent.setup();
    renderDetail();

    await screen.findByRole("heading", { name: "Widgets" });
    const openspecRequired = screen.getByRole("checkbox", {
      name: "Require OpenSpec",
    }) as HTMLInputElement;
    expect(openspecRequired.checked).toBe(false);
    await user.click(openspecRequired);

    const reviewers = screen.getByRole("group", {
      name: "Additional required reviewers",
    });
    const functional = within(reviewers).getByRole("checkbox", {
      name: /Functional/,
    }) as HTMLInputElement;
    expect(functional.checked).toBe(true);
    await user.click(
      within(reviewers).getByRole("checkbox", { name: /Security/ }),
    );
    expect(
      (
        within(reviewers).getByRole("checkbox", {
          name: /Operability/,
        }) as HTMLInputElement
      ).checked,
    ).toBe(false);

    const artifacts = screen.getByRole("group", {
      name: "Additional required artifacts",
    });
    expect(
      (
        within(artifacts).getByRole("checkbox", {
          name: /Definition of Done|DOD/,
        }) as HTMLInputElement
      ).checked,
    ).toBe(true);
    await user.click(
      within(artifacts).getByRole("checkbox", { name: /OpenSpec/ }),
    );

    const maxAttempts = screen.getByLabelText(
      "Max Planner repair attempts",
    ) as HTMLInputElement;
    expect(maxAttempts.value).toBe("");
    await user.type(maxAttempts, "2");

    await user.click(
      screen.getByRole("button", { name: "Save configuration" }),
    );

    await waitFor(() =>
      expect(mocks.updateProjectConfig).toHaveBeenCalledWith("project-1", {
        expectedRevision: 3,
        allowedPaths: ["."],
        excludedPaths: ["generated"],
        capabilities: ["repository-edit"],
        qualityProfile: {
          requiredKinds: ["build", "test", "functional", "negative"],
          requiredTags: [],
        },
        licensePolicy: {
          allowed: ["MIT", "Apache-2.0", "BSD-3-Clause"],
          denied: [],
          allowUnfree: false,
        },
        documentationBaseline: "none",
        platforms: [],
        planning: {
          openspecRequired: true,
          requiredArtifacts: ["DOD", "OPEN_SPEC"],
          requiredReviewers: ["FUNCTIONAL", "SECURITY"],
          maxPlanRepairAttempts: 2,
        },
        active: true,
      }),
    );
    expect(
      await screen.findByText("Project configuration saved."),
    ).toBeTruthy();
    expect(screen.getByText("OpenSpec required: Yes")).toBeTruthy();
    expect(
      screen.getByText("Required reviewers: FUNCTIONAL, SECURITY"),
    ).toBeTruthy();
    expect(screen.getByText("Required artifacts: DOD, OPEN_SPEC")).toBeTruthy();
    expect(screen.getByText("Max Planner repair attempts: 2")).toBeTruthy();
  });

  it("rejects a non-positive Planner repair attempt bound without saving", async () => {
    const user = userEvent.setup();
    renderDetail();

    await screen.findByRole("heading", { name: "Widgets" });
    const maxAttempts = screen.getByLabelText(
      "Max Planner repair attempts",
    ) as HTMLInputElement;
    await user.type(maxAttempts, "0");
    await user.click(
      screen.getByRole("button", { name: "Save configuration" }),
    );

    expect(
      await screen.findByText(
        "Enter a positive whole number of attempts, or leave empty for the default.",
      ),
    ).toBeTruthy();
    expect(mocks.updateProjectConfig).not.toHaveBeenCalled();
  });

  it("edits open capability, quality, license and allow-all tokens", async () => {
    mocks.updateProjectConfig.mockResolvedValue({
      projectId: "project-1",
      revision: 2,
      configHash: "e".repeat(64),
      repository: "/projects/project-abc",
      baseCommit: summary.project.base_commit,
      allowedPaths: ["."],
      excludedPaths: ["dist"],
      capabilities: ["repository-edit", "browser:playwright"],
      qualityProfile: {
        requiredKinds: ["build", "test", "negative"],
        requiredTags: ["regression", "e2e"],
      },
      licensePolicy: {
        allowed: ["MIT", "Apache-2.0"],
        denied: ["GPL-3.0-only"],
        allowUnfree: true,
      },
      active: false,
      updatedAt: "2026-10-28T12:05:00Z",
    });
    const user = userEvent.setup();
    renderDetail();

    const allowed = (await screen.findByLabelText(
      "Allowed paths",
    )) as HTMLInputElement;
    expect(allowed.value).toBe(".");
    const capabilities = screen.getByLabelText(
      "Capabilities",
    ) as HTMLInputElement;
    const kinds = screen.getByLabelText(
      "Required check kinds",
    ) as HTMLInputElement;
    const tags = screen.getByLabelText(
      "Required check tags",
    ) as HTMLInputElement;
    const licenseAllowed = screen.getByLabelText(
      "Allowed licenses",
    ) as HTMLInputElement;
    const licenseDenied = screen.getByLabelText(
      "Denied licenses",
    ) as HTMLInputElement;
    const unfree = screen.getByLabelText(
      "Allow unfree packages",
    ) as HTMLInputElement;
    const active = screen.getByLabelText(
      "Project configuration active",
    ) as HTMLInputElement;

    await user.clear(allowed);
    const excluded = screen.getByLabelText(
      "Excluded paths",
    ) as HTMLInputElement;
    await user.clear(excluded);
    await user.type(excluded, "dist");
    await user.clear(capabilities);
    await user.type(capabilities, "repository-edit, browser:playwright");
    await user.clear(kinds);
    await user.type(kinds, "build, test, negative");
    await user.type(tags, "regression, e2e");
    await user.clear(licenseAllowed);
    await user.type(licenseAllowed, "MIT, Apache-2.0");
    await user.type(licenseDenied, "GPL-3.0-only");
    await user.click(unfree);
    await user.click(active);
    await user.click(
      screen.getByRole("button", { name: "Save configuration" }),
    );

    await waitFor(() =>
      expect(mocks.updateProjectConfig).toHaveBeenCalledWith("project-1", {
        expectedRevision: 1,
        allowedPaths: [],
        excludedPaths: ["dist"],
        capabilities: ["repository-edit", "browser:playwright"],
        qualityProfile: {
          requiredKinds: ["build", "test", "negative"],
          requiredTags: ["regression", "e2e"],
        },
        licensePolicy: {
          allowed: ["MIT", "Apache-2.0"],
          denied: ["GPL-3.0-only"],
          allowUnfree: true,
        },
        documentationBaseline: "none",
        platforms: [],
        planning: {
          openspecRequired: false,
          requiredArtifacts: [],
          requiredReviewers: [],
          maxPlanRepairAttempts: null,
        },
        active: false,
      }),
    );
    expect(
      await screen.findByText("Project configuration saved."),
    ).toBeTruthy();
    expect(screen.getByText("Required tags: regression, e2e")).toBeTruthy();
    expect(screen.getByText("Denied: GPL-3.0-only")).toBeTruthy();
    expect(screen.getByText("Unfree packages allowed")).toBeTruthy();
  });

  it("renders a recovery action when the summary cannot be loaded", async () => {
    mocks.getProjectSummary.mockRejectedValue(new Error("Core offline"));
    renderDetail();

    expect(await screen.findByText("Project summary unavailable")).toBeTruthy();
    expect(screen.getByRole("link", { name: "Back to Projects" })).toBeTruthy();
  });

  it("creates the autonomy charter from project defaults and reloads it", async () => {
    mocks.getAutonomyCharter
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce(charter);
    const user = userEvent.setup();
    renderDetail();

    await screen.findByRole("heading", { name: "Widgets" });
    expect(
      await screen.findByText("No autonomy charter has been recorded yet."),
    ).toBeTruthy();
    await user.click(
      screen.getByRole("button", { name: "Create autonomy charter" }),
    );
    await waitFor(() =>
      expect(mocks.saveAutonomyCharter).toHaveBeenCalledWith("project-1", {
        scopeSummary: "Widgets",
        excludedPaths: ["generated"],
        budgets: {
          maxCostMicros: null,
          maxWallClockSecs: null,
          maxRepairCycles: null,
          maxToolInstalls: null,
        },
        allowedExternalEffects: ["open_pr"],
        reservedActions: [
          "merge_protected_branch",
          "deployment",
          "data_deletion",
          "secret_access",
          "spend_over_budget",
        ],
      }),
    );
    expect(await screen.findByText("Autonomy charter saved.")).toBeTruthy();
    expect(await screen.findByText("Widgets project")).toBeTruthy();
    expect(screen.getByText(/Revision 1/)).toBeTruthy();
    expect(screen.getAllByText("Unlimited").length).toBeGreaterThan(0);
    expect(screen.getAllByText(/open_pr/).length).toBeGreaterThan(0);
    expect(screen.getByText(/merge_protected_branch/)).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "Save autonomy charter" }),
    ).toBeTruthy();
    expect(mocks.getAutonomyCharter).toHaveBeenCalledTimes(2);
  });

  it("renders an existing autonomy charter", async () => {
    mocks.getAutonomyCharter.mockResolvedValue(charter);
    renderDetail();

    await screen.findByRole("heading", { name: "Widgets" });
    expect(await screen.findByText("Widgets project")).toBeTruthy();
    expect(screen.getByText(/Revision 1/)).toBeTruthy();
    expect(screen.getAllByText("Unlimited").length).toBeGreaterThan(0);
    expect(screen.getByText(/spend_over_budget/)).toBeTruthy();
  });
});
