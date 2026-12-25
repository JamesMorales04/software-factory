import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AgenticKnowledgeResponse,
  AgenticKnowledgeRevisionEntry,
  SkillRevision,
} from "../coreApi";
import { I18nProvider } from "../i18n";
import { KnowledgePanel } from "./KnowledgePanel";

const mocks = vi.hoisted(() => ({
  getAgenticKnowledge: vi.fn(),
  researchAgenticKnowledge: vi.fn(),
  authorAgenticSkill: vi.fn(),
  recordAgenticSkillUse: vi.fn(),
  reviewAgenticSkillLicense: vi.fn(),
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

const skill: SkillRevision = {
  revisionId: "revision-1",
  skillId: "skill-1",
  name: "context7-chrono",
  description: "Time-zone safe export guidance.",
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

const knowledgeGaps = [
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

const skillGaps = [
  {
    id: "sgap-1",
    projectId: "project-1",
    requestId: "request-1",
    workUnitId: "unit-1",
    role: "implementer",
    capability: "timezone-export",
    library: "chrono",
    reason: "NO_ACTIVE_REVISION" as const,
    candidateRevisionIds: [],
    pinnedLibraries: [],
    createdAt: "2026-11-09T00:00:00Z",
  },
];

const empty: AgenticKnowledgeResponse = {
  pack: null,
  revisions: [],
  skillGaps,
  knowledgeGaps,
  inventory: {
    manifests: ["Cargo.toml"],
    libraries: [{ name: "serde", version: "1", manifest: "Cargo.toml" }],
    evidenceRefs: ["Cargo.toml"],
  },
};

const revisionEntry: AgenticKnowledgeRevisionEntry = {
  revision: skill,
  stale: false,
  expired: false,
  licenseReviewed: false,
};

const withPack: AgenticKnowledgeResponse = {
  pack: {
    id: "pack-1",
    requestId: "request-1",
    projectId: "project-1",
    library: "chrono",
    libraryId: "/chronotope/chrono",
    query: "timezone-aware export",
    packJson: JSON.stringify({
      library: "chrono",
      libraryId: "/chronotope/chrono",
      query: "timezone-aware export",
      sources: [
        {
          title: "Chrono — Context7",
          url: "https://context7.com/chronotope/chrono",
          kind: "CONTEXT7_MCP",
          snippet: "Use Utc::now().to_rfc3339().",
          reputation: "High",
          benchmarkScore: 77.3,
        },
      ],
      packSha256: "b".repeat(64),
      fetchedAt: "2026-11-09T00:00:00Z",
    }),
    packSha256: "b".repeat(64),
    provider: "CONTEXT7_MCP",
    sourceUrl: "https://context7.com/chronotope/chrono",
    fetchedAt: "2026-11-09T00:00:00Z",
    createdAt: "2026-11-09T00:00:00Z",
  },
  revisions: [revisionEntry],
  skillGaps: [],
  knowledgeGaps: [],
  inventory: empty.inventory,
};

function renderPanel() {
  return render(
    <I18nProvider initialLocale="en">
      <MemoryRouter>
        <KnowledgePanel requestId="request-1" />
      </MemoryRouter>
    </I18nProvider>,
  );
}

describe("KnowledgePanel", () => {
  beforeEach(() => {
    mocks.getAgenticKnowledge.mockReset().mockResolvedValue(empty);
    mocks.researchAgenticKnowledge.mockReset().mockResolvedValue({
      gap: {
        library: "chrono",
        query: "timezone-aware export",
        reasons: ["library is absent from known repository manifests"],
        manifestVersion: null,
        evidenceRefs: ["Cargo.toml"],
      },
      pack: withPack.pack,
      inventory: empty.inventory,
    });
    mocks.recordAgenticSkillUse.mockReset().mockResolvedValue({});
    mocks.reviewAgenticSkillLicense.mockReset().mockResolvedValue({});
    mocks.authorAgenticSkill.mockReset().mockResolvedValue({
      revision: {
        ...skill,
        revisionId: "revision-2",
        skillId: "rust",
        capability: "rust",
        status: "CANDIDATE",
        license: "MIT",
      },
    });
  });

  it("shows gaps with reasons, Explorer evidence and researches an evidenced gap", async () => {
    renderPanel();
    expect(await screen.findByText(/Manifests: Cargo.toml/)).toBeDefined();
    expect(
      screen.getByText("library is absent from known repository manifests"),
    ).toBeDefined();
    expect(screen.getByText("NO_ACTIVE_REVISION")).toBeDefined();
    expect(
      screen.queryByText(/Core did not return gap details for this request/),
    ).toBeNull();
    await userEvent.type(screen.getByLabelText("Library"), "chrono");
    await userEvent.type(
      screen.getByLabelText("Documentation query"),
      "timezone-aware export",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Research with Context7" }),
    );
    expect(mocks.researchAgenticKnowledge).toHaveBeenCalledWith(
      "request-1",
      "chrono",
      "timezone-aware export",
    );
    expect(await screen.findByText(/Last KnowledgeGap: chrono/)).toBeDefined();
  });

  it("shows honest gap state when Core does not report gaps", async () => {
    mocks.getAgenticKnowledge.mockResolvedValue({
      ...empty,
      skillGaps: null,
      knowledgeGaps: null,
    } as unknown as AgenticKnowledgeResponse);
    renderPanel();
    expect(
      await screen.findByText(
        "Core did not return gap details for this request.",
      ),
    ).toBeDefined();
  });

  it("shows the KnowledgePack and immutable revision metadata, records use and license review", async () => {
    mocks.getAgenticKnowledge.mockResolvedValue(withPack);
    renderPanel();
    expect(await screen.findByText("Chrono — Context7")).toBeDefined();
    expect(screen.getByText(/Use Utc::now/)).toBeDefined();
    expect(screen.getByText("revision-1")).toBeDefined();
    expect(screen.getByText("CONTEXT7_MCP:/chronotope/chrono")).toBeDefined();
    expect(screen.getByText(/NOASSERTION · UNREVIEWED/)).toBeDefined();
    expect(
      screen.getByText("https://context7.com/chronotope/chrono"),
    ).toBeDefined();
    expect(
      screen.queryByRole("button", { name: /Adopt for this operation/i }),
    ).toBeNull();
    await userEvent.type(
      screen.getByLabelText("Use evidence"),
      "candidate accepted",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Record successful use" }),
    );
    expect(mocks.recordAgenticSkillUse).toHaveBeenCalledWith("revision-1", {
      request_id: "request-1",
      outcome: "SUCCESS",
      evidence: "candidate accepted",
    });
    await userEvent.type(
      screen.getByLabelText("Reviewed upstream license"),
      "MIT",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Record license review" }),
    );
    expect(mocks.reviewAgenticSkillLicense).toHaveBeenCalledWith(
      "revision-1",
      "MIT",
    );
    const technology = screen.getByLabelText("Skill technology");
    await userEvent.clear(technology);
    await userEvent.type(technology, "rust");
    await userEvent.click(
      screen.getByRole("button", { name: "Author skill with Librarian" }),
    );
    expect(mocks.authorAgenticSkill).toHaveBeenCalledWith("request-1", {
      technology: "rust",
    });
    expect(
      await screen.findByText(/Skill revision revision-2 proposed/),
    ).toBeDefined();
  });

  it("shows supersession, stale and expired revision state", async () => {
    mocks.getAgenticKnowledge.mockResolvedValue({
      ...withPack,
      revisions: [
        {
          revision: {
            ...skill,
            supersedesRevisionId: "revision-0",
            license: "MIT",
            licenseReviewedAt: "2026-11-09T00:00:00Z",
            licenseReviewedBy: "device:operator",
          },
          stale: true,
          expired: true,
          licenseReviewed: true,
        },
      ],
    });
    renderPanel();
    await screen.findByText("Chrono — Context7");
    expect(screen.getByText("revision-0")).toBeDefined();
    expect(screen.getByText(/MIT · REVIEWED/)).toBeDefined();
    expect(screen.getByText(/Weekly review due/)).toBeDefined();
    expect(screen.getByText(/Expiry/)).toBeDefined();
  });

  it("requires evidence before recording a use", async () => {
    mocks.getAgenticKnowledge.mockResolvedValue(withPack);
    renderPanel();
    await screen.findByText("Chrono — Context7");
    await userEvent.click(
      screen.getByRole("button", { name: "Record failed use" }),
    );
    expect(mocks.recordAgenticSkillUse).not.toHaveBeenCalled();
    expect(
      await screen.findByText("Evidence is required to record a skill use."),
    ).toBeDefined();
  });
});
