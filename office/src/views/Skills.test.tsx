import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AgenticSkillRegistryEntry,
  KnowledgeAndSkillGaps,
  SkillRefreshStatus,
  SkillRevision,
} from "../coreApi";
import { I18nProvider } from "../i18n";
import { Skills } from "./Skills";

const mocks = vi.hoisted(() => ({
  listAgenticSkills: vi.fn(),
  getSkillRefreshStatus: vi.fn(),
  runSkillRefresh: vi.fn(),
  reviewAgenticSkill: vi.fn(),
  reviewAgenticSkillLicense: vi.fn(),
  promoteAgenticSkill: vi.fn(),
  revokeAgenticSkill: vi.fn(),
}));

vi.mock("../coreApi", () => ({
  coreApi: mocks,
  CoreApiError: class CoreApiError extends Error {
    readonly status: number;
    constructor(status: number, message: string) {
      super(message);
      this.name = "CoreApiError";
      this.status = status;
    }
  },
}));

const baseRevision: SkillRevision = {
  revisionId: "revision-1",
  skillId: "skill-1",
  name: "context7-chrono",
  status: "ACTIVE",
  scope: "RUN",
  contentSha256: "a".repeat(64),
  sourceRefs: [
    {
      url: "https://context7.com/chronotope/chrono",
      title: "Chrono — Context7",
      kind: "CONTEXT7_MCP",
      sha256: "b".repeat(64),
    },
  ],
  provenance: "CONTEXT7_MCP:/chronotope/chrono",
  license: { license: "NOASSERTION", status: "UNREVIEWED" },
  compatibility: ["rust", "chrono"],
  reviewAfter: "2026-11-16T00:00:00Z",
  createdAt: "2026-11-09T00:00:00Z",
  supersedesRevisionId: null,
  successCount: 1,
  failureCount: 0,
  expiresAt: "2027-01-16T00:00:00Z",
};

function entry(
  overrides: Partial<SkillRevision> = {},
  reviewDue = false,
): AgenticSkillRegistryEntry {
  return {
    reviewDue,
    revision: { ...baseRevision, ...overrides },
  };
}

const gaps: KnowledgeAndSkillGaps = {
  knowledge: [
    {
      library: "chrono",
      query: "timezone-aware export",
      reason: "library is absent from known repository manifests",
      code: "KNOWLEDGE_GAP",
      evidenceRefs: ["Cargo.toml"],
    },
  ],
  skills: [
    {
      capability: "timezone-export",
      reason: "no ACTIVE revision is fresh and licensed",
      code: "SKILL_STALE",
      library: "chrono",
      evidenceRefs: ["work-unit-1"],
    },
  ],
};

function refreshStatus(
  overrides: Partial<SkillRefreshStatus> = {},
): SkillRefreshStatus {
  return {
    running: true,
    intervalSeconds: 86400,
    lastRunAt: "2026-11-09T00:00:00Z",
    nextRunAt: "2026-11-10T00:00:00Z",
    lastOutcome: null,
    lastError: null,
    packs: [],
    due: 0,
    blocked: 0,
    truncated: false,
    projectOffset: 0,
    projectsChecked: 0,
    projectsSkipped: 0,
    projectTotal: 0,
    ...overrides,
  };
}

function renderSkills() {
  return render(
    <I18nProvider initialLocale="en">
      <Skills />
    </I18nProvider>,
  );
}

