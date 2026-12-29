import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  type CampaignAuthorization,
  CoreApiError,
  type EnvironmentStateView,
  type FrozenLeadPlanRecord,
  type IntakeRequestProjection,
  type LeadAssessmentView,
  type LeadPlanProposalView,
  type ParticipantPlanReadinessView,
  type PlanningReadinessView,
  type PlanReviewRecord,
  type SpecCheck,
} from "../coreApi";
import { I18nProvider, type Locale } from "../i18n";
import { RequestWorkspace } from "./RequestWorkspace";

const mocks = vi.hoisted(() => ({
  getIntakeRequest: vi.fn(),
  assessIntakeRequest: vi.fn(),
  approveIntakeRequest: vi.fn(),
  messageIntakeRequest: vi.fn(),
  cancelIntakeRequest: vi.fn(),
  repairCampaign: vi.fn(),
  getRequestTrace: vi.fn(),
  getAgenticSpec: vi.fn(),
  getAgenticOpenSpec: vi.fn(),
  archiveAgenticOpenSpec: vi.fn(),
  getIntakeFundingReadiness: vi.fn(),
  getPlanSummary: vi.fn(),
  savePlanSummary: vi.fn(),
  listLeadQuestions: vi.fn(),
  askLeadQuestion: vi.fn(),
  answerLeadQuestion: vi.fn(),
  runPlanConsistencyReview: vi.fn(),
  getPlanConsistencyReview: vi.fn(),
}));

vi.mock("../coreApi", () => ({
  coreApi: mocks,
  CoreApiError: class CoreApiError extends Error {
    readonly status: number;
    readonly code: string | null;
    readonly reason: string | null;
    readonly body: unknown;
    constructor(status: number, message: string, body?: unknown) {
      super(message);
      this.name = "CoreApiError";
      this.status = status;
      this.body = body ?? null;
      const record =
        typeof body === "object" && body !== null
          ? (body as Record<string, unknown>)
          : null;
      this.code =
        record && typeof record.code === "string" ? record.code : null;
      const authorization =
        record && typeof record.authorization === "object"
          ? (record.authorization as Record<string, unknown>)
          : null;
      this.reason =
        authorization && typeof authorization.reason === "string"
          ? authorization.reason
          : this.code;
    }
  },
  newIdempotencyKey: () => "message-key",
}));

const check: SpecCheck = {
  id: "test",
  kind: "test",
  description: "Run the test suite",
  command: ["cargo", "test"],
  expectExit: 0,
  timeoutSecs: 120,
};

const assessment: LeadAssessmentView = {
  schemaRevision: 1,
  projectId: "project-1",
  actionId: "action-1",
  requestId: "lead-1",
  evidenceRefs: ["src/api.rs"],
  intent: "Add a supported export endpoint",
  complexity: "moderate",
  effortEstimate: {
    status: "estimated",
    unit: "person-hours",
    minPersonHours: 2,
    maxPersonHours: 4,
    assumptions: ["Existing API remains stable"],
    unknownReason: "",
  },
  knowledgeGaps: ["No compatibility test was supplied"],
  changeImpact: ["Adds a new endpoint"],
  validationNeeds: ["Integration test"],
  assumptions: ["Tests run in CI"],
  uncertainty: ["Export format details"],
  suggestedNextAction: "Freeze the proposed plan",
};

const proposal: LeadPlanProposalView = {
  projectId: "project-1",
  actionId: "action-1",
  baseRevision: "base-revision",
  projectConfigHash: "config-hash",
  objective: "Add a CSV export endpoint",
  class: "feature",
  assumptions: ["API stays backward compatible"],
  risks: ["Large report payloads"],
  acceptanceCriteria: [check],
  negativeCases: [],
  qualityProfile: {
    requiredKinds: ["build", "test", "functional", "negative"],
    requiredTags: [],
  },
  riskClass: "R0",
  budget: { maxAttempts: 2, timeoutSecs: 300 },
  route: {
    provider: "opencode",
    model: "deepseek-v4.1-flash",
    mode: "build",
  },
  maxRepairCycles: 1,
  maxWallClockSecs: 600,
  maxParallel: 1,
  maxSessions: 2,
  workUnits: [
    {
      id: "unit-1",
      kind: "implement",
      description: "Implement the endpoint",
      dependsOn: [],
      allowedPaths: ["src"],
      capabilities: ["repository-edit"],
      acceptanceCriteria: [check],
      negativeCases: [],
    },
  ],
};

const plan: FrozenLeadPlanRecord = {
  id: "plan-1",
  request_id: "lead-1",
  proposal_id: "proposal-1",
  plan_hash: "plan-hash",
  config_hash: "config-hash",
  delegation_hash: "delegation-hash",
  created_at: "2026-10-27T10:02:00Z",
};

const readyParticipantPlan: ParticipantPlanReadinessView = {
  required: true,
  present: true,
  ready: true,
  workGraphState: "PLANNED",
  reviewerCount: 5,
  requiredReviewerCount: 5,
  reviewerRoles: [
    "FUNCTIONAL",
    "ARCHITECTURE",
    "CODE_QUALITY",
    "SECURITY",
    "TESTING",
  ],
  requiredRoles: [
    "FUNCTIONAL",
    "ARCHITECTURE",
    "CODE_QUALITY",
    "SECURITY",
    "TESTING",
  ],
  missingRoles: [],
  unexpectedRoles: [],
  missingAssignments: [],
  graphStale: false,
  problems: [],
};

