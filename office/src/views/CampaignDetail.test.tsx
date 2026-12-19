import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import {
  Link,
  MemoryRouter,
  Route,
  Routes,
  useLocation,
} from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  Action,
  CampaignAuthorization,
  CampaignDetail as CampaignDetailData,
} from "../coreApi";
import { rolesFixture } from "../test/agentRolesFixture";
import {
  runtimeHandoffsFixture,
  runtimeStatusFixture,
  runtimeSupervisionFixture,
} from "../test/agentRuntimeFixture";
import { CampaignDetail } from "./CampaignDetail";

const mocks = vi.hoisted(() => ({
  getCampaignDetail: vi.fn(),
  listActions: vi.fn(),
  listProjects: vi.fn(),
  listLeadRequests: vi.fn(),
  listProviderSessions: vi.fn(),
  listDelegations: vi.fn(),
  getGate: vi.fn(),
  getCandidateReceipts: vi.fn(),
  getLeadRequest: vi.fn(),
  cancelCampaign: vi.fn(),
  getCampaignProgress: vi.fn(),
  resolveCampaignProgressHold: vi.fn(),
  getCandidateDiff: vi.fn(),
  getProjectGitHub: vi.fn(),
  getCandidateDelivery: vi.fn(),
  getCampaignStageTelemetry: vi.fn(),
  getCampaignAgentRuntime: vi.fn(),
  listCampaignAgentHandoffs: vi.fn(),
  getCampaignAgentSupervision: vi.fn(),
  listAgentRoles: vi.fn(),
  getAgenticPlan: vi.fn(),
  prepareCampaignAgentRuntime: vi.fn(),
  getCampaignAgentHandoff: vi.fn(),
  replayCampaignAgentHandoff: vi.fn(),
  cancelCampaignAgentHandoff: vi.fn(),
  decideCampaignAgentSupervision: vi.fn(),
  listToolGrants: vi.fn(),
  listToolRequests: vi.fn(),
  listToolOwnerRequests: vi.fn(),
  revokeToolGrant: vi.fn(),
  decideToolOwnerRequest: vi.fn(),
}));

vi.mock("../coreApi", () => ({
  coreApi: mocks,
  CoreApiError: class CoreApiError extends Error {},
}));

const action: Action = {
  id: "a1",
  project_id: "p1",
  objective: "Modernize the Campaign workspace.",
  provider: "opencode",
  model: "deepseek-v4.1-flash",
  risk: "R0",
  status: "AUTHORIZED",
  objective_sha256: "objective",
  created_at: "2026-10-27T10:00:00Z",
  spec_sha256: "spec",
  spec: {
    schema_version: 1,
    project_id: "p1",
    repository: "/tmp/project",
    base_commit: "0123456789abcdef",
    objective: "Modernize the Campaign workspace.",
    objective_sha256: "objective",
    provider: "opencode",
    model: "deepseek-v4.1-flash",
    allowed_paths: ["src"],
    checks: [],
  },
};

const v2Authorization: CampaignAuthorization = {
  campaignId: "c1",
  authorizationId: "authorization-1",
  riskClass: "R0",
  executionMode: "TRUSTED_LOCAL_PROVIDER",
  actor: "Wave 3 fixture owner",
  rationale: "Fixture-only V2 authorization evidence.",
  authorizedPaths: [],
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
      diagnoseAfterStagnantCheckpoints: 2,
      escalateAfterUnsuccessfulReplans: 1,
      observationTimeoutSecs: 300,
    },
  },
  legacy: null,
  createdAt: "2026-10-29T10:00:00Z",
};

const legacyAuthorization: CampaignAuthorization = {
  ...v2Authorization,
  authorizationId: "legacy-authorization-1",
  schemaVersion: 1,
  policy: null,
  legacy: {
    maxAttempts: 2,
    maxSessions: 4,
    maxTurns: 6,
    maxInputTokens: 40000,
    maxOutputTokens: 12000,
    maxCostMicros: 500000,
    deadlineSecs: 600,
  },
  createdAt: "2026-10-27T10:00:00Z",
};

const detail: CampaignDetailData = {
  campaign: {
    id: "c1",
    action_id: "a1",
    status: "AUTHORIZED",
    created_at: "2026-10-27T10:00:00Z",
  },
  authorization: null,
  tasks: [],
  runs: [],
  attempts: [],
  candidates: [],
  events: [],
};

