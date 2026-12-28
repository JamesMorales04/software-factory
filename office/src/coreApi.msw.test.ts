import { HttpResponse, http } from "msw";
import { setupServer } from "msw/node";
import { afterAll, afterEach, beforeAll, describe, expect, it } from "vitest";
import { CoreApiError, coreApi, recordedPlanReview } from "./coreApi";

/**
 * Contract-shaped network tests use MSW at the HTTP boundary instead of
 * stubbing our own module. This keeps the request/response shape close to the
 * real Core while making loading, error and retry paths deterministic.
 */
const server = setupServer(
  http.get("*/core-api/health", () =>
    HttpResponse.json({ healthy: true, version: "contract-test" }),
  ),
);

beforeAll(() => server.listen());
afterEach(() => server.resetHandlers());
afterAll(() => server.close());

describe("Core API network boundary", () => {
  it("decodes the health projection", async () => {
    await expect(coreApi.health()).resolves.toEqual({
      healthy: true,
      version: "contract-test",
    });
  });

  it("surfaces a bounded HTTP failure", async () => {
    server.use(
      http.get("*/core-api/health", () =>
        HttpResponse.json({ error: "unavailable" }, { status: 503 }),
      ),
    );
    await expect(coreApi.health()).rejects.toMatchObject({ status: 503 });
  });

  it("does not expose enrollment, session, cookie or device operations", () => {
    const api = coreApi as Record<string, unknown>;
    for (const name of [
      "getAuthSession",
      "bootstrapOwner",
      "logoutCurrentDevice",
      "logoutAllDevices",
      "createDeviceChallenge",
      "approveDevice",
      "revokeDevice",
      "getAccessOverview",
    ]) {
      expect(api[name]).toBeUndefined();
    }
    expect(api.getAccessStatus).toBeTypeOf("function");
  });

  it("sends mutation requests without a CSRF header", async () => {
    let csrf: string | null = "not-checked";
    server.use(
      http.put("*/core-api/settings/runtime", ({ request }) => {
        csrf = request.headers.get("x-factory-csrf");
        return HttpResponse.json({
          officePort: 8893,
          storage: {
            eventPageSize: 200,
            projectTreePageSize: 500,
            projectRefPageSize: 200,
            traceEventLimit: 200,
            stageTelemetryLimit: 500,
            maxPayloadBytes: 1048576,
            retentionDays: null,
          },
          progress: {
            enabled: true,
            identicalFailureThreshold: 3,
            noDeltaThreshold: 4,
            action: "DIAGNOSE",
          },
          environmentBuilder: {
            defaultPlatform: "x86_64-linux",
            platforms: ["x86_64-linux"],
          },
          updatedAt: "2026-10-27T10:00:00Z",
        });
      }),
    );
    await coreApi.updateRuntimeSettings({
      progress: {
        enabled: true,
        identicalFailureThreshold: 3,
        noDeltaThreshold: 4,
        action: "DIAGNOSE",
      },
    });
    expect(csrf).toBeNull();
  });
});