const readyPlanning: PlanningReadinessView = {
  lane: "FORMAL_SPEC",
  artifacts: [],
  review: null,
  reviewCurrent: false,
  reviewRevision: null,
  workflow: null,
  missingArtifacts: [],
  participantPlan: readyParticipantPlan,
  reviewStatus: "AUTO_APPROVED",
  reviewApproved: true,
  materialsReady: true,
  ready: true,
  startReady: true,
};

const pendingReview: PlanReviewRecord = {
  id: "review-pending",
  requestId: "request-1",
  planRevision: 1,
  planSha256: "a".repeat(64),
  status: "PENDING",
  principalId: "core:planning",
  rationale: "Owner decision required.",
  points: 0,
  reviewedAt: "2026-11-08T12:00:00Z",
};

function makeProjection(
  overrides: Partial<IntakeRequestProjection> = {},
): IntakeRequestProjection {
  return {
    id: "request-1",
    projectId: "project-1",
    objective: "Add a CSV export endpoint",
    state: "AWAITING_APPROVAL",
    stateDetail: "Frozen plan ready for explicit start",
    profile: {
      id: "profile-1",
      revisionId: "revision-1",
      revision: 3,
      name: "Balanced",
      contentHash: "profile-hash",
    },
    actionId: "action-1",
    delegationId: "delegation-1",
    leadRequestId: "lead-1",
    campaignId: null,
    authorization: { required: true, available: true, reason: null },
    assessment,
    proposal,
    plan,
    planning: readyPlanning,
    participantPlan: readyParticipantPlan,
    specifications: [],
    campaign: null,
    messages: [
      {
        id: "message-1",
        role: "operator",
        body: "Keep the API backward compatible.",
        createdAt: "2026-10-27T10:01:00Z",
      },
    ],
    createdAt: "2026-10-27T10:00:00Z",
    updatedAt: "2026-10-27T10:05:00Z",
    ...overrides,
  };
}

const awaiting = makeProjection();

function renderRequest(locale?: Locale) {
  const content = (
    <MemoryRouter initialEntries={["/requests/request-1"]}>
      <Routes>
        <Route path="/requests/:requestId" element={<RequestWorkspace />} />
        <Route path="/" element={<div>Home probe</div>} />
      </Routes>
    </MemoryRouter>
  );
  return render(
    locale ? (
      <I18nProvider initialLocale={locale}>{content}</I18nProvider>
    ) : (
      content
    ),
  );
}

