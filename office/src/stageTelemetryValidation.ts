import type {
  CampaignStageTelemetry,
  CleanupState,
  CoverageReason,
  RecoveryHoldTelemetry,
  RecoveryTelemetry,
  Stage,
  StageCause,
  StageStatus,
  StageTelemetry,
  StageUsage,
  TelemetryCoverage,
  TimingBasis,
  UsageAttribution,
  UsageCoverage,
  WaitTarget,
} from "./generated/stageTelemetry";

const MAX_EXPOSED_HOLDS = 16;

export const STAGE_ORDER: Stage[] = [
  "REQUEST",
  "LEAD",
  "PLAN",
  "ENVIRONMENT",
  "AUTHORIZATION",
  "RUN",
  "ATTEMPT",
  "CANDIDATE",
  "VERIFIER",
  "REVIEWER",
  "GATE",
  "DELIVERY",
];

const STAGE_STATUSES: StageStatus[] = [
  "NO_RUN",
  "SKIPPED",
  "WAITING",
  "RUNNING",
  "SUCCEEDED",
  "FAILED",
  "BLOCKED",
  "NOT_TESTED",
  "UNKNOWN",
];

const STAGE_CAUSES: StageCause[] = [
  "NONE",
  "NOT_REACHED",
  "NOT_REQUIRED",
  "WAITING_FOR_OPERATOR",
  "WAITING_FOR_WORKER",
  "WAITING_FOR_LEASE",
  "WAITING_FOR_MODEL",
  "WAITING_FOR_RECOVERY",
  "WAITING_FOR_EXTERNAL",
  "VERIFIER_PENDING",
  "REVIEWER_PENDING",
  "GATE_PENDING",
  "AUTHORIZATION_REQUIRED",
  "POLICY_OR_SECURITY_BLOCKED",
  "INFRASTRUCTURE_BLOCKED",
  "RECOVERABLE_IMPLEMENTATION_FAILURE",
  "RECOVERABLE_EXECUTION_FAILURE",
  "ENVIRONMENT_PLAN_REQUIRED",
  "ENVIRONMENT_PLAN_INVALID",
  "ENVIRONMENT_BUILD_FAILED",
  "QUALITY_REPAIR_REQUIRED",
  "ORACLE_DEFECT_SUSPECTED",
  "UNRESOLVED_EXTERNAL_RECOVERY",
  "MODEL_OUTCOME_UNKNOWN",
  "GATE_REJECTED",
  "GATE_NOT_TESTED",
  "OPERATOR_DECISION_REQUIRED",
  "CANCELLED",
  "REVERTED",
  "UNSPECIFIED_FAILURE",
  "INCONSISTENT_RECORD",
  "TRUNCATED_RECORDS",
];

const WAIT_TARGETS: WaitTarget[] = [
  "NONE",
  "OPERATOR",
  "WORKER",
  "LEASE",
  "MODEL",
  "RECOVERY",
  "EXTERNAL",
];

const CLEANUP_STATES: CleanupState[] = [
  "NOT_APPLICABLE",
  "CONFIRMED",
  "PENDING",
  "UNCONFIRMED",
];

const USAGE_COVERAGES: UsageCoverage[] = [
  "NOT_APPLICABLE",
  "KNOWN",
  "PARTIAL",
  "UNKNOWN",
];

const USAGE_ATTRIBUTIONS: UsageAttribution[] = [
  "PROVIDER_FREE",
  "COMPLETE",
  "INCOMPLETE",
];

const TIMING_BASES: TimingBasis[] = [
  "RECORD",
  "EVENT_TRANSITION",
  "MIXED",
  "UNKNOWN",
];

const TELEMETRY_COVERAGES: TelemetryCoverage[] = [
  "COMPLETE",
  "PARTIAL",
  "UNKNOWN",
];

const COVERAGE_REASONS: CoverageReason[] = [
  "USAGE_UNMEASURED",
  "TRUNCATED_RECORDS",
  "MISSING_TIMING",
  "NO_DURABLE_RUN",
  "INCONSISTENT_RECORD",
];

export type StageTelemetryParseResult =
  | { ok: true; value: CampaignStageTelemetry }
  | { ok: false; error: string };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isString(value: unknown): value is string {
  return typeof value === "string";
}