describe("Skills", () => {
  beforeEach(() => {
    mocks.listAgenticSkills
      .mockReset()
      .mockResolvedValue({ revisions: [entry()], gaps });
    mocks.getSkillRefreshStatus.mockReset().mockResolvedValue(refreshStatus());
    mocks.runSkillRefresh.mockReset().mockResolvedValue({
      report: {
        startedAt: "2026-11-09T00:00:00Z",
        finishedAt: "2026-11-09T00:00:01Z",
        checked: 1,
        projectsChecked: 0,
        projectsSkipped: 0,
        projectTotal: 0,
        refreshed: [],
        due: [],
        blocked: [],
        failed: [],
        ok: true,
      },
    });
    mocks.reviewAgenticSkill.mockReset().mockResolvedValue({});
    mocks.reviewAgenticSkillLicense.mockReset().mockResolvedValue({});
    mocks.promoteAgenticSkill.mockReset().mockResolvedValue({});
    mocks.revokeAgenticSkill.mockReset().mockResolvedValue({});
  });

  it("lists an immutable revision with sources, provenance, license, freshness and scope", async () => {
    renderSkills();
    expect(await screen.findByText("context7-chrono")).toBeDefined();
    expect(screen.getAllByText("RUN").length).toBeGreaterThan(0);
    expect(screen.getByText("revision-1")).toBeDefined();
    expect(screen.getByText("CONTEXT7_MCP:/chronotope/chrono")).toBeDefined();
    expect(screen.getByText("Chrono — Context7")).toBeDefined();
    expect(screen.getByText(/NOASSERTION · UNREVIEWED/)).toBeDefined();
    expect(screen.getByText(/Review after/)).toBeDefined();
    expect(screen.getByText("initial revision")).toBeDefined();
    expect(
      screen.getByText(/Skills are advisory untrusted context/),
    ).toBeDefined();
    expect(
      screen.getByText(/never grant tools, paths, scope, budget or commands/),
    ).toBeDefined();
  });

  it("shows KnowledgeGap and SkillGap separately with exact reasons", async () => {
    renderSkills();
    await screen.findByText("context7-chrono");
    expect(screen.getByText("KnowledgeGap")).toBeDefined();
    expect(screen.getByText("SkillGap")).toBeDefined();
    expect(
      screen.getByText("library is absent from known repository manifests"),
    ).toBeDefined();
    expect(
      screen.getByText("no ACTIVE revision is fresh and licensed"),
    ).toBeDefined();
    expect(screen.getByText("SKILL_STALE")).toBeDefined();
  });

  it("shows an honest state when gaps are not exposed", async () => {
    mocks.listAgenticSkills.mockResolvedValue({
      revisions: [entry()],
      gaps: null,
    });
    renderSkills();
    await screen.findByText("context7-chrono");
    expect(
      screen.getByText("Core did not return a gaps projection for this view."),
    ).toBeDefined();
  });

  it("records a license review and a weekly review", async () => {
    renderSkills();
    await screen.findByText("context7-chrono");
    await userEvent.type(
      screen.getByLabelText("Reviewed upstream license"),
      "MIT",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Record review" }),
    );
    expect(mocks.reviewAgenticSkillLicense).toHaveBeenCalledWith(
      "revision-1",
      "MIT",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Weekly review" }),
    );
    expect(mocks.reviewAgenticSkill).toHaveBeenCalledWith("revision-1");
  });

  it("blocks RUN→PROJECT promotion until two verified uses and license review", async () => {
    const firstRender = renderSkills();
    await screen.findByText("context7-chrono");
    const promote = screen.getByRole("button", {
      name: "Promote to PROJECT",
    }) as HTMLButtonElement;
    expect(promote.disabled).toBe(true);
    expect(
      screen.getByText("Promotion requires two verified successful uses."),
    ).toBeDefined();
    firstRender.unmount();

    mocks.listAgenticSkills.mockResolvedValue({
      revisions: [
        entry({
          successCount: 2,
          license: {
            license: "MIT",
            status: "REVIEWED",
            reviewedAt: "2026-11-09T00:00:00Z",
          },
        }),
      ],
      gaps,
    });
    renderSkills();
    const eligible = (await screen.findByRole("button", {
      name: "Promote to PROJECT",
    })) as HTMLButtonElement;
    expect(eligible.disabled).toBe(false);
    await userEvent.click(eligible);
    expect(mocks.promoteAgenticSkill).toHaveBeenCalledWith("revision-1", {
      scope: "PROJECT",
      owner_approved: false,
      confirm: true,
    });
  });

  it("requires an owner decision before GLOBAL promotion", async () => {
    mocks.listAgenticSkills.mockResolvedValue({
      revisions: [
        entry({
          scope: "PROJECT",
          status: "ACTIVE",
          successCount: 2,
          license: {
            license: "MIT",
            status: "REVIEWED",
            reviewedAt: "2026-11-09T00:00:00Z",
          },
        }),
      ],
      gaps,
    });
    renderSkills();
    await screen.findByText("context7-chrono");
    const promote = screen.getByRole("button", {
      name: "Promote to GLOBAL",
    }) as HTMLButtonElement;
    expect(promote.disabled).toBe(true);
    await userEvent.click(
      screen.getByRole("checkbox", {
        name: /I am the owner and approve GLOBAL promotion/,
      }),
    );
    await userEvent.click(promote);
    expect(mocks.promoteAgenticSkill).toHaveBeenCalledWith("revision-1", {
      scope: "GLOBAL",
      owner_approved: true,
      confirm: true,
    });
  });

  it("revokes a revision with a reason", async () => {
    renderSkills();
    await screen.findByText("context7-chrono");
    await userEvent.type(
      screen.getByLabelText("Revocation reason"),
      "superseded",
    );
    await userEvent.click(screen.getByRole("button", { name: "Revoke" }));
    expect(mocks.revokeAgenticSkill).toHaveBeenCalledWith(
      "revision-1",
      "superseded",
    );
  });

  it("shows supersession and keeps revision refresh disabled until an endpoint exists", async () => {
    mocks.listAgenticSkills.mockResolvedValue({
      revisions: [
        entry({
          revisionId: "revision-2",
          supersedesRevisionId: "revision-1",
        }),
      ],
      gaps,
    });
    renderSkills();
    await screen.findByText("context7-chrono");
    expect(screen.getByText("revision-1")).toBeDefined();
    const refresh = screen.getByRole("button", {
      name: "Refresh revision",
    }) as HTMLButtonElement;
    expect(refresh.disabled).toBe(true);
    expect(
      screen.getByText(/Creating a superseding revision is not exposed/),
    ).toBeDefined();
  });

  it("shows due and blocked technology packs and runs a refresh pass", async () => {
    mocks.getSkillRefreshStatus.mockResolvedValue(
      refreshStatus({
        due: 1,
        blocked: 1,
        packs: [
          {
            technology: "rust",
            state: "REFRESHABLE",
            blocking: false,
            persisted: {
              version: "current",
              contentSha256: "a".repeat(64),
              sourceCheckedAt: "2026-01-01T00:00:00Z",
              contentReviewedAt: "2026-01-01T00:00:00Z",
              reviewBasis: "CONTENT_REVIEWED",
              reviewAfter: "2026-04-01T00:00:00Z",
            },
            builtin: {
              version: "current",
              contentSha256: "b".repeat(64),
              sourceCheckedAt: "2026-11-09T00:00:00Z",
              contentReviewedAt: "2026-11-09T00:00:00Z",
              reviewBasis: "CONTENT_REVIEWED",
              reviewAfter: "2027-02-07T00:00:00Z",
            },
            reason: "the persisted revision is due",
          },
          {
            technology: "legacy-tool",
            state: "STALE",
            blocking: true,
            persisted: null,
            builtin: null,
            reason: "no source exists",
          },
        ],
      }),
    );
    mocks.runSkillRefresh.mockResolvedValue({
      report: {
        startedAt: "2026-11-09T00:00:00Z",
        finishedAt: "2026-11-09T00:00:01Z",
        checked: 2,
        projectsChecked: 0,
        projectsSkipped: 0,
        projectTotal: 0,
        refreshed: ["rust"],
        due: ["rust"],
        blocked: ["legacy-tool"],
        failed: [],
        ok: true,
      },
    });
    renderSkills();
    expect(await screen.findByText("rust")).toBeDefined();
    expect(screen.getByText("REFRESHABLE")).toBeDefined();
    expect(screen.getByText("STALE")).toBeDefined();
    await userEvent.click(
      screen.getByRole("button", { name: "Run refresh pass" }),
    );
    expect(mocks.runSkillRefresh).toHaveBeenCalled();
    expect(
      await screen.findByText("Refresh pass complete: 1 refreshed, 1 blocked."),
    ).toBeDefined();
  });

  it("shows a loading state while refresh status is pending", async () => {
    mocks.getSkillRefreshStatus.mockReturnValue(new Promise(() => {}));
    renderSkills();
    expect(await screen.findByText("Loading skills")).toBeDefined();
  });

  it("shows an error when refresh status cannot be loaded", async () => {
    mocks.getSkillRefreshStatus.mockRejectedValue(new Error("status down"));
    renderSkills();
    expect(
      await screen.findByText("The skill registry could not be loaded."),
    ).toBeDefined();
  });

  it("reports a failed refresh action", async () => {
    mocks.runSkillRefresh.mockRejectedValue(new Error("refresh failed"));
    renderSkills();
    await screen.findByText("context7-chrono");
    await userEvent.click(
      screen.getByRole("button", { name: "Run refresh pass" }),
    );
    expect(await screen.findByText("The skill action failed.")).toBeDefined();
  });

  it("explains that source-only packs require content review", async () => {
    mocks.getSkillRefreshStatus.mockResolvedValue(
      refreshStatus({
        blocked: 1,
        packs: [
          {
            technology: "angular",
            state: "STALE",
            blocking: true,
            persisted: null,
            builtin: {
              version: "current",
              contentSha256: "c".repeat(64),
              sourceCheckedAt: "2026-11-09T00:00:00Z",
              contentReviewedAt: "",
              reviewBasis: "SOURCE_AVAILABILITY_ONLY",
              reviewAfter: "",
            },
            reason: "the builtin pack has no reviewed content",
          },
        ],
      }),
    );
    renderSkills();
    expect(
      await screen.findByText("Source only; content review required"),
    ).toBeDefined();
  });
});