describe("RequestWorkspace", () => {
  beforeEach(() => {
    mocks.getIntakeRequest.mockReset().mockResolvedValue(awaiting);
    mocks.assessIntakeRequest.mockReset().mockResolvedValue(awaiting);
    mocks.approveIntakeRequest.mockReset().mockResolvedValue(awaiting);
    mocks.messageIntakeRequest.mockReset().mockResolvedValue(awaiting);
    mocks.cancelIntakeRequest.mockReset().mockResolvedValue(awaiting);
    mocks.getAgenticSpec.mockReset().mockResolvedValue({
      frozen: null,
      draft: null,
    });
    mocks.getAgenticOpenSpec
      .mockReset()
      .mockRejectedValue(
        new CoreApiError(
          404,
          "no OpenSpec projection exists for this request",
          { code: "OPENSPEC_NOT_FOUND" },
        ),
      );
    mocks.archiveAgenticOpenSpec.mockReset();
    mocks.getIntakeFundingReadiness
      .mockReset()
      .mockRejectedValue(new CoreApiError(404, "not found"));
    mocks.getPlanSummary.mockReset().mockResolvedValue(null);
    mocks.savePlanSummary.mockReset();
    mocks.listLeadQuestions.mockReset().mockResolvedValue([]);
    mocks.askLeadQuestion.mockReset();
    mocks.answerLeadQuestion.mockReset();
    mocks.runPlanConsistencyReview.mockReset();
    mocks.getPlanConsistencyReview.mockReset();
    mocks.getRequestTrace.mockReset().mockResolvedValue({
      requestId: "request-1",
      run: null,
      trace: null,
      events: [],
      steps: [],
      alerts: [],
      terminal: false,
      eventLimit: 200,
      truncated: false,
      stepLimit: 500,
      stepsTruncated: false,
      replayError: null,
    });
    mocks.repairCampaign.mockReset().mockResolvedValue({
      requestId: "repair-1",
      projectId: "project-1",
      candidateId: "candidate-1",
      baseCommit: "c".repeat(40),
      profileId: "profile-1",
      grantDelegationId: "delegation-1",
      replayed: false,
    });
  });

  it("runs requests without manual assessment or approval controls", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        state: "AWAITING_APPROVAL",
      }),
    );
    renderRequest();
    expect(
      await screen.findByText(
        /The Lead is assessing, planning and starting this request/,
      ),
    ).toBeDefined();
    expect(screen.queryByRole("button", { name: "Run assessment" })).toBeNull();
    expect(
      screen.queryByRole("button", { name: "Approve frozen plan and start" }),
    ).toBeNull();
    expect(screen.queryByText("Subscription plan confirmation")).toBeNull();
  });
  it("renders the request workspace in Spanish and preserves machine identifiers", async () => {
    renderRequest("es");
    await screen.findByRole("heading", { name: "Evaluación" });
    expect(screen.getByRole("heading", { name: "Plan" })).toBeDefined();
    expect(screen.getByText("Pendiente de aprobación")).toBeDefined();
    expect(
      screen.getByText(
        /El Lead está evaluando, planificando e iniciando esta solicitud/,
      ),
    ).toBeDefined();
    expect(
      screen.queryByRole("button", {
        name: "Aprobar el plan congelado e iniciar",
      }),
    ).toBeNull();
    expect(
      screen.getByRole("heading", { name: "Detalles de la solicitud" }),
    ).toBeDefined();
    expect(screen.getAllByText("plan-hash").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Congelado").length).toBeGreaterThan(0);
    expect(screen.getByText("Unidades de trabajo")).toBeDefined();
  });
  it("renders the assessment, frozen plan, authorization state and messages", async () => {
    renderRequest();
    await screen.findByRole("heading", {
      name: "Add a CSV export endpoint",
    });
    expect(screen.getByText(/Add a supported export endpoint/)).toBeDefined();
    expect(screen.getAllByText("Frozen").length).toBeGreaterThan(0);
    expect(screen.getAllByText("plan-hash").length).toBeGreaterThan(0);
    expect(screen.queryByText("Not frozen")).toBeNull();
    expect(screen.getByText(/Authorization required/)).toBeDefined();
    expect(screen.getByText("Keep the API backward compatible.")).toBeDefined();
    expect(screen.queryByRole("link", { name: /Open Campaign/ })).toBeNull();
  });

  it("shows an incomplete plan-preparation callout without manual approval controls", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        planning: {
          ...readyPlanning,
          missingArtifacts: ["PLAN", "WORKGRAPH"],
          ready: false,
          participantPlan: {
            ...readyParticipantPlan,
            present: false,
            ready: false,
            reviewerCount: 0,
            reviewerRoles: [],
            missingRoles: readyParticipantPlan.requiredRoles,
            missingAssignments: readyParticipantPlan.requiredRoles,
          },
        },
      }),
    );
    renderRequest();
    expect(
      await screen.findByText("Plan preparation in progress"),
    ).toBeDefined();
    expect(
      screen.getByText("Missing artifacts: PLAN, WORKGRAPH."),
    ).toBeDefined();
    expect(
      screen.getByText(/participant plan is not recorded yet/i),
    ).toBeDefined();
    expect(
      screen.queryByRole("button", { name: "Approve frozen plan and start" }),
    ).toBeNull();
    expect(
      screen.getByText(/Autopilot owns these deterministic steps/),
    ).toBeDefined();
  });
  it("shows autopilot preparation freshness without a routine Director handoff", async () => {
    const missingEnvironment: EnvironmentStateView = {
      required: true,
      status: "MISSING",
      plan: null,
      planId: null,
      planSha256: null,
      planRevision: null,
      conventions: null,
      reviews: [],
      leadApproval: null,
      spec: null,
      specSha256: null,
      builder: { descriptor: null, receipt: null },
      licenseInventory: null,
      blockers: [],
    };
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        environment: missingEnvironment,
        planning: {
          ...readyPlanning,
          missingArtifacts: ["PLAN", "WORKGRAPH"],
          materialsReady: false,
          ready: false,
          participantPlan: {
            ...readyParticipantPlan,
            present: false,
            ready: false,
            reviewerCount: 0,
            reviewerRoles: [],
            missingRoles: readyParticipantPlan.requiredRoles,
            missingAssignments: readyParticipantPlan.requiredRoles,
          },
        },
      }),
    );
    renderRequest();

    expect(
      await screen.findByText("Plan preparation in progress"),
    ).toBeDefined();
    expect(screen.getByText("Environment plan: Missing.")).toBeDefined();
    expect(
      screen.getByText(/Autopilot owns these deterministic steps/),
    ).toBeDefined();
    expect(
      screen.queryByRole("link", { name: /Open Director plan review/ }),
    ).toBeNull();
  });

  it("does not claim automatic preparation for a BLOCKED Core request with missing artifacts", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        state: "BLOCKED",
        stateDetail:
          "autopilot: intake conflict PLAN_ARTIFACTS_REQUIRED: required planning artifacts are missing",
        planning: {
          ...readyPlanning,
          missingArtifacts: [
            "PLAN",
            "STACK",
            "ARCHITECTURE",
            "DOCUMENTATION",
            "SKILL",
            "DOD",
            "WORKGRAPH",
            "SPEC",
            "OPENSPEC",
          ],
          materialsReady: false,
          ready: false,
          reviewStatus: null,
          reviewApproved: false,
          startReady: false,
        },
      }),
    );
    renderRequest();

    expect(await screen.findByText("Plan preparation stopped")).toBeDefined();
    expect(screen.queryByText("Plan preparation in progress")).toBeNull();
    expect(screen.queryByText(/Core is preparing/)).toBeNull();
    expect(screen.queryByText(/refreshes automatically/)).toBeNull();
    expect(screen.getByText(/PLAN, STACK/)).toBeDefined();
    expect(screen.getByRole("button", { name: "Retry now" })).toBeDefined();
  });

  it("hands a ready pending review to the owner without pretending it is still preparing", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        planning: {
          ...readyPlanning,
          review: pendingReview,
          reviewCurrent: true,
          reviewRevision: 1,
          reviewStatus: "PENDING",
          reviewApproved: false,
          ready: false,
          startReady: false,
        },
      }),
    );
    renderRequest();

    expect(await screen.findByText("Plan review incomplete")).toBeDefined();
    expect(
      screen.getByText(
        /Core has finished the planning materials and is waiting for the owner plan decision/,
      ),
    ).toBeDefined();
    expect(
      screen.getByRole("link", { name: /Open Director plan review/ }),
    ).toBeDefined();
    expect(
      screen.queryByText(/Autopilot owns these deterministic steps/),
    ).toBeNull();
  });

  it("resumes a stopped owner wait on focus", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        planning: {
          ...readyPlanning,
          review: pendingReview,
          reviewCurrent: true,
          reviewRevision: 1,
          reviewStatus: "PENDING",
          reviewApproved: false,
          ready: false,
          startReady: false,
        },
      }),
    );
    renderRequest();
    expect(await screen.findByText("Plan review incomplete")).toBeDefined();
    mocks.getIntakeRequest.mockClear();

    await act(async () => {
      window.dispatchEvent(new Event("focus"));
      await Promise.resolve();
    });

    await waitFor(() =>
      expect(mocks.getIntakeRequest).toHaveBeenCalledTimes(1),
    );
  });

  it("keeps a pending review with missing materials in preparation", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        planning: {
          ...readyPlanning,
          missingArtifacts: ["STACK"],
          materialsReady: false,
          reviewStatus: "PENDING",
          reviewApproved: false,
          ready: false,
        },
      }),
    );
    renderRequest();
    expect(
      await screen.findByText("Plan preparation in progress"),
    ).toBeDefined();
    expect(
      screen.getByText(/Autopilot owns these deterministic steps/),
    ).toBeDefined();
    expect(
      screen.queryByText(
        /Core has finished the planning materials and is waiting for the owner plan decision/,
      ),
    ).toBeNull();
    expect(
      screen.queryByRole("link", { name: /Open Director plan review/ }),
    ).toBeNull();
  });

  it("explains a participant plan mismatch without manual approval controls", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        planning: {
          ...readyPlanning,
          ready: false,
          participantPlan: {
            ...readyParticipantPlan,
            ready: false,
            reviewerCount: 1,
            reviewerRoles: ["FUNCTIONAL"],
            missingRoles: [
              "ARCHITECTURE",
              "CODE_QUALITY",
              "SECURITY",
              "TESTING",
            ],
            missingAssignments: [
              "ARCHITECTURE",
              "CODE_QUALITY",
              "SECURITY",
              "TESTING",
            ],
            problems: [
              "the participant plan requires 1 reviewer(s); the frozen plan requires 5",
            ],
          },
        },
      }),
    );
    renderRequest();
    expect(
      await screen.findByText(
        /does not match the frozen reviewer plan: ARCHITECTURE, CODE_QUALITY, SECURITY, TESTING/,
      ),
    ).toBeDefined();
    expect(
      screen.queryByRole("button", { name: "Approve frozen plan and start" }),
    ).toBeNull();
  });
  it("shows a pending owner plan review without manual approval controls", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        planning: {
          ...readyPlanning,
          review: pendingReview,
          reviewCurrent: true,
          reviewRevision: 1,
          ready: false,
          reviewStatus: "PENDING",
          reviewApproved: false,
          materialsReady: true,
          startReady: false,
        },
      }),
    );
    renderRequest();
    expect(
      await screen.findByText(/waiting for the owner plan decision/i),
    ).toBeDefined();
    expect(
      screen
        .getByRole("link", { name: /Open Director plan review/ })
        .getAttribute("href"),
    ).toBe("/director?request=request-1");
    expect(
      screen.queryByRole("button", { name: "Approve frozen plan and start" }),
    ).toBeNull();
  });
  it("explains an unavailable authorization without manual approval controls", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        authorization: {
          required: true,
          available: false,
          reason: "No executable implementer route is configured.",
        },
      }),
    );
    renderRequest();
    expect(
      (
        await screen.findAllByText(
          /No executable implementer route is configured/,
        )
      ).length,
    ).toBeGreaterThan(0);
    expect(
      screen.queryByRole("button", { name: "Approve frozen plan and start" }),
    ).toBeNull();
  });
  it("records a durable pre-freeze operator message", async () => {
    const preFreeze = makeProjection({
      state: "PLAN_READY",
      plan: null,
      messages: [],
    });
    const withMessage = makeProjection({
      state: "PLAN_READY",
      plan: null,
      messages: [
        {
          id: "message-2",
          role: "operator",
          body: "Please add a negative test.",
          createdAt: "2026-10-27T10:06:00Z",
        },
      ],
    });
    mocks.getIntakeRequest
      .mockResolvedValueOnce(preFreeze)
      .mockResolvedValue(withMessage);
    renderRequest();
    await screen.findByLabelText("Message the Factory");
    await userEvent.type(
      screen.getByLabelText("Message the Factory"),
      "Please add a negative test.",
    );
    await userEvent.click(screen.getByRole("button", { name: "Send message" }));
    await waitFor(() =>
      expect(mocks.messageIntakeRequest).toHaveBeenCalledWith("request-1", {
        body: "Please add a negative test.",
        idempotency_key: "message-key",
      }),
    );
    expect(
      await screen.findByText("Please add a negative test."),
    ).toBeDefined();
    expect(
      (screen.getByLabelText("Message the Factory") as HTMLTextAreaElement)
        .value,
    ).toBe("");
  });

  it("starts one follow-up from a completed request and exposes the created request", async () => {
    const completed = makeProjection({
      state: "COMPLETED",
      stateDetail: "Quality Gate recorded ACCEPTED for the exact candidate.",
    });
    const followUp = makeProjection({
      id: "request-2",
      state: "SUBMITTED",
      parentRequestId: "request-1",
      plan: null,
      assessment: null,
      proposal: null,
      messages: [],
    });
    const completedWithFollowUp = makeProjection({
      state: "COMPLETED",
      followUpRequest: followUp,
    });
    mocks.getIntakeRequest
      .mockResolvedValueOnce(completed)
      .mockResolvedValue(completedWithFollowUp);
    mocks.messageIntakeRequest.mockResolvedValue(completedWithFollowUp);
    renderRequest();
    await screen.findByLabelText("Start a follow-up request");
    await userEvent.type(
      screen.getByLabelText("Start a follow-up request"),
      "Add the CSV export follow-up.",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Start follow-up" }),
    );
    await waitFor(() =>
      expect(mocks.messageIntakeRequest).toHaveBeenCalledWith("request-1", {
        body: "Add the CSV export follow-up.",
        idempotency_key: "message-key",
      }),
    );
    expect(
      await screen.findByText(/Core created the follow-up request with state/),
    ).toBeDefined();
    expect(
      screen.getByRole("link", { name: "Open follow-up" }).getAttribute("href"),
    ).toBe("/requests/request-2");
    expect(screen.queryByLabelText("Start a follow-up request")).toBeNull();
  });

  it("does not offer a follow-up on a withdrawn terminal request", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        state: "CANCELLED",
        authorization: {
          required: false,
          available: false,
          reason: "INTAKE_WITHDRAWN",
        },
      }),
    );
    renderRequest();
    await screen.findByText("Keep the API backward compatible.");
    expect(screen.queryByLabelText("Start a follow-up request")).toBeNull();
  });

  it("explains a follow-up policy refusal in English", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({ state: "COMPLETED" }),
    );
    mocks.messageIntakeRequest.mockRejectedValue(
      new CoreApiError(409, "policy no longer matches", {
        code: "FOLLOW_UP_EXECUTION_POLICY_REQUIRED",
        error: "policy no longer matches",
      }),
    );
    renderRequest();
    await screen.findByLabelText("Start a follow-up request");
    await userEvent.type(
      screen.getByLabelText("Start a follow-up request"),
      "Continue with a new objective.",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Start follow-up" }),
    );
    expect(
      await screen.findByText(/parent owner-confirmed execution policy/),
    ).toBeDefined();
    expect(screen.getByRole("alert")).toBeDefined();
    expect(screen.getByLabelText("Start a follow-up request")).toBeDefined();
  });

  it("explains a follow-up policy refusal in Spanish", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({ state: "COMPLETED" }),
    );
    mocks.messageIntakeRequest.mockRejectedValue(
      new CoreApiError(409, "policy no longer matches", {
        code: "FOLLOW_UP_EXECUTION_POLICY_REQUIRED",
        error: "policy no longer matches",
      }),
    );
    renderRequest("es");
    await screen.findByLabelText("Iniciar una solicitud de seguimiento");
    await userEvent.type(
      screen.getByLabelText("Iniciar una solicitud de seguimiento"),
      "Continúa con un nuevo objetivo.",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Iniciar seguimiento" }),
    );
    expect(
      await screen.findByText(
        /política de ejecución confirmada por el propietario/,
      ),
    ).toBeDefined();
    expect(screen.getByRole("alert")).toBeDefined();
  });

  it("explains a follow-up principal mismatch in English", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({ state: "COMPLETED" }),
    );
    mocks.messageIntakeRequest.mockRejectedValue(
      new CoreApiError(409, "principal mismatch", {
        code: "FOLLOW_UP_POLICY_PRINCIPAL_MISMATCH",
        error: "principal mismatch",
      }),
    );
    renderRequest();
    await screen.findByLabelText("Start a follow-up request");
    await userEvent.type(
      screen.getByLabelText("Start a follow-up request"),
      "Continue with another principal.",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Start follow-up" }),
    );
    expect(
      await screen.findByText(
        /only the principal that confirmed the parent execution policy/,
      ),
    ).toBeDefined();
    expect(screen.getByRole("alert")).toBeDefined();
    expect(screen.getByLabelText("Start a follow-up request")).toBeDefined();
  });

  it("explains a follow-up principal mismatch in Spanish", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({ state: "COMPLETED" }),
    );
    mocks.messageIntakeRequest.mockRejectedValue(
      new CoreApiError(409, "principal mismatch", {
        code: "FOLLOW_UP_POLICY_PRINCIPAL_MISMATCH",
        error: "principal mismatch",
      }),
    );
    renderRequest("es");
    await screen.findByLabelText("Iniciar una solicitud de seguimiento");
    await userEvent.type(
      screen.getByLabelText("Iniciar una solicitud de seguimiento"),
      "Continúa con otro principal.",
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Iniciar seguimiento" }),
    );
    expect(
      await screen.findByText(
        /solo el principal que confirmó la política de ejecución del padre/,
      ),
    ).toBeDefined();
    expect(screen.getByRole("alert")).toBeDefined();
    expect(
      screen.getByLabelText("Iniciar una solicitud de seguimiento"),
    ).toBeDefined();
  });

  it("shows the parent thread on a follow-up request", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        id: "request-2",
        state: "SUBMITTED",
        parentRequestId: "request-1",
        plan: null,
        assessment: null,
        proposal: null,
      }),
    );
    const { container } = renderRequest();
    expect(await screen.findByText(/Follow-up from/)).toBeDefined();
    const parentLink = container.querySelector('a[href="/requests/request-1"]');
    expect(parentLink).not.toBeNull();
    expect(parentLink?.textContent).toContain("request-");
  });

  it("starts a bounded repair from the exact rejected candidate after confirmation", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        campaignId: "campaign-1",
        campaignStatus: "AUTHORIZED",
        gateOutcome: "REPAIR_REQUIRED",
      }),
    );
    renderRequest();
    await screen.findByText("Keep the API backward compatible.");
    await userEvent.click(
      screen.getByRole("button", { name: "Repair this candidate…" }),
    );
    await userEvent.type(
      screen.getByLabelText("Operator context for the repair"),
      "Fix the date validator and keep the public API stable.",
    );
    await userEvent.click(
      screen.getByRole("checkbox", {
        name: /I confirm the exact candidate/,
      }),
    );
    await userEvent.click(screen.getByRole("button", { name: "Start repair" }));
    expect(mocks.repairCampaign).toHaveBeenCalledWith("campaign-1", {
      confirm: true,
      reason: "Fix the date validator and keep the public API stable.",
    });
  });

  it("starts an in-place V3 Repairer attempt from the exact rejected candidate", async () => {
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        campaignId: "campaign-1",
        campaignStatus: "AUTHORIZED",
        gateOutcome: "REPAIR_REQUIRED",
      }),
    );
    renderRequest();
    await screen.findByText("Keep the API backward compatible.");
    await userEvent.click(
      screen.getByRole("button", { name: "Repair this candidate…" }),
    );
    await userEvent.selectOptions(
      screen.getByLabelText("Repair route"),
      "in_place",
    );
    await userEvent.type(
      screen.getByLabelText("Operator context for the repair"),
      "Fix the exact frozen check in place.",
    );
    await userEvent.click(
      screen.getByRole("checkbox", {
        name: /I confirm the exact rejected candidate, the bounded RepairPacket scope/,
      }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Start in-place V3 repair" }),
    );
    expect(mocks.repairCampaign).toHaveBeenCalledWith("campaign-1", {
      confirm: true,
      reason: "Fix the exact frozen check in place.",
      inPlace: true,
    });
    expect(
      await screen.findByText(
        "The in-place Repairer V3 Attempt was scheduled for the rejected candidate.",
      ),
    ).toBeDefined();
  });

  it("does not accept amendments through the message composer after freeze", async () => {
    renderRequest();
    await screen.findByText("Keep the API backward compatible.");
    expect(screen.queryByLabelText("Message the Factory")).toBeNull();
    expect(screen.getByText(/The executable plan is frozen/)).toBeDefined();
  });

  it("surfaces the authoritative Campaign when cancellation is fenced", async () => {
    mocks.cancelIntakeRequest.mockRejectedValue(
      new CoreApiError(409, "lead request already started", {
        code: "LEAD_ALREADY_STARTED",
        campaign_id: "campaign-9",
        campaign_status: "AUTHORIZED",
      }),
    );
    renderRequest();
    await screen.findByText("Keep the API backward compatible.");
    await userEvent.click(
      screen.getByRole("button", { name: "Cancel this request…" }),
    );
    await userEvent.type(screen.getByLabelText("Cancellation reason"), "stop");
    await userEvent.click(
      screen.getByRole("button", { name: "Confirm cancellation" }),
    );
    expect(await screen.findByText(/A Campaign already started/)).toBeDefined();
    expect(
      screen.getByRole("link", { name: "Open Campaign" }).getAttribute("href"),
    ).toBe("/campaigns/campaign-9");
  });

  it("keeps the last projection and shows offline state when a refresh fails", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      mocks.getIntakeRequest
        .mockResolvedValueOnce(
          makeProjection({
            state: "SUBMITTED",
            stateDetail: null,
            assessment: null,
            proposal: null,
            plan: null,
          }),
        )
        .mockRejectedValue(new Error("Core unreachable"));
      renderRequest();
      await screen.findByText("Keep the API backward compatible.");
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5100);
      });
      expect(
        await screen.findByText(
          /Core could not be refreshed: Core unreachable/,
        ),
      ).toBeDefined();
      expect(
        screen.getByText("Keep the API backward compatible."),
      ).toBeDefined();
      expect(screen.getByRole("button", { name: "Retry now" })).toBeDefined();
    } finally {
      vi.useRealTimers();
    }
  });
  it("distinguishes a missing request from a generic load failure", async () => {
    mocks.getIntakeRequest.mockRejectedValue(
      new CoreApiError(404, "intake request not found"),
    );
    renderRequest();
    expect(await screen.findByText("Request not found")).toBeDefined();
    expect(
      screen.getByRole("link", { name: "Back to Home" }).getAttribute("href"),
    ).toBe("/");
  });

  it("renders the camelCase V2 authorization risk and route", async () => {
    const authorization: CampaignAuthorization = {
      campaignId: "campaign-1",
      authorizationId: "authorization-1",
      riskClass: "R0",
      executionMode: "TRUSTED_LOCAL_PROVIDER",
      actor: "fixture-owner",
      rationale: "Fixture V2 authorization.",
      authorizedPaths: ["src"],
      provider: "opencode-go",
      model: "deepseek-v4.1-flash",
      providerMode: "build",
      delegationId: "delegation-1",
      allowedTools: [],
      schemaVersion: 2,
      policy: {
        policyId: "policy-1",
        authorizationId: "authorization-1",
        monetaryEnvelopeId: "envelope-1",
        scopeSha256: "a".repeat(64),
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
      },
      legacy: null,
      createdAt: "2026-10-29T10:00:00Z",
    };
    mocks.getIntakeRequest.mockResolvedValue(
      makeProjection({
        campaignId: "campaign-1",
        campaign: {
          campaign: {
            id: "campaign-1",
            action_id: "action-1",
            status: "AUTHORIZED",
            created_at: "2026-10-29T10:00:00Z",
          },
          authorization,
          tasks: [],
          runs: [],
          attempts: [],
          candidates: [],
          events: [],
        },
      }),
    );
    renderRequest();
    expect(
      await screen.findByText(
        "R0 · TRUSTED_LOCAL_PROVIDER · opencode-go/deepseek-v4.1-flash",
      ),
    ).toBeDefined();
    expect(screen.queryByText(/undefined/)).toBeNull();
  });

  it("renders the Lead plan summary in plain language", async () => {
    mocks.getPlanSummary.mockResolvedValue({
      schemaVersion: 1,
      requestId: "lead-1",
      what: "Deliver the CSV export endpoint",
      changes: ["Add the exporter module"],
      toolsToInstall: ["ripgrep"],
      verificationSummary: "2 proposal checks defined",
      riskSummary: "Local API changes only",
      externalEffects: ["open_pr"],
      budgetSummary: "within charter revision 1",
      questions: [],
      digest: "e".repeat(64),
    });
    renderRequest();

    expect(
      await screen.findByText("Deliver the CSV export endpoint"),
    ).toBeTruthy();
    expect(screen.getByText("Add the exporter module")).toBeTruthy();
    expect(screen.getByText("ripgrep")).toBeTruthy();
    expect(screen.getByText("2 proposal checks defined")).toBeTruthy();
    expect(screen.getByText("Local API changes only")).toBeTruthy();
    expect(screen.getByText("within charter revision 1")).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "Prepare plan summary" }),
    ).toBeNull();
  });

  it("prepares a plan summary from the proposal and reloads it", async () => {
    mocks.getPlanSummary.mockResolvedValueOnce(null).mockResolvedValueOnce({
      schemaVersion: 1,
      requestId: "lead-1",
      what: "Delivered summary objective",
      changes: ["Add the exporter module"],
      toolsToInstall: [],
      verificationSummary: "1 proposal checks defined",
      riskSummary: "Large report payloads",
      externalEffects: ["open_pr"],
      budgetSummary: "within charter",
      questions: [],
      digest: "f".repeat(64),
    });
    const user = userEvent.setup();
    renderRequest();

    const prepare = await screen.findByRole("button", {
      name: "Prepare plan summary",
    });
    await user.click(prepare);
    await waitFor(() =>
      expect(mocks.savePlanSummary).toHaveBeenCalledWith("request-1", {
        what: "Add a CSV export endpoint",
        changes: ["Implement the endpoint"],
        tools_to_install: [],
        verification_summary: "1 proposal checks defined",
        risk_summary: "Large report payloads",
        external_effects: ["open_pr"],
      }),
    );
    expect(await screen.findByText("Delivered summary objective")).toBeTruthy();
    expect(screen.getByText("Add the exporter module")).toBeTruthy();
    expect(screen.getByText("Plan summary saved.")).toBeTruthy();
    expect(mocks.getPlanSummary).toHaveBeenCalledTimes(2);
  });

  it("validates and submits a free-text Lead question answer", async () => {
    const asked = {
      questionId: "question-1",
      kind: "FREE_TEXT" as const,
      prompt: "Which database should the export target?",
      options: [],
      required: true,
      status: "ASKED" as const,
      answer: null,
    };
    const answered = {
      ...asked,
      status: "ANSWERED" as const,
      answer: "Postgres",
    };
    mocks.listLeadQuestions
      .mockResolvedValueOnce([asked])
      .mockResolvedValue([answered]);
    mocks.answerLeadQuestion.mockResolvedValue(answered);
    const user = userEvent.setup();
    renderRequest();

    expect(
      await screen.findByText("Which database should the export target?"),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Submit answer" }));
    expect(mocks.answerLeadQuestion).not.toHaveBeenCalled();
    expect(
      await screen.findByText("Enter an answer before submitting."),
    ).toBeTruthy();
    await user.type(screen.getByLabelText("Your answer"), "Postgres");
    await user.click(screen.getByRole("button", { name: "Submit answer" }));
    await waitFor(() =>
      expect(mocks.answerLeadQuestion).toHaveBeenCalledWith(
        "request-1",
        "question-1",
        "Postgres",
      ),
    );
    expect(await screen.findByText("Your answer: Postgres")).toBeTruthy();
    expect(screen.getByText("Answer saved.")).toBeTruthy();
    expect(screen.getByText("Answered")).toBeTruthy();
  });

  it("submits a choice Lead question answer", async () => {
    const asked = {
      questionId: "question-2",
      kind: "CHOICE" as const,
      prompt: "Which merge strategy?",
      options: ["squash", "merge"],
      required: true,
      status: "ASKED" as const,
      answer: null,
    };
    const answered = {
      ...asked,
      status: "ANSWERED" as const,
      answer: "squash",
    };
    mocks.listLeadQuestions
      .mockResolvedValueOnce([asked])
      .mockResolvedValue([answered]);
    mocks.answerLeadQuestion.mockResolvedValue(answered);
    const user = userEvent.setup();
    renderRequest();

    expect(await screen.findByText("Which merge strategy?")).toBeTruthy();
    await user.selectOptions(screen.getByLabelText("Your answer"), "squash");
    await user.click(screen.getByRole("button", { name: "Submit answer" }));
    await waitFor(() =>
      expect(mocks.answerLeadQuestion).toHaveBeenCalledWith(
        "request-1",
        "question-2",
        "squash",
      ),
    );
    expect(await screen.findByText("Your answer: squash")).toBeTruthy();
  });

  it("keeps the request usable when Lead endpoints fail", async () => {
    mocks.getPlanSummary.mockRejectedValue(
      new CoreApiError(500, "plan summary unavailable"),
    );
    mocks.listLeadQuestions.mockRejectedValue(
      new CoreApiError(500, "questions unavailable"),
    );
    renderRequest();

    expect(await screen.findByText("plan summary unavailable")).toBeTruthy();
    expect(screen.getByText("questions unavailable")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Next step" })).toBeTruthy();
  });

  it("runs the Planner consistency review from the request projection and shows findings", async () => {
    const user = userEvent.setup();
    const consistencyReview = {
      schemaVersion: 1,
      id: "consistency-1",
      requestId: "request-1",
      planRevision: 1,
      planSha256: "a".repeat(64),
      objectiveSha256: "b".repeat(64),
      summaryDigest: "c".repeat(64),
      status: "COMPLETED" as const,
      verdict: "CHANGES_REQUIRED" as const,
      findings: [
        {
          id: "F-1",
          severity: "BLOCKING" as const,
          category: "SUMMARY_MISMATCH" as const,
          message: "The summary omits the negative verification case.",
          evidenceRefs: ["plan-summary:verification"],
        },
      ],
      blockingCount: 1,
      summary: "One blocking consistency finding.",
      role: "planner" as const,
      routeRevision: 2,
      provider: "fixture",
      model: "planner-model",
      modelRequestSha256: "d".repeat(64),
      modelCallId: "call-1",
      inputDigest: "e".repeat(64),
      createdAt: "2026-12-23T00:00:00Z",
      digest: "f".repeat(64),
    };
    const projection = makeProjection({
      planning: {
        ...readyPlanning,
        consistencyReview,
        consistencyReviewCurrent: true,
        consistencyRequiresOwner: true,
        consistencyBlockingCount: 1,
        consistencyStatus: "COMPLETED",
        consistencyVerdict: "CHANGES_REQUIRED",
        reviewApproved: false,
        ready: false,
      },
    });
    mocks.getIntakeRequest.mockResolvedValue(projection);
    mocks.runPlanConsistencyReview.mockResolvedValue({
      review: consistencyReview,
      reviewRecorded: true,
      planReview: pendingReview,
    });
    renderRequest();
    const panel = await screen.findByTestId("plan-consistency-panel");
    expect(panel.textContent).toContain("Planner plan consistency review");
    expect(panel.textContent).toContain("One blocking consistency finding.");
    expect(panel.textContent).toContain(
      "The summary omits the negative verification case.",
    );
    expect(panel.textContent).toContain("Blocking");
    expect(panel.textContent).toContain("f".repeat(64));
    await user.click(
      screen.getByRole("button", { name: "Run Planner consistency review" }),
    );
    await waitFor(() =>
      expect(mocks.runPlanConsistencyReview).toHaveBeenCalledWith("request-1"),
    );
    expect(
      await screen.findByText("Planner consistency review recorded."),
    ).toBeDefined();
  });
});