function isNullableString(value: unknown): value is string | null {
  return value === null || isString(value);
}

function isNonNegativeInteger(value: unknown): value is number {
  // Core u64 values above Number.MAX_SAFE_INTEGER cannot be represented
  // exactly in JavaScript; reject them at the boundary instead of rounding.
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function isBoolean(value: unknown): value is boolean {
  return typeof value === "boolean";
}

function isEnum<T extends string>(value: unknown, allowed: T[]): value is T {
  return isString(value) && (allowed as string[]).includes(value);
}

const RFC3339_TIMESTAMP =
  /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.(\d+))?(Z|([+-])(\d{2}):(\d{2}))$/;

function daysInMonth(year: number, month: number): number {
  if (month === 2) {
    const leap = year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0);
    return leap ? 29 : 28;
  }
  return [4, 6, 9, 11].includes(month) ? 30 : 31;
}

/**
 * Strict RFC3339 date-time shape. `Date.parse` alone accepts date-only and
 * local datetimes and normalizes impossible dates, so validate the components
 * and require a zone before accepting the value.
 *
 * Supported subset: seconds `00`-`59`. A leap second `:60` is rejected even
 * though RFC3339 permits it; Core does not emit it and the Office UI keeps a
 * bounded, interoperable subset.
 */
export function isRfc3339Timestamp(value: string): boolean {
  const match = RFC3339_TIMESTAMP.exec(value);
  if (match === null) return false;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  const hour = Number(match[4]);
  const minute = Number(match[5]);
  const second = Number(match[6]);
  if (month < 1 || month > 12) return false;
  if (day < 1 || day > daysInMonth(year, month)) return false;
  if (hour > 23 || minute > 59 || second > 59) return false;
  if (match[8] !== "Z") {
    const offsetHour = Number(match[10]);
    const offsetMinute = Number(match[11]);
    if (offsetHour > 23 || offsetMinute > 59) return false;
  }
  return !Number.isNaN(Date.parse(value));
}

function parseNullableTimestamp(value: unknown): string | null | undefined {
  if (value === null) return null;
  if (!isString(value) || !isRfc3339Timestamp(value)) return undefined;
  return value;
}

function parseStage(value: unknown): StageTelemetry | string {
  if (!isRecord(value)) return "stage is not an object";
  if (!isEnum(value.stage, STAGE_ORDER)) return "invalid stage";
  if (!isEnum(value.status, STAGE_STATUSES)) return "invalid stage status";
  if (!isEnum(value.cause, STAGE_CAUSES)) return "invalid stage cause";
  if (!isEnum(value.timingBasis, TIMING_BASES)) return "invalid timing basis";
  if (!isEnum(value.wait, WAIT_TARGETS)) return "invalid wait target";
  if (!isEnum(value.cleanup, CLEANUP_STATES)) return "invalid cleanup state";
  if (!isNullableString(value.recordId)) return "invalid recordId";
  if (!isNullableString(value.sourceStatus)) return "invalid sourceStatus";
  if (!isNullableString(value.runId)) return "invalid runId";
  if (!isNullableString(value.attemptId)) return "invalid attemptId";
  if (!isNullableString(value.candidateId)) return "invalid candidateId";
  const startedAt = parseNullableTimestamp(value.startedAt);
  if (startedAt === undefined) return "invalid startedAt";
  const finishedAt = parseNullableTimestamp(value.finishedAt);
  if (finishedAt === undefined) return "invalid finishedAt";
  const waitingSince = parseNullableTimestamp(value.waitingSince);
  if (waitingSince === undefined) return "invalid waitingSince";
  if (value.durationMs !== null && !isNonNegativeInteger(value.durationMs))
    return "invalid durationMs";
  if (!isNonNegativeInteger(value.records)) return "invalid records";
  if (!isNonNegativeInteger(value.retries)) return "invalid retries";
  if (
    value.expectedRecords !== null &&
    !isNonNegativeInteger(value.expectedRecords)
  )
    return "invalid expectedRecords";
  if (!isBoolean(value.inconsistent)) return "invalid inconsistent";
  if (!isBoolean(value.truncated)) return "invalid stage truncated";
  if (!isBoolean(value.accepted)) return "invalid stage accepted";
  const usage = parseUsage(value.usage);
  if (typeof usage === "string") return usage;
  return {
    stage: value.stage,
    status: value.status,
    cause: value.cause,
    recordId: value.recordId,
    sourceStatus: value.sourceStatus,
    runId: value.runId,
    attemptId: value.attemptId,
    candidateId: value.candidateId,
    startedAt,
    finishedAt,
    durationMs: value.durationMs,
    timingBasis: value.timingBasis,
    wait: value.wait,
    waitingSince,
    cleanup: value.cleanup,
    records: value.records,
    retries: value.retries,
    expectedRecords: value.expectedRecords,
    usage,
    inconsistent: value.inconsistent,
    truncated: value.truncated,
    accepted: value.accepted,
  };
}

