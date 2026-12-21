// Real Chromium browser test for the full Campaign Detail route.
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { expect, test, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-react";
import { I18nProvider } from "../i18n";
import { rolesFixture } from "../test/agentRolesFixture";
import {
  runtimeHandoffsFixture,
  runtimeStatusFixture,
  runtimeSupervisionFixture,
} from "../test/agentRuntimeFixture";
import { CampaignDetail } from "./CampaignDetail";
import "../styles.css";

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

vi.mock("../coreApi", () => {
  class CoreApiError extends Error {
    readonly status = 500;
    readonly code = null;
    readonly reason = null;
    readonly body = null;
  }
  return { coreApi: mocks, CoreApiError };
});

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

function prepareMocks() {
  mocks.getCampaignDetail.mockResolvedValue({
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
  });
  mocks.listActions.mockResolvedValue([
    {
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
    },
  ]);
  mocks.listProjects.mockResolvedValue([
    {
      id: "p1",
      repository: "/tmp/project",
      base_commit: "0123456789abcdef",
      created_at: "2026-10-27T09:00:00Z",
    },
  ]);
  mocks.listLeadRequests.mockResolvedValue([]);
  mocks.listProviderSessions.mockResolvedValue([]);
  mocks.listDelegations.mockResolvedValue([]);
  mocks.getGate.mockResolvedValue(null);
  mocks.getCandidateReceipts.mockResolvedValue([]);
  mocks.getLeadRequest.mockResolvedValue(null);
  mocks.cancelCampaign.mockResolvedValue(undefined);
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
    resolution: "OPERATOR",
    resolvedBy: "device:operator",
  });
  mocks.getCandidateDiff.mockResolvedValue(null);
  mocks.getCandidateDelivery.mockResolvedValue({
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
  mocks.getProjectGitHub.mockResolvedValue({
    binding: null,
    sync_state: null,
  });
  mocks.getCampaignStageTelemetry.mockRejectedValue(
    Object.assign(new Error("stage telemetry route unavailable"), {
      status: 404,
    }),
  );
  mocks.getCampaignAgentRuntime.mockResolvedValue(runtimeStatusFixture);
  mocks.listCampaignAgentHandoffs.mockResolvedValue({
    handoffs: runtimeHandoffsFixture,
  });
  mocks.getCampaignAgentSupervision.mockResolvedValue(
    runtimeSupervisionFixture,
  );
  mocks.listAgentRoles.mockResolvedValue({ roles: rolesFixture });
  mocks.getAgenticPlan.mockResolvedValue({ graph: null });
  mocks.prepareCampaignAgentRuntime.mockResolvedValue(undefined);
  mocks.getCampaignAgentHandoff.mockResolvedValue(null);
  mocks.replayCampaignAgentHandoff.mockResolvedValue(undefined);
  mocks.cancelCampaignAgentHandoff.mockResolvedValue(undefined);
  mocks.decideCampaignAgentSupervision.mockResolvedValue(undefined);
  mocks.listToolGrants.mockResolvedValue({ grants: [] });
  mocks.listToolRequests.mockResolvedValue({ requests: [] });
  mocks.listToolOwnerRequests.mockResolvedValue({ requests: [] });
  mocks.revokeToolGrant.mockResolvedValue(undefined);
  mocks.decideToolOwnerRequest.mockResolvedValue(undefined);
}

test("renders and resolves a progress hold on the full Campaign page without overflow", async () => {
  prepareMocks();
  await render(
    <I18nProvider initialLocale="en">
      <MemoryRouter initialEntries={["/campaigns/c1"]}>
        <Routes>
          <Route path="/campaigns/:campaignId" element={<CampaignDetail />} />
        </Routes>
      </MemoryRouter>
    </I18nProvider>,
  );

  await expect
    .element(page.getByRole("heading", { name: "Progress holds" }))
    .toBeVisible();
  await expect
    .element(
      page.getByText(
        "unit-1: 2 stagnant, 1 unsuccessful replans, 0 verified advances",
      ),
    )
    .toBeVisible();

  for (const width of [1440, 834, 390, 320]) {
    await page.viewport(width, 900);
    await new Promise((resolve) => requestAnimationFrame(resolve));
    expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(
      window.innerWidth + 1,
    );
    await expect
      .element(page.getByRole("button", { name: "Resolve hold" }))
      .toBeVisible();
  }

  await page.viewport(390, 900);
  await new Promise((resolve) => requestAnimationFrame(resolve));
  await page.getByRole("button", { name: "Resolve hold" }).click();
  await expect
    .element(
      page.getByText(
        "A resolution reason of up to 2000 characters is required.",
      ),
    )
    .toBeVisible();
  expect(mocks.resolveCampaignProgressHold).not.toHaveBeenCalled();

  await page.getByLabelText("Resolution").selectOptions("OPERATOR");
  await page
    .getByLabelText("Resolution reason")
    .fill("verified the blocking checkpoint manually");
  await page.getByRole("button", { name: "Resolve hold" }).click();

  await expect
    .poll(() => mocks.resolveCampaignProgressHold.mock.calls.length)
    .toBe(1);
  expect(mocks.resolveCampaignProgressHold).toHaveBeenCalledWith(
    "c1",
    "unit-1",
    {
      resolution: "OPERATOR",
      reason: "verified the blocking checkpoint manually",
    },
  );
});