describe("Project policy API contract", () => {
  it("sends open tokens, qualityProfile object, licensePolicy and empty allow-all allowedPaths", async () => {
    let sent: unknown = null;
    const config = {
      projectId: "project-1",
      revision: 2,
      configHash: "c".repeat(64),
      repository: "/projects/project-1",
      baseCommit: "b".repeat(40),
      allowedPaths: ["."],
      excludedPaths: ["generated"],
      capabilities: ["repository-edit", "browser:playwright"],
      qualityProfile: {
        requiredKinds: ["build", "test", "negative"],
        requiredTags: ["regression"],
      },
      licensePolicy: {
        allowed: ["MIT", "Apache-2.0"],
        denied: ["GPL-3.0-only"],
        allowUnfree: true,
      },
      active: true,
      updatedAt: "2026-12-22T12:00:00Z",
    };
    server.use(
      http.put("*/core-api/projects/:id/config", async ({ request }) => {
        sent = await request.json();
        return HttpResponse.json(config);
      }),
    );
    const result = await coreApi.updateProjectConfig("project-1", {
      expectedRevision: 1,
      allowedPaths: [],
      excludedPaths: ["generated"],
      capabilities: ["repository-edit", "browser:playwright"],
      qualityProfile: {
        requiredKinds: ["build", "test", "negative"],
        requiredTags: ["regression"],
      },
      licensePolicy: {
        allowed: ["MIT", "Apache-2.0"],
        denied: ["GPL-3.0-only"],
        allowUnfree: true,
      },
      active: true,
    });
    expect(sent).toEqual({
      expectedRevision: 1,
      allowedPaths: [],
      excludedPaths: ["generated"],
      capabilities: ["repository-edit", "browser:playwright"],
      qualityProfile: {
        requiredKinds: ["build", "test", "negative"],
        requiredTags: ["regression"],
      },
      licensePolicy: {
        allowed: ["MIT", "Apache-2.0"],
        denied: ["GPL-3.0-only"],
        allowUnfree: true,
      },
      active: true,
    });
    expect(result).toEqual(config);
  });

  it("sends the full planning workflow policy with expectedRevision", async () => {
    let sent: unknown = null;
    const config = {
      projectId: "project-1",
      revision: 4,
      configHash: "e".repeat(64),
      repository: "/projects/project-1",
      baseCommit: "b".repeat(40),
      allowedPaths: ["."],
      excludedPaths: ["generated"],
      capabilities: ["repository-edit"],
      qualityProfile: {
        requiredKinds: ["build", "test"],
        requiredTags: [],
      },
      licensePolicy: {
        allowed: ["MIT"],
        denied: [],
        allowUnfree: false,
      },
      planning: {
        openspecRequired: true,
        requiredArtifacts: ["OPEN_SPEC", "DOD"],
        requiredReviewers: ["FUNCTIONAL", "SECURITY", "OPERABILITY"],
        maxPlanRepairAttempts: 3,
      },
      active: true,
      updatedAt: "2026-12-22T12:00:00Z",
    };
    server.use(
      http.put("*/core-api/projects/:id/config", async ({ request }) => {
        sent = await request.json();
        return HttpResponse.json(config);
      }),
    );
    const result = await coreApi.updateProjectConfig("project-1", {
      expectedRevision: 3,
      allowedPaths: ["."],
      excludedPaths: ["generated"],
      capabilities: ["repository-edit"],
      qualityProfile: {
        requiredKinds: ["build", "test"],
        requiredTags: [],
      },
      licensePolicy: {
        allowed: ["MIT"],
        denied: [],
        allowUnfree: false,
      },
      documentationBaseline: "none",
      platforms: [],
      planning: {
        openspecRequired: true,
        requiredArtifacts: ["OPEN_SPEC", "DOD"],
        requiredReviewers: ["FUNCTIONAL", "SECURITY", "OPERABILITY"],
        maxPlanRepairAttempts: 3,
      },
      active: true,
    });
    expect(sent).toEqual({
      expectedRevision: 3,
      allowedPaths: ["."],
      excludedPaths: ["generated"],
      capabilities: ["repository-edit"],
      qualityProfile: {
        requiredKinds: ["build", "test"],
        requiredTags: [],
      },
      licensePolicy: {
        allowed: ["MIT"],
        denied: [],
        allowUnfree: false,
      },
      documentationBaseline: "none",
      platforms: [],
      planning: {
        openspecRequired: true,
        requiredArtifacts: ["OPEN_SPEC", "DOD"],
        requiredReviewers: ["FUNCTIONAL", "SECURITY", "OPERABILITY"],
        maxPlanRepairAttempts: 3,
      },
      active: true,
    });
    expect(result).toEqual(config);
  });

  it("decodes a project config with object qualityProfile and licensePolicy", async () => {
    const config = {
      projectId: "project-1",
      revision: 3,
      configHash: "d".repeat(64),
      repository: "/projects/project-1",
      baseCommit: "b".repeat(40),
      allowedPaths: ["src"],
      excludedPaths: [],
      capabilities: ["repository-edit"],
      qualityProfile: {
        requiredKinds: ["build", "test", "functional", "negative"],
        requiredTags: ["e2e"],
      },
      licensePolicy: {
        allowed: ["MIT", "Apache-2.0", "BSD-3-Clause"],
        denied: [],
        allowUnfree: false,
      },
      active: true,
      updatedAt: "2026-12-22T12:00:00Z",
    };
    server.use(
      http.get("*/core-api/projects/:id/config", () =>
        HttpResponse.json(config),
      ),
    );
    await expect(coreApi.getProjectConfig("project-1")).resolves.toEqual(
      config,
    );
  });
});