function parseUsage(value: unknown): StageUsage | string {
  if (!isRecord(value)) return "usage is not an object";
  if (!isEnum(value.attribution, USAGE_ATTRIBUTIONS))
    return "invalid usage attribution";
  if (!isEnum(value.coverage, USAGE_COVERAGES)) return "invalid usage coverage";
  for (const key of [
    "calls",
    "measuredCalls",
    "unknownCalls",
    "pendingCalls",
    "releasedCalls",
    "inputTokens",
    "outputTokens",
    "costMicros",
  ] as const) {
    if (!isNonNegativeInteger(value[key])) return `invalid usage ${key}`;
  }
  const calls = value.calls as number;
  if ((value.measuredCalls as number) > calls)
    return "measuredCalls exceeds calls";
  if ((value.unknownCalls as number) > calls)
    return "unknownCalls exceeds calls";
  if ((value.pendingCalls as number) > calls)
    return "pendingCalls exceeds calls";
  if ((value.releasedCalls as number) > calls)
    return "releasedCalls exceeds calls";
  if (!isBoolean(value.truncated)) return "invalid usage truncated";
  return {
    attribution: value.attribution,
    coverage: value.coverage,
    calls: value.calls as number,
    measuredCalls: value.measuredCalls as number,
    unknownCalls: value.unknownCalls as number,
    pendingCalls: value.pendingCalls as number,
    releasedCalls: value.releasedCalls as number,
    inputTokens: value.inputTokens as number,
    outputTokens: value.outputTokens as number,
    costMicros: value.costMicros as number,
    truncated: value.truncated,
  };
}

function parseRecovery(value: unknown): RecoveryTelemetry | string {
  if (!isRecord(value)) return "recovery is not an object";
  for (const key of [
    "openHolds",
    "stagnantCheckpoints",
    "diagnoseDecisions",
    "replanDecisions",
    "escalateDecisions",
    "awaitingAuthorization",
    "awaitingReconciliation",
  ] as const) {
    if (!isNonNegativeInteger(value[key])) return `invalid recovery ${key}`;
  }
  const latestCheckpointAt = parseNullableTimestamp(value.latestCheckpointAt);
  if (latestCheckpointAt === undefined) return "invalid latestCheckpointAt";
  if (!isBoolean(value.truncated)) return "invalid recovery truncated";
  if (!Array.isArray(value.holds)) return "invalid recovery holds";
  if (value.holds.length > MAX_EXPOSED_HOLDS) return "too many recovery holds";
  const holds: RecoveryHoldTelemetry[] = [];
  const holdIds = new Set<string>();
  for (const hold of value.holds) {
    if (!isRecord(hold)) return "invalid recovery hold";
    if (!isString(hold.workItemId)) return "invalid recovery hold workItemId";
    if (!isString(hold.state)) return "invalid recovery hold state";
    if (!isEnum(hold.cause, STAGE_CAUSES)) return "invalid recovery hold cause";
    const startedAt = parseNullableTimestamp(hold.startedAt);
    if (startedAt === null || startedAt === undefined)
      return "invalid recovery hold startedAt";
    if (holdIds.has(hold.workItemId)) return "duplicate recovery hold";
    holdIds.add(hold.workItemId);
    holds.push({
      workItemId: hold.workItemId,
      state: hold.state,
      cause: hold.cause,
      startedAt,
    });
  }
  if (holds.length > (value.openHolds as number))
    return "recovery holds exceed openHolds";
  return {
    openHolds: value.openHolds as number,
    holds,
    stagnantCheckpoints: value.stagnantCheckpoints as number,
    diagnoseDecisions: value.diagnoseDecisions as number,
    replanDecisions: value.replanDecisions as number,
    escalateDecisions: value.escalateDecisions as number,
    awaitingAuthorization: value.awaitingAuthorization as number,
    awaitingReconciliation: value.awaitingReconciliation as number,
    latestCheckpointAt,
    truncated: value.truncated,
  };
}