const detailB: CampaignDetailData = {
  ...detail,
  campaign: { ...detail.campaign, id: "c2" },
};

function LocationProbe() {
  const location = useLocation();
  return <output data-testid="location">{location.search}</output>;
}

function renderCampaign(path = "/campaigns/c1", withSwitcher = false) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route
          path="/campaigns/:campaignId"
          element={
            <>
              <CampaignDetail />
              {withSwitcher && (
                <Link to="/campaigns/c2?tab=agentRuntime">Switch Campaign</Link>
              )}
              <LocationProbe />
            </>
          }
        />
      </Routes>
    </MemoryRouter>,
  );
}

describe("CampaignDetail", () => {
  beforeEach(() => {
    mocks.getCampaignDetail.mockReset().mockResolvedValue(detail);
    mocks.listActions.mockReset().mockResolvedValue([action]);
    mocks.listProjects.mockReset().mockResolvedValue([
      {
        id: "p1",
        repository: "/tmp/project",
        base_commit: "0123456789abcdef",
        created_at: "2026-10-27T09:00:00Z",
      },
    ]);
    mocks.listLeadRequests.mockReset().mockResolvedValue([]);
    mocks.listProviderSessions.mockReset().mockResolvedValue([]);
    mocks.listDelegations.mockReset().mockResolvedValue([]);
    mocks.getGate.mockReset();
    mocks.getCandidateReceipts.mockReset();
    mocks.getLeadRequest.mockReset();
    mocks.cancelCampaign.mockReset();
    mocks.getCampaignProgress
      .mockReset()
      .mockImplementation(async (id: string) => ({
        campaignId: id,
        state: null,
        openHolds: [],
      }));
    mocks.resolveCampaignProgressHold.mockReset();
    mocks.getCandidateDiff.mockReset();
    mocks.getCandidateDelivery.mockReset().mockResolvedValue({
      campaignId: "c1",
      candidateId: "candidate-1",
      candidateSha: "b".repeat(40),
      projectId: "p1",
      riskClass: "R0",
      gateOutcome: null,
      gateRevision: null,
      policy: null,
      binding: null,
      projection: {
        policy: null,
        attempts: [],
        decisions: [],
        checkReceipts: [],
        postMergeChecks: [],
        incidents: [],
        reverts: [],
        issueReceipts: [],
      },
      pullRequest: null,
      checks: null,
      protection: null,
      eligibility: null,
      liveError: null,
    });
    mocks.getProjectGitHub.mockReset().mockResolvedValue({
      binding: null,
      sync_state: null,
    });
    mocks.getCampaignStageTelemetry.mockReset().mockRejectedValue(
      Object.assign(new Error("stage telemetry route unavailable"), {
        status: 404,
      }),
    );
    mocks.getCampaignAgentRuntime
      .mockReset()
      .mockResolvedValue(runtimeStatusFixture);
    mocks.listCampaignAgentHandoffs
      .mockReset()
      .mockResolvedValue({ handoffs: runtimeHandoffsFixture });
    mocks.getCampaignAgentSupervision
      .mockReset()
      .mockResolvedValue(runtimeSupervisionFixture);
    mocks.listAgentRoles.mockReset().mockResolvedValue({ roles: rolesFixture });
    mocks.getAgenticPlan.mockReset().mockResolvedValue({ graph: null });
    mocks.prepareCampaignAgentRuntime.mockReset();
    mocks.getCampaignAgentHandoff.mockReset();
    mocks.replayCampaignAgentHandoff.mockReset();
    mocks.cancelCampaignAgentHandoff.mockReset();
    mocks.decideCampaignAgentSupervision.mockReset();
    mocks.listToolGrants.mockReset().mockResolvedValue({ grants: [] });
    mocks.listToolRequests.mockReset().mockResolvedValue({ requests: [] });
    mocks.listToolOwnerRequests.mockReset().mockResolvedValue({ requests: [] });
    mocks.revokeToolGrant.mockReset();
    mocks.decideToolOwnerRequest.mockReset();
  });

  it("opens the Overview tab by default and separates lifecycle facts", async () => {
    renderCampaign();
    await screen.findByRole("heading", {
      name: "Modernize the Campaign workspace.",
    });
    expect(
      screen
        .getByRole("tab", { name: "Overview" })
        .getAttribute("aria-selected"),
    ).toBe("true");
    expect(screen.getByTestId("workflow-projection")).toBeDefined();
    expect(screen.getByText("Authorization not recorded")).toBeDefined();
    expect(screen.getByText(/Latest Gate:/)).toBeDefined();
  });

  it("deep-links tabs and keeps the selected tab in the URL", async () => {
    renderCampaign("/campaigns/c1?tab=workgraph");
    await screen.findByRole("heading", { name: "WorkGraph (0 units)" });
    expect(
      screen
        .getByRole("tab", { name: /WorkGraph/ })
        .getAttribute("aria-selected"),
    ).toBe("true");
    await userEvent.click(
      screen.getByRole("tab", { name: "Usage & authorization" }),
    );
    expect(
      screen.getByRole("heading", {
        name: "Authorization and observed usage",
      }),
    ).toBeDefined();
    expect(screen.getByTestId("location").textContent).toBe("?tab=budget");
  });

  it("opens the Agent runtime tab from the Campaign URL", async () => {
    renderCampaign("/campaigns/c1?tab=agentRuntime");
    expect(
      await screen.findByRole("heading", { name: "Agent runtime" }),
    ).toBeDefined();
    expect(
      screen
        .getByRole("tab", { name: "Agent runtime" })
        .getAttribute("aria-selected"),
    ).toBe("true");
    expect(screen.getByRole("heading", { name: "Frozen facts" })).toBeDefined();
    expect(
      screen.getByRole("heading", { name: "Handoff ledger" }),
    ).toBeDefined();
    expect(screen.getByTestId("location").textContent).toBe(
      "?tab=agentRuntime",
    );
    expect(mocks.getCampaignAgentRuntime).toHaveBeenCalledWith("c1");
  });

  it("drops an open prepare confirmation when the Campaign changes", async () => {
    const user = userEvent.setup();
    mocks.getCampaignDetail.mockImplementation((id: string) =>
      Promise.resolve(id === "c2" ? detailB : detail),
    );
    mocks.getCampaignAgentRuntime.mockResolvedValue({
      ...runtimeStatusFixture,
      openHandoffCount: 0,
    });
    mocks.listCampaignAgentHandoffs.mockResolvedValue({ handoffs: [] });
    renderCampaign("/campaigns/c1?tab=agentRuntime", true);
    await screen.findByRole("heading", { name: "Agent runtime" });
    const prepare = await screen.findByRole("button", {
      name: "Prepare role runtime",
    });
    await user.click(prepare);
    expect(screen.getByText("Campaign: c1")).toBeDefined();
    await user.click(screen.getByRole("link", { name: "Switch Campaign" }));
    await waitFor(() =>
      expect(mocks.getCampaignAgentRuntime).toHaveBeenLastCalledWith("c2"),
    );
    expect(
      screen.queryByRole("heading", {
        name: "Prepare this Campaign through its role runtime?",
      }),
    ).toBeNull();
    expect(screen.queryByText("Campaign: c1")).toBeNull();
    expect(mocks.prepareCampaignAgentRuntime).not.toHaveBeenCalled();
  });

  it("deep-links and preserves the selected WorkGraph unit", async () => {
    mocks.getCampaignDetail.mockResolvedValue({
      ...detail,
      tasks: [
        {
          task_id: "task-a",
          campaign_id: "c1",
          request_id: "lead-1",
          unit_id: "unit-a",
          sequence: 0,
          status: "SUCCEEDED",
          base_commit: "a".repeat(40),
          depends_on: [],
          run_id: "run-1",
          attempt_id: "attempt-1",
          candidate_id: "candidate-1",
          candidate_commit: "b".repeat(40),
          candidate_tree: "c".repeat(40),
          updated_at: "2026-10-27T10:00:00Z",
        },
        {
          task_id: "task-b",
          campaign_id: "c1",
          request_id: "lead-1",
          unit_id: "unit-b",
          sequence: 1,
          status: "PENDING",
          base_commit: "a".repeat(40),
          depends_on: ["unit-a"],
          run_id: null,
          attempt_id: null,
          candidate_id: null,
          candidate_commit: null,
          candidate_tree: null,
          updated_at: "2026-10-27T10:00:00Z",
        },
      ],
    });
    renderCampaign("/campaigns/c1?tab=workgraph&unit=unit-a");
    await screen.findByTestId("workgraph-inspector");
    expect(screen.getByTestId("location").textContent).toContain("unit=unit-a");
    await userEvent.click(
      screen.getAllByRole("button", { name: "Inspect" })[1],
    );
    await waitFor(() =>
      expect(screen.getByTestId("location").textContent).toBe(
        "?tab=workgraph&unit=unit-b",
      ),
    );
    expect(screen.getByTestId("workgraph-inspector")).toBeDefined();
  });

  it("mounts the bounded file diff and real PR inspection in the Candidates tab", async () => {
    const candidate = {
      id: "candidate-1",
      attempt_id: "attempt-1",
      action_spec_sha256: "spec",
      commit_sha: "b".repeat(40),
      tree_sha: "c".repeat(40),
      implementer_id: "worker-1",
      created_at: "2026-10-27T10:00:00Z",
      final_source: "MODEL_FINAL",
    };
    mocks.getCampaignDetail.mockResolvedValue({
      ...detail,
      runs: [
        {
          id: "run-1",
          campaign_id: "c1",
          status: "SUCCEEDED",
          created_at: "2026-10-27T10:00:00Z",
        },
      ],
      attempts: [
        {
          id: "attempt-1",
          run_id: "run-1",
          status: "SUCCEEDED",
          created_at: "2026-10-27T10:00:00Z",
        },
      ],
      candidates: [candidate],
    });
    mocks.getCandidateDiff.mockResolvedValue({
      candidate_id: candidate.id,
      candidate: {
        id: candidate.id,
        attempt_id: candidate.attempt_id,
        action_spec_sha256: candidate.action_spec_sha256,
        commit_sha: candidate.commit_sha,
        tree_sha: candidate.tree_sha,
        implementer_id: candidate.implementer_id,
        created_at: candidate.created_at,
        integration: false,
        lineage: [],
      },
      gate: null,
      project_id: "p1",
      campaign_id: "c1",
      commit_sha: candidate.commit_sha,
      tree_sha: candidate.tree_sha,
      base_commit: "a".repeat(40),
      base_tree_sha: "d".repeat(40),
      changed_paths: ["src/main.rs"],
      changed_paths_truncated: false,
      diff_stat: "1 file changed, 1 insertion(+)",
      files: [
        {
          path: "src/main.rs",
          status: "MODIFIED",
          oldMode: "100644",
          newMode: "100644",
          additions: 1,
          deletions: 0,
          binary: false,
          omitted: null,
          patch: "diff --git a/src/main.rs b/src/main.rs\n+fn changed() {}\n",
          patchTruncated: false,
          patchBytes: 60,
        },
      ],
      returned_files: 1,
      files_truncated: false,
      total_additions: 1,
      total_deletions: 0,
      patch_bytes: 60,
      patch_truncated: false,
      source: "Core read-only Git file diff",
    });
    renderCampaign("/campaigns/c1?tab=candidates");
    await screen.findByTestId("candidate-diff");
    expect(screen.getByTestId("candidate-pr")).toBeDefined();
    expect(screen.getByText(/not bound to a GitHub repository/)).toBeDefined();
  });

  it("renders the V2 policy operations and progress without legacy joins crashing", async () => {
    mocks.getCampaignDetail.mockResolvedValue({
      ...detail,
      authorization: v2Authorization,
    });
    renderCampaign("/campaigns/c1?tab=budget");
    await screen.findByRole("heading", {
      name: "Authorization and observed usage",
    });
    expect(screen.getByText("Schema version")).toBeDefined();
    expect(screen.getByText("policy-1")).toBeDefined();
    expect(screen.getByText("envelope-1")).toBeDefined();
    expect(screen.queryByText("Model request timeout")).toBeNull();
    expect(screen.queryByText("Technical operation limits (V2)")).toBeNull();
    expect(screen.queryByText("Max generation tokens")).toBeNull();
    expect(screen.getByText("Progress supervision")).toBeDefined();
    expect(
      screen.getByText("Diagnose after stagnant checkpoints"),
    ).toBeDefined();
    expect(screen.queryByText("Historical V1 cap evidence")).toBeNull();
    expect(screen.getAllByText("none").length).toBeGreaterThanOrEqual(2);
  });

  it("does not expose historical V1 productivity caps", async () => {
    mocks.getCampaignDetail.mockResolvedValue({
      ...detail,
      authorization: legacyAuthorization,
    });
    renderCampaign("/campaigns/c1?tab=budget");
    await screen.findByRole("heading", {
      name: "Authorization and observed usage",
    });
    expect(screen.queryByText("Historical V1 cap evidence")).toBeNull();
    expect(screen.queryByText("Max turns (V1)")).toBeNull();
    expect(screen.queryByText("Technical operation limits (V2)")).toBeNull();
  });

  it("does not call join on missing V2 arrays or synthesize a missing policy", async () => {
    mocks.getCampaignDetail.mockResolvedValue({
      ...detail,
      authorization: {
        ...v2Authorization,
        authorizedPaths: undefined as unknown as string[],
        allowedTools: undefined as unknown as string[],
        policy: null,
      },
    });
    renderCampaign("/campaigns/c1?tab=budget");
    await screen.findByRole("heading", {
      name: "Authorization and observed usage",
    });
    expect(
      screen.getByText(
        "This V2 authorization does not contain its execution policy. Core data is incomplete; Office will not invent operation limits.",
      ),
    ).toBeDefined();
    expect(screen.getAllByText("none").length).toBeGreaterThanOrEqual(2);
  });

  it("renders deterministic progress holds and resolves only with an explicit reason", async () => {
    const hold = {
      holdId: "hold-1",
      campaignId: "c1",
      workItemId: "unit-1",
      state: "DIAGNOSE",
      reason:
        "deterministic progress supervision: stagnant=2 unsuccessfulReplans=1",
      checkpointId: "checkpoint-2",
      createdAt: "2026-12-18T10:00:00Z",
      resolvedAt: null,
      resolution: null,
      resolvedBy: null,
    };
    mocks.getCampaignProgress.mockResolvedValue({
      campaignId: "c1",
      state: {
        schemaVersion: 1,
        workItems: {
          "unit-1": {
            workItemId: "unit-1",
            stagnantCheckpoints: 2,
            unsuccessfulReplans: 1,
            verifiedAdvances: 0,
            lastSequence: 4,
          },
        },
      },
      openHolds: [hold],
    });
    mocks.resolveCampaignProgressHold.mockResolvedValue({
      ...hold,
      resolvedAt: "2026-12-18T10:05:00Z",
      resolution: "CANCELLED",
      resolvedBy: "device:operator",
    });
    renderCampaign();
    await screen.findByRole("heading", { name: "Progress holds" });
    expect(
      screen.getByText(
        /deterministic progress supervision: stagnant=2 unsuccessfulReplans=1/,
      ),
    ).toBeDefined();
    expect(
      screen.getByText(
        "unit-1: 2 stagnant, 1 unsuccessful replans, 0 verified advances",
      ),
    ).toBeDefined();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Resolve hold" }));
    expect(
      screen.getByText(
        "A resolution reason of up to 2000 characters is required.",
      ),
    ).toBeDefined();
    expect(mocks.resolveCampaignProgressHold).not.toHaveBeenCalled();
    await user.selectOptions(screen.getByLabelText("Resolution"), "CANCELLED");
    await user.type(
      screen.getByLabelText("Resolution reason"),
      "keep blocked until scope is clarified",
    );
    await user.click(screen.getByRole("button", { name: "Resolve hold" }));
    await waitFor(() =>
      expect(mocks.resolveCampaignProgressHold).toHaveBeenCalledWith(
        "c1",
        "unit-1",
        {
          resolution: "CANCELLED",
          reason: "keep blocked until scope is clarified",
        },
      ),
    );
  });

  it("keeps the Campaign loaded when the progress projection is unavailable", async () => {
    mocks.getCampaignProgress.mockRejectedValue(new Error("progress offline"));
    renderCampaign();
    await screen.findByRole("heading", { name: "Operating picture" });
    expect(
      screen.getByText(
        "Progress state is unavailable. The Campaign view remains loaded without hold data.",
      ),
    ).toBeDefined();
  });
});
