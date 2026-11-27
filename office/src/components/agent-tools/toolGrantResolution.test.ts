import { describe, expect, it } from "vitest";
import type { AgentToolRequestResolution } from "../../generated/agentTools";
import { toolRequestsFixture } from "../../test/toolGrantsFixture";
import { ownerDecisionOutcome } from "./toolGrantResolution";

const request = toolRequestsFixture[1];
const ownerRequest = {
  ownerRequestId: "owner-1",
  requestId: request.requestId,
  campaignId: request.campaignId,
  toolId: request.toolId,
  capabilityClass: request.capabilityClass,
  requestedScope: request.requestedScope,
  policyRevision: request.policyRevision,
  state: "APPROVED",
  decidedBy: "owner:fixture",
  decidedAt: "2026-11-26T10:10:00Z",
  decisionReason: "fixture",
  createdAt: request.createdAt,
  expiresAt: "2026-11-26T10:31:00Z",
};

const grant = {
  grantId: "grant-owner-1",
  attemptId: request.attemptId,
  sessionId: request.sessionId,
  workUnitId: request.workUnitId,
  toolId: "fetch-docs",
  sourceId: "context7",
  capabilityClass: "NETWORK" as const,
  scope: request.requestedScope,
  expiresAt: "2026-11-26T10:30:00Z",
  expiresAtMs: 1_764_159_600_000,
};

function resolution(
  patch: Partial<AgentToolRequestResolution> = {},
): AgentToolRequestResolution {
  return {
    request: {
      ...request,
      state: "RESOLVED",
      reasonCode: "OWNER_APPROVED",
    },
    grant,
    ownerRequest,
    fallbackPermitted: false,
    ...patch,
  };
}

describe("ownerDecisionOutcome", () => {
  it("claims approval and grant issuance only from the response", () => {
    expect(ownerDecisionOutcome(resolution())).toMatchObject({
      approved: true,
      grantReturned: true,
      noticeKey: "toolGrants.owner.approvedGrantNotice",
    });
  });

  it("claims approval without a grant when resolution.grant is null", () => {
    expect(ownerDecisionOutcome(resolution({ grant: null }))).toMatchObject({
      approved: true,
      grantReturned: false,
      noticeKey: "toolGrants.owner.approvedNoGrantNotice",
    });
  });

  it("reports denial and never claims a grant", () => {
    expect(
      ownerDecisionOutcome(
        resolution({
          grant: null,
          request: {
            ...request,
            state: "DENIED",
            reasonCode: "OWNER_DENIED",
          },
          ownerRequest: { ...ownerRequest, state: "DENIED" },
        }),
      ),
    ).toMatchObject({
      denied: true,
      grantReturned: false,
      noticeKey: "toolGrants.owner.deniedNotice",
    });
  });

  it("reports an unrecognized decision without inventing an outcome", () => {
    expect(
      ownerDecisionOutcome(
        resolution({
          grant: null,
          request: { ...request, state: "OWNER_PENDING" },
          ownerRequest: { ...ownerRequest, state: "EXPIRED" },
        }),
      ),
    ).toMatchObject({
      approved: false,
      denied: false,
      grantReturned: false,
      noticeKey: "toolGrants.owner.unknownDecisionNotice",
    });
  });
});