describe("OpenSpec projection API contract", () => {
  const projection = {
    requestId: "request-1",
    changeId: "add-export",
    changePath: "openspec/changes/add-export",
    revision: 2,
    validated: true,
    archived: false,
    artifactContentSha256: "a".repeat(64),
    hashes: {
      proposalSha256: "b".repeat(64),
      specsSha256: "c".repeat(64),
      designSha256: "d".repeat(64),
      tasksSha256: "e".repeat(64),
    },
    manifest: {
      changeId: "add-export",
      revision: 2,
      artifacts: [{ path: "proposal.md", sha256: "b".repeat(64) }],
    },
    files: [
      {
        path: "proposal.md",
        sha256: "b".repeat(64),
        content: "# Proposal\n",
      },
    ],
  };

  it("decodes the read model and sends the exact archive binding", async () => {
    let archiveBody: unknown = null;
    server.use(
      http.get("*/core-api/agentic/requests/:id/openspec", () =>
        HttpResponse.json(projection),
      ),
      http.post(
        "*/core-api/agentic/requests/:id/openspec/archive",
        async ({ request }) => {
          archiveBody = await request.json();
          return HttpResponse.json({
            requestId: "request-1",
            changeId: "add-export",
            revision: 2,
            archivePath: "openspec/changes/archive/add-export",
            archived: true,
            alreadyArchived: false,
            artifactContentSha256: "a".repeat(64),
            hashes: projection.hashes,
          });
        },
      ),
    );

    await expect(coreApi.getAgenticOpenSpec("request-1")).resolves.toEqual(
      projection,
    );
    const outcome = await coreApi.archiveAgenticOpenSpec("request-1", {
      changeId: "add-export",
      revision: 2,
      artifactContentSha256: "a".repeat(64),
    });
    expect(archiveBody).toEqual({
      changeId: "add-export",
      revision: 2,
      artifactContentSha256: "a".repeat(64),
    });
    expect(outcome).toMatchObject({
      archived: true,
      alreadyArchived: false,
      archivePath: "openspec/changes/archive/add-export",
    });
  });

  it("surfaces typed OpenSpec not-found and archive conflict errors", async () => {
    server.use(
      http.get("*/core-api/agentic/requests/:id/openspec", () =>
        HttpResponse.json(
          {
            error: "no OpenSpec projection exists for this request",
            code: "OPENSPEC_NOT_FOUND",
          },
          { status: 404 },
        ),
      ),
      http.post("*/core-api/agentic/requests/:id/openspec/archive", () =>
        HttpResponse.json(
          {
            error:
              "the archive request does not bind the latest validated projection",
            code: "OPENSPEC_ARCHIVE_STALE",
          },
          { status: 409 },
        ),
      ),
    );

    await expect(coreApi.getAgenticOpenSpec("request-1")).rejects.toMatchObject(
      {
        status: 404,
        code: "OPENSPEC_NOT_FOUND",
      },
    );
    await expect(
      coreApi.archiveAgenticOpenSpec("request-1", {
        changeId: "add-export",
        revision: 2,
        artifactContentSha256: "a".repeat(64),
      }),
    ).rejects.toMatchObject({
      status: 409,
      code: "OPENSPEC_ARCHIVE_STALE",
    });
  });
});