/**
 * Validate the untrusted Core payload at the browser boundary. This rejects a
 * schema mismatch, an unknown enum, a negative counter, a duplicate/missing
 * stage or a malformed nullable field instead of rendering a guess.
 */
export function parseCampaignStageTelemetry(
  value: unknown,
): StageTelemetryParseResult {
  if (!isRecord(value))
    return { ok: false, error: "response is not an object" };
  if (value.schemaVersion !== 1)
    return { ok: false, error: "unsupported schemaVersion" };
  const campaignId = value.campaignId;
  if (!isString(campaignId)) return { ok: false, error: "invalid campaignId" };
  const actionId = value.actionId;
  if (!isString(actionId)) return { ok: false, error: "invalid actionId" };
  const effectiveStatus = value.effectiveStatus;
  if (!isString(effectiveStatus))
    return { ok: false, error: "invalid effectiveStatus" };
  const projectId = value.projectId;
  if (!isNullableString(projectId))
    return { ok: false, error: "invalid projectId" };
  const requestId = value.requestId;
  if (!isNullableString(requestId))
    return { ok: false, error: "invalid requestId" };
  if (!isBoolean(value.accepted))
    return { ok: false, error: "invalid accepted" };
  if (!isEnum(value.coverage, TELEMETRY_COVERAGES))
    return { ok: false, error: "invalid coverage" };
  if (!Array.isArray(value.coverageReasons))
    return { ok: false, error: "invalid coverageReasons" };
  if (value.coverageReasons.length > COVERAGE_REASONS.length)
    return { ok: false, error: "too many coverageReasons" };
  const coverageReasons: CoverageReason[] = [];
  const reasonSet = new Set<CoverageReason>();
  for (const reason of value.coverageReasons) {
    if (!isEnum(reason, COVERAGE_REASONS))
      return { ok: false, error: "invalid coverageReasons" };
    if (reasonSet.has(reason))
      return { ok: false, error: "duplicate coverage reason" };
    reasonSet.add(reason);
    coverageReasons.push(reason);
  }
  if (!isNonNegativeInteger(value.ledgerSequence))
    return { ok: false, error: "invalid ledgerSequence" };
  if (!isBoolean(value.truncated))
    return { ok: false, error: "invalid truncated" };
  const recovery = parseRecovery(value.recovery);
  if (typeof recovery === "string") return { ok: false, error: recovery };
  if (
    !Array.isArray(value.stages) ||
    value.stages.length !== STAGE_ORDER.length
  )
    return { ok: false, error: "stages must contain the 12 canonical stages" };
  const stages: StageTelemetry[] = [];
  const seen = new Set<Stage>();
  for (const raw of value.stages) {
    const stage = parseStage(raw);
    if (typeof stage === "string") return { ok: false, error: stage };
    if (seen.has(stage.stage)) return { ok: false, error: "duplicate stage" };
    seen.add(stage.stage);
    stages.push(stage);
  }
  if (!STAGE_ORDER.every((stage) => seen.has(stage)))
    return { ok: false, error: "missing canonical stage" };
  if (!stages.every((stage, index) => stage.stage === STAGE_ORDER[index]))
    return { ok: false, error: "stages are not in canonical order" };
  return {
    ok: true,
    value: {
      schemaVersion: 1,
      campaignId,
      actionId,
      projectId,
      requestId,
      effectiveStatus,
      accepted: value.accepted,
      stages,
      recovery,
      coverage: value.coverage,
      coverageReasons,
      ledgerSequence: value.ledgerSequence,
      truncated: value.truncated,
    },
  };
}
