import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AgenticSkillRegistryEntry,
  AgenticSkillRegistryResponse,
  KnowledgeGapRecord,
  SkillGapRecord,
  SkillRefreshPackStatus,
  SkillRefreshStatus,
  SkillRevision,
} from "../coreApi";
import { I18nProvider } from "../i18n";
import { Skills } from "./Skills";

const mocks = vi.hoisted(() => ({
  listAgenticSkills: vi.fn(),
  getSkillRefreshStatus: vi.fn(),
  getAgenticSkillPolicy: vi.fn(),
  updateAgenticSkillPolicy: vi.fn(),
  activateAgenticSkill: vi.fn(),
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
  description: "Bounded guidance for timezone-aware export.",
  status: "ACTIVE",
  scope: "RUN",
  projectId: "project-1",
  requestId: "request-1",
  capability: "timezone-export",
  content: '{"schema":"factory.skill_proposal.v1"}',
  contentSha256: "a".repeat(64),
  sections: {
    purpose: "Use chrono safely.",
    bestPractices: ["Use Utc::now()"],
    antiPatterns: [],
    securityNotes: [],
    deprecations: [],
    verification: [],
  },
  sourceRefs: [
    {
      sourceRef: "https://context7.com/chronotope/chrono",
      sha256: "b".repeat(64),
    },
  ],
  provenance: "CONTEXT7_MCP:/chronotope/chrono",
  license: "NOASSERTION",
  compatibility: { languages: ["rust"], frameworks: [], versions: [] },
  reviewAfter: "2026-11-16T00:00:00Z",
  createdAt: "2026-11-09T00:00:00Z",
  supersedesRevisionId: null,
  ownerApprovedBy: null,
  licenseReviewedAt: null,
  licenseReviewedBy: null,
  lastReviewedAt: null,
  expiresAt: "2027-01-16T00:00:00Z",
  sourceKind: "PROPOSAL",
  legacyId: null,
};

function entry(
  revisionOverrides: Partial<SkillRevision> = {},
  entryOverrides: Partial<AgenticSkillRegistryEntry> = {},
): AgenticSkillRegistryEntry {
  return {
    revision: { ...baseRevision, ...revisionOverrides },
    stale: false,
    expired: false,
    licenseReviewed: false,
    uses: [],
    ...entryOverrides,
  };
}

const knowledgeGaps: KnowledgeGapRecord[] = [
  {
    id: "kgap-1",
    projectId: "project-1",
    requestId: "request-1",
    workUnitId: null,
    role: null,
    library: "chrono",
    query: "timezone-aware export",
    reasons: ["library is absent from known repository manifests"],
    manifestVersion: null,
    evidenceRefs: ["Cargo.toml"],
    createdAt: "2026-11-09T00:00:00Z",
  },
];

const skillGaps: SkillGapRecord[] = [
  {
    id: "sgap-1",
    projectId: "project-1",
    requestId: "request-1",
    workUnitId: "unit-1",
    role: "implementer",
    capability: "timezone-export",
    library: "chrono",
    reason: "STALE",
    candidateRevisionIds: [],
    pinnedLibraries: [],
    createdAt: "2026-11-09T00:00:00Z",
  },
];

const verifiedUses = (count: number) =>
  Array.from({ length: count }, (_, index) => ({
    id: `use-${index}`,
    revisionId: "revision-1",
    contentSha256: "a".repeat(64),
    projectId: "project-1",
    requestId: "request-1",
    sessionId: null,
    role: "implementer",
    outcome: "SUCCESS",
    verified: true,
    evidence: "candidate accepted",
    createdAt: "2026-11-09T00:00:00Z",
  }));

function registry(
  revisions: AgenticSkillRegistryEntry[] = [entry()],
): AgenticSkillRegistryResponse {
  return {
    revisions,
    skillGaps,
    knowledgeGaps,
    refreshRequests: [],
  };
}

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

function pack(
  overrides: Partial<SkillRefreshPackStatus> = {},
): SkillRefreshPackStatus {
  return {
    technology: "rust",
    state: "REFRESHABLE",
    blocking: false,
    revisionId: "revision-1",
    skillId: "skill-rust",
    status: "ACTIVE",
    scope: "PROJECT",
    contentSha256: "a".repeat(64),
    reviewAfter: "2027-02-07T00:00:00Z",
    license: "MIT",
    licenseReviewed: true,
    sourceCheckedAt: "2026-11-09T00:00:00Z",
    reason:
      "the latest persisted revision is past review_after; enqueue a superseding revision",
    supersedesRevisionId: "revision-0",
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
    mocks.listAgenticSkills.mockReset().mockResolvedValue(registry());
    mocks.getSkillRefreshStatus.mockReset().mockResolvedValue(refreshStatus());
    mocks.getAgenticSkillPolicy.mockReset().mockResolvedValue({
      policy: {
        revision: 1,
        schema: "factory.skill_policy.v1",
        allowedLicenses: [],
        deniedLicenses: [],
        allowedSections: [
          "purpose",
          "bestPractices",
          "antiPatterns",
          "securityNotes",
          "deprecations",
          "verification",
        ],
        allowedProvenance: ["OFFICIAL_DOCUMENTATION"],
        bounds: {
          maxPurposeChars: 4000,
          maxSectionEntries: 32,
          maxEntryChars: 1000,
          maxSourceRefs: 16,
          maxContentBytes: 65536,
          maxFreshnessDays: 366,
        },
        createdAt: "2026-12-23T00:00:00Z",
      },
    });
    mocks.updateAgenticSkillPolicy.mockReset();
    mocks.activateAgenticSkill.mockReset().mockResolvedValue(baseRevision);
    mocks.runSkillRefresh.mockReset().mockResolvedValue({
      report: {
        startedAt: "2026-11-09T00:00:00Z",
        finishedAt: "2026-11-09T00:00:01Z",
        checked: 1,
        projectsChecked: 0,
        projectsSkipped: 0,
        projectTotal: 0,
        queued: [],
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
    expect(
      screen.getByText("https://context7.com/chronotope/chrono"),
    ).toBeDefined();
    expect(screen.getByText(/NOASSERTION · UNREVIEWED/)).toBeDefined();
    expect(screen.getByText(/Review after/)).toBeDefined();
    expect(screen.getByText("initial revision")).toBeDefined();
    expect(screen.getByText("rust")).toBeDefined();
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
    expect(screen.getAllByText("STALE").length).toBeGreaterThan(0);
    expect(screen.getByText(/Library: chrono/)).toBeDefined();
  });

  it("shows an honest state when gaps are not exposed", async () => {
    mocks.listAgenticSkills.mockResolvedValue({
      revisions: [entry()],
      skillGaps: null,
      knowledgeGaps: null,
      refreshRequests: [],
    } as unknown as AgenticSkillRegistryResponse);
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
    mocks.listAgenticSkills.mockResolvedValue(
      registry([entry({}, { uses: verifiedUses(1) })]),
    );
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

    mocks.listAgenticSkills.mockResolvedValue(
      registry([
        entry(
          {
            licenseReviewedAt: "2026-11-09T00:00:00Z",
            licenseReviewedBy: "device:operator",
          },
          { uses: verifiedUses(2), licenseReviewed: true },
        ),
      ]),
    );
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
    mocks.listAgenticSkills.mockResolvedValue(
      registry([
        entry(
          { scope: "PROJECT" },
          { uses: verifiedUses(2), licenseReviewed: true },
        ),
      ]),
    );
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

  it("saves an explicit skill policy and activates a reviewed candidate", async () => {
    mocks.listAgenticSkills.mockResolvedValue(
      registry([
        entry(
          {
            status: "CANDIDATE",
            license: "MIT",
            licenseReviewedAt: "2026-11-09T00:00:00Z",
            licenseReviewedBy: "local-owner",
          },
          { licenseReviewed: true },
        ),
      ]),
    );
    mocks.updateAgenticSkillPolicy.mockResolvedValue({
      policy: {
        revision: 2,
        schema: "factory.skill_policy.v1",
        allowedLicenses: ["MIT", "Apache-2.0"],
        deniedLicenses: [],
        allowedSections: ["purpose", "bestPractices"],
        allowedProvenance: ["OFFICIAL_DOCUMENTATION"],
        bounds: {
          maxPurposeChars: 4000,
          maxSectionEntries: 32,
          maxEntryChars: 1000,
          maxSourceRefs: 16,
          maxContentBytes: 65536,
          maxFreshnessDays: 366,
        },
        createdAt: "2026-12-25T00:00:00Z",
      },
    });
    renderSkills();
    await screen.findByText("context7-chrono");
    await userEvent.type(
      screen.getByLabelText("Allowed licenses"),
      "MIT, Apache-2.0",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Save skill policy revision" }),
    );
    expect(mocks.updateAgenticSkillPolicy).toHaveBeenCalledWith({
      expected_revision: 1,
      allowed_licenses: ["MIT", "Apache-2.0"],
      denied_licenses: [],
    });
    expect(
      await screen.findByText("Skill policy revision 2 saved."),
    ).toBeDefined();
    await userEvent.click(
      screen.getByRole("button", { name: "Activate skill revision" }),
    );
    expect(mocks.activateAgenticSkill).toHaveBeenCalledWith("revision-1", {
      confirm: true,
    });
    expect(
      await screen.findByText("The skill revision is active."),
    ).toBeDefined();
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

  it("shows supersession without a decorative revision refresh action", async () => {
    mocks.listAgenticSkills.mockResolvedValue(
      registry([
        entry(
          {
            revisionId: "revision-2",
            supersedesRevisionId: "revision-1",
            reviewAfter: "2026-11-01T00:00:00Z",
          },
          { stale: true },
        ),
      ]),
    );
    renderSkills();
    await screen.findByText("context7-chrono");
    expect(screen.getByText("revision-1")).toBeDefined();
    expect(screen.getByText("Weekly review due")).toBeDefined();
    expect(
      screen.queryByRole("button", { name: "Refresh revision" }),
    ).toBeNull();
    expect(
      screen.queryByText(/Creating a superseding revision is not exposed/),
    ).toBeNull();
  });

  it("shows due and blocked technology packs and runs a refresh pass", async () => {
    mocks.getSkillRefreshStatus.mockResolvedValue(
      refreshStatus({
        due: 1,
        blocked: 1,
        packs: [
          pack(),
          pack({
            technology: "legacy-tool",
            state: "STALE",
            blocking: true,
            revisionId: null,
            skillId: null,
            status: null,
            scope: null,
            contentSha256: null,
            reviewAfter: null,
            license: null,
            licenseReviewed: false,
            supersedesRevisionId: null,
            reason: "no persisted revision or legacy catalog entry exists",
          }),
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
        queued: ["rust"],
        refreshed: [],
        due: ["rust"],
        blocked: ["legacy-tool"],
        failed: [],
        ok: true,
      },
    });
    renderSkills();
    expect((await screen.findAllByText("rust")).length).toBeGreaterThan(0);
    expect(screen.getByText("REFRESHABLE")).toBeDefined();
    expect(screen.getAllByText("STALE").length).toBeGreaterThan(0);
    expect(screen.getByText(/MIT · REVIEWED/)).toBeDefined();
    expect(screen.getByText("revision-0")).toBeDefined();
    expect(
      screen.getByText("no persisted revision or legacy catalog entry exists"),
    ).toBeDefined();
    await userEvent.click(
      screen.getByRole("button", { name: "Run refresh pass" }),
    );
    expect(mocks.runSkillRefresh).toHaveBeenCalled();
    expect(
      await screen.findByText("Refresh pass complete: 1 queued, 1 blocked."),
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

  it("shows expired, revoked and source-only pack reasons honestly", async () => {
    mocks.listAgenticSkills.mockResolvedValue(
      registry([
        entry(
          { expiresAt: "2026-10-01T00:00:00Z" },
          { expired: true, stale: true },
        ),
      ]),
    );
    mocks.getSkillRefreshStatus.mockResolvedValue(
      refreshStatus({
        blocked: 1,
        packs: [
          pack({
            technology: "angular",
            state: "STALE",
            blocking: true,
            reason:
              "the frozen legacy catalog entry is source-availability-only; content review is required",
          }),
        ],
      }),
    );
    renderSkills();
    expect(
      await screen.findByText(
        "the frozen legacy catalog entry is source-availability-only; content review is required",
      ),
    ).toBeDefined();
    expect(screen.getAllByText("Expiry").length).toBeGreaterThan(0);
  });
});