/**
 * The shapes below mirror the real success and `review_recorded_error`
 * responses in `native/src/bin/core.rs` at candidate `fd04d83e`. Core records
 * the owner decision before it prepares the environment, so a later failure
 * still reports the recorded decision and the real blocker.
 */
const recordedReview = {
  id: "review-1",
  requestId: "request-1",
  planRevision: 3,
  planSha256: "b".repeat(64),
  status: "OWNER_APPROVED",
  principalId: "operator:owner",
  rationale: "Owner approved the plan.",
  points: 0,
  reviewedAt: "2026-11-15T18:00:00Z",
};

const recordedDecisionFailure = {
  error: "the frozen Lead route is unavailable: provider offline",
  code: "ENVIRONMENT_LEAD_MODEL_UNAVAILABLE",
  review: recordedReview,
  reviewRecorded: true,
  environmentBlocked: false,
  workflow: null,
};

const reviewInput = {
  planRevision: 3,
  planSha256: "b".repeat(64),
  decision: "APPROVE" as const,
  rationale: "Owner approved the plan.",
};

describe("plan-review decision carrier", () => {
  it("decodes reviewRecorded and environmentBlocked from a successful review", async () => {
    server.use(
      http.post("*/core-api/agentic/requests/:id/plan-review", () =>
        HttpResponse.json({
          review: recordedReview,
          reviewRecorded: true,
          environmentBlocked: true,
          workflow: null,
        }),
      ),
    );
    await expect(
      coreApi.reviewAgenticPlan("request-1", reviewInput),
    ).resolves.toMatchObject({
      reviewRecorded: true,
      environmentBlocked: true,
      review: { status: "OWNER_APPROVED" },
    });
  });

  it("preserves a 2xx review that Core did not confirm as recorded", async () => {
    server.use(
      http.post("*/core-api/agentic/requests/:id/plan-review", () =>
        HttpResponse.json({
          review: recordedReview,
          reviewRecorded: false,
          environmentBlocked: false,
          workflow: null,
        }),
      ),
    );
    await expect(
      coreApi.reviewAgenticPlan("request-1", reviewInput),
    ).resolves.toMatchObject({ reviewRecorded: false });
  });

  it("consumes the recorded decision from a later environment failure", async () => {
    server.use(
      http.post("*/core-api/agentic/requests/:id/plan-review", () =>
        HttpResponse.json(recordedDecisionFailure, { status: 503 }),
      ),
    );
    const error = await coreApi
      .reviewAgenticPlan("request-1", reviewInput)
      .catch((cause: unknown) => cause);
    expect(error).toBeInstanceOf(CoreApiError);
    expect(error).toMatchObject({
      status: 503,
      code: "ENVIRONMENT_LEAD_MODEL_UNAVAILABLE",
    });
    expect(recordedPlanReview(error)).toEqual({
      reviewRecorded: true,
      environmentBlocked: false,
      reviewRevision: 3,
      message: "the frozen Lead route is unavailable: provider offline",
      code: "ENVIRONMENT_LEAD_MODEL_UNAVAILABLE",
    });
  });

  it("does not invent a recorded decision for an unrecorded failure", async () => {
    server.use(
      http.post("*/core-api/agentic/requests/:id/plan-review", () =>
        HttpResponse.json(
          {
            error: "a plan review requires a rationale",
            code: "RATIONALE_REQUIRED",
          },
          { status: 400 },
        ),
      ),
    );
    const error = await coreApi
      .reviewAgenticPlan("request-1", reviewInput)
      .catch((cause: unknown) => cause);
    expect(error).toBeInstanceOf(CoreApiError);
    expect(recordedPlanReview(error)).toBeNull();
  });
});
