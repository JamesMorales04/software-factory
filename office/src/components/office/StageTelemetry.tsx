import { useId } from "react";
import type {
  CampaignStageTelemetry,
  CleanupState,
  CoverageReason,
  RecoveryTelemetry,
  StageStatus,
  StageTelemetry as StageTelemetryRow,
  TelemetryCoverage,
  TimingBasis,
  UsageAttribution,
  UsageCoverage,
  WaitTarget,
} from "../../generated/stageTelemetry";
import { type MessageKey, useI18n } from "../../i18n";
import { Badge, type BadgeTone } from "../ui/Badge";
import { Button } from "../ui/Button";
import { EmptyState, ErrorState, LoadingState, Panel } from "../ui/Surface";
import { StatusBadge } from "./StatusBadge";

const STATUS_KEYS: Record<StageStatus, MessageKey> = {
  NO_RUN: "stageTelemetry.status.noRun",
  SKIPPED: "stageTelemetry.status.skipped",
  WAITING: "stageTelemetry.status.waiting",
  RUNNING: "status.running",
  SUCCEEDED: "stageTelemetry.status.succeeded",
  FAILED: "status.failed",
  BLOCKED: "status.blocked",
  NOT_TESTED: "status.notTested",
  UNKNOWN: "status.unknown",
};

const COVERAGE_KEYS: Record<TelemetryCoverage, MessageKey> = {
  COMPLETE: "stageTelemetry.coverage.complete",
  PARTIAL: "stageTelemetry.coverage.partial",
  UNKNOWN: "stageTelemetry.coverage.unknown",
};

const USAGE_COVERAGE_KEYS: Record<UsageCoverage, MessageKey> = {
  NOT_APPLICABLE: "stageTelemetry.usage.notApplicable",
  KNOWN: "stageTelemetry.usage.known",
  PARTIAL: "stageTelemetry.usage.partial",
  UNKNOWN: "stageTelemetry.usage.unknown",
};

const ATTRIBUTION_KEYS: Record<UsageAttribution, MessageKey> = {
  PROVIDER_FREE: "stageTelemetry.attribution.providerFree",
  COMPLETE: "stageTelemetry.attribution.complete",
  INCOMPLETE: "stageTelemetry.attribution.incomplete",
};

const WAIT_KEYS: Record<WaitTarget, MessageKey> = {
  NONE: "stageTelemetry.wait.none",
  OPERATOR: "stageTelemetry.wait.operator",
  WORKER: "stageTelemetry.wait.worker",
  LEASE: "stageTelemetry.wait.lease",
  MODEL: "stageTelemetry.wait.model",
  RECOVERY: "stageTelemetry.wait.recovery",
  EXTERNAL: "stageTelemetry.wait.external",
};

const CLEANUP_KEYS: Record<CleanupState, MessageKey> = {
  NOT_APPLICABLE: "stageTelemetry.cleanup.notApplicable",
  CONFIRMED: "stageTelemetry.cleanup.confirmed",
  PENDING: "stageTelemetry.cleanup.pending",
  UNCONFIRMED: "stageTelemetry.cleanup.unconfirmed",
};

const TIMING_KEYS: Record<TimingBasis, MessageKey> = {
  RECORD: "stageTelemetry.timing.record",
  EVENT_TRANSITION: "stageTelemetry.timing.event",
  MIXED: "stageTelemetry.timing.mixed",
  UNKNOWN: "stageTelemetry.timing.unknown",
};

const COVERAGE_REASON_KEYS: Record<CoverageReason, MessageKey> = {
  USAGE_UNMEASURED: "stageTelemetry.reason.usageUnmeasured",
  TRUNCATED_RECORDS: "stageTelemetry.reason.truncated",
  MISSING_TIMING: "stageTelemetry.reason.missingTiming",
  NO_DURABLE_RUN: "stageTelemetry.reason.noDurableRun",
  INCONSISTENT_RECORD: "stageTelemetry.reason.inconsistent",
};

function coverageTone(coverage: TelemetryCoverage): BadgeTone {
  return coverage === "COMPLETE" ? "info" : "attention";
}

function usageTone(coverage: UsageCoverage): BadgeTone {
  return coverage === "KNOWN" ? "info" : "attention";
}

export type StageTelemetryPanelState =
  | { status: "loading" }
  | { status: "error"; message: string }
  | { status: "empty"; data: CampaignStageTelemetry }
  | { status: "unavailable"; message: string }
  | { status: "ready"; data: CampaignStageTelemetry }
  | { status: "stale"; data: CampaignStageTelemetry; message: string };

export interface StageTelemetryPanelProps {
  state: StageTelemetryPanelState;
  onRefresh?: () => void;
  refreshing?: boolean;
}

export function StageTelemetry({
  state,
  onRefresh,
  refreshing = false,
}: StageTelemetryPanelProps) {
  const { t, formatNumber } = useI18n();
  const stagesId = useId();
  const data =
    state.status === "ready" ||
    state.status === "stale" ||
    state.status === "empty"
      ? state.data
      : null;
  const coverage = data?.coverage ?? null;
  const ledgerSequence = data?.ledgerSequence ?? null;

  function durationText(milliseconds: number): string {
    if (milliseconds < 1_000) {
      return t("stageTelemetry.duration.ms", {
        value: formatNumber(milliseconds),
      });
    }
    if (milliseconds < 60_000) {
      return t("stageTelemetry.duration.seconds", {
        value: formatNumber(milliseconds / 1_000, {
          maximumFractionDigits: 1,
        }),
      });
    }
    return t("stageTelemetry.duration.minutes", {
      value: formatNumber(milliseconds / 60_000, {
        maximumFractionDigits: 1,
      }),
    });
  }

  return (
    <Panel className="stage-telemetry" data-testid="stage-telemetry">
      <div className="section-heading stage-telemetry__heading">
        <div>
          <h2>{t("stageTelemetry.title")}</h2>
          <p className="muted">{t("stageTelemetry.description")}</p>
        </div>
        <div className="stage-telemetry__head-actions">
          {coverage !== null && (
            <span aria-live="polite">
              <Badge tone={coverageTone(coverage)}>
                {t("stageTelemetry.coverageLabel")}:{" "}
                {t(COVERAGE_KEYS[coverage])}
              </Badge>
            </span>
          )}
          {ledgerSequence !== null && (
            <span className="muted">
              {t("stageTelemetry.ledgerSequence", {
                sequence: formatNumber(ledgerSequence),
              })}
            </span>
          )}
          {onRefresh && state.status !== "unavailable" && (
            <Button
              size="sm"
              variant="quiet"
              busy={refreshing}
              disabled={refreshing}
              onClick={onRefresh}
            >
              {t("stageTelemetry.refresh")}
            </Button>
          )}
        </div>
      </div>

      {state.status === "loading" && (
        <LoadingState label={t("stageTelemetry.loading")} />
      )}

      {state.status === "error" && (
        <ErrorState
          title={t("stageTelemetry.errorTitle")}
          message={state.message || t("stageTelemetry.errorBody")}
          action={
            onRefresh ? (
              <Button
                onClick={onRefresh}
                busy={refreshing}
                disabled={refreshing}
              >
                {t("common.retry")}
              </Button>
            ) : undefined
          }
        />
      )}

      {state.status === "empty" && (
        <>
          {(state.data.coverage !== "COMPLETE" || state.data.truncated) && (
            <CoverageNotice
              coverage={state.data.coverage}
              reasons={state.data.coverageReasons}
              truncated={state.data.truncated}
            />
          )}
          <RecoverySummary recovery={state.data.recovery} />
          <EmptyState
            title={t("stageTelemetry.emptyTitle")}
            description={t("stageTelemetry.emptyDescription")}
          />
        </>
      )}

      {state.status === "unavailable" && (
        <div className="ui-callout ui-callout--attention" role="status">
          <p>
            <strong>{t("stageTelemetry.unavailableTitle")}</strong>
          </p>
          <p>{state.message}</p>
        </div>
      )}

      {state.status !== "empty" && data !== null && (
        <>
          {state.status === "stale" && (
            <div className="ui-callout ui-callout--attention" role="status">
              <p>
                <strong>{t("stageTelemetry.staleTitle")}</strong>{" "}
                <span>{state.message}</span>
              </p>
              <p className="muted">
                {t("stageTelemetry.staleBody", {
                  sequence: formatNumber(data.ledgerSequence),
                })}
              </p>
            </div>
          )}

          {(data.coverage !== "COMPLETE" || data.truncated) && (
            <CoverageNotice
              coverage={data.coverage}
              reasons={data.coverageReasons}
              truncated={data.truncated}
            />
          )}

          <RecoverySummary recovery={data.recovery} />

          <section
            className="stage-telemetry__stages"
            aria-labelledby={stagesId}
          >
            <h3 id={stagesId}>{t("stageTelemetry.stagesTitle")}</h3>
            {data.stages.length === 0 ? (
              <p className="muted">{t("stageTelemetry.stagesEmpty")}</p>
            ) : (
              <ol className="stage-telemetry__list">
                {data.stages.map((stage) => (
                  <StageRow
                    key={stage.stage}
                    stage={stage}
                    durationText={durationText}
                  />
                ))}
              </ol>
            )}
          </section>

          <StageTelemetryUsage stages={data.stages} />
        </>
      )}
    </Panel>
  );
}

function StageRow({
  stage,
  durationText,
}: {
  stage: StageTelemetryRow;
  durationText: (milliseconds: number) => string;
}) {
  const { t, formatDate, formatNumber } = useI18n();
  return (
    <li>
      <details className="stage-telemetry__stage">
        <summary>
          <code>{stage.stage}</code>
          <StatusBadge
            status={stage.status}
            label={t(STATUS_KEYS[stage.status])}
          />
          {stage.accepted && (
            <Badge tone="success">{t("stageTelemetry.stageAccepted")}</Badge>
          )}
          {stage.inconsistent && (
            <Badge tone="attention">
              {t("stageTelemetry.stageInconsistent")}
            </Badge>
          )}
          {stage.truncated && (
            <Badge tone="attention">{t("stageTelemetry.stageTruncated")}</Badge>
          )}
        </summary>
        <dl className="stage-telemetry__facts">
          <div>
            <dt>{t("stageTelemetry.causeLabel")}</dt>
            <dd>
              <code>{stage.cause}</code>
            </dd>
          </div>
          {stage.sourceStatus && (
            <div>
              <dt>{t("stageTelemetry.sourceStatus")}</dt>
              <dd>
                <code>{stage.sourceStatus}</code>
              </dd>
            </div>
          )}
          <div>
            <dt>{t("stageTelemetry.stageStarted")}</dt>
            <dd>
              {stage.startedAt
                ? formatDate(stage.startedAt)
                : t("common.unknown")}
            </dd>
          </div>
          <div>
            <dt>{t("stageTelemetry.stageFinished")}</dt>
            <dd>
              {stage.finishedAt
                ? formatDate(stage.finishedAt)
                : t("common.unknown")}
            </dd>
          </div>
          <div>
            <dt>{t("stageTelemetry.stageDuration")}</dt>
            <dd>
              {stage.durationMs === null
                ? t("common.unknown")
                : durationText(stage.durationMs)}
            </dd>
          </div>
          <div>
            <dt>{t("stageTelemetry.timingBasis")}</dt>
            <dd>{t(TIMING_KEYS[stage.timingBasis])}</dd>
          </div>
          {stage.wait !== "NONE" && (
            <div>
              <dt>{t("stageTelemetry.stageWait")}</dt>
              <dd>
                {t(WAIT_KEYS[stage.wait])} ·{" "}
                {stage.waitingSince
                  ? formatDate(stage.waitingSince)
                  : t("common.unknown")}
              </dd>
            </div>
          )}
          {stage.cleanup !== "NOT_APPLICABLE" && (
            <div>
              <dt>{t("stageTelemetry.cleanupLabel")}</dt>
              <dd>{t(CLEANUP_KEYS[stage.cleanup])}</dd>
            </div>
          )}
          <div>
            <dt>{t("stageTelemetry.records")}</dt>
            <dd>{formatNumber(stage.records)}</dd>
          </div>
          {stage.retries > 0 && (
            <div>
              <dt>{t("stageTelemetry.retries")}</dt>
              <dd>{formatNumber(stage.retries)}</dd>
            </div>
          )}
          {stage.expectedRecords !== null && (
            <div>
              <dt>{t("stageTelemetry.expectedRecords")}</dt>
              <dd>{formatNumber(stage.expectedRecords)}</dd>
            </div>
          )}
          {stage.recordId && (
            <div>
              <dt>{t("stageTelemetry.recordId")}</dt>
              <dd>
                <code>{stage.recordId}</code>
              </dd>
            </div>
          )}
          {stage.runId && (
            <div>
              <dt>{t("stageTelemetry.runId")}</dt>
              <dd>
                <code>{stage.runId}</code>
              </dd>
            </div>
          )}
          {stage.attemptId && (
            <div>
              <dt>{t("stageTelemetry.attemptId")}</dt>
              <dd>
                <code>{stage.attemptId}</code>
              </dd>
            </div>
          )}
          {stage.candidateId && (
            <div>
              <dt>{t("stageTelemetry.candidateId")}</dt>
              <dd>
                <code>{stage.candidateId}</code>
              </dd>
            </div>
          )}
        </dl>
        <StageUsageFacts usage={stage.usage} />
      </details>
    </li>
  );
}

function StageUsageFacts({ usage }: { usage: StageTelemetryRow["usage"] }) {
  const { t, formatMicros, formatNumber } = useI18n();
  const unconfirmedZero =
    usage.calls === 0 &&
    usage.coverage !== "KNOWN" &&
    usage.coverage !== "NOT_APPLICABLE";
  const showMeasured =
    usage.measuredCalls > 0 ||
    (usage.calls === 0 && usage.attribution === "COMPLETE");
  return (
    <div className="stage-telemetry__stage-usage">
      <div className="section-heading">
        <h4>{t("stageTelemetry.usage.title")}</h4>
        <Badge tone={usageTone(usage.coverage)}>
          {t(ATTRIBUTION_KEYS[usage.attribution])} ·{" "}
          {t(USAGE_COVERAGE_KEYS[usage.coverage])}
        </Badge>
      </div>
      <dl className="stage-telemetry__facts">
        <div>
          <dt>{t("stageTelemetry.usage.calls")}</dt>
          <dd>{formatNumber(usage.calls)}</dd>
        </div>
        <div>
          <dt>{t("stageTelemetry.usage.measured")}</dt>
          <dd>{formatNumber(usage.measuredCalls)}</dd>
        </div>
        {usage.unknownCalls > 0 && (
          <div>
            <dt>{t("stageTelemetry.usage.unknownCalls")}</dt>
            <dd>{formatNumber(usage.unknownCalls)}</dd>
          </div>
        )}
        {usage.pendingCalls > 0 && (
          <div>
            <dt>{t("stageTelemetry.usage.pendingCalls")}</dt>
            <dd>{formatNumber(usage.pendingCalls)}</dd>
          </div>
        )}
        {usage.releasedCalls > 0 && (
          <div>
            <dt>{t("stageTelemetry.usage.releasedCalls")}</dt>
            <dd>{formatNumber(usage.releasedCalls)}</dd>
          </div>
        )}
        {showMeasured && (
          <>
            <div>
              <dt>{t("stageTelemetry.usage.input")}</dt>
              <dd>{formatNumber(usage.inputTokens)}</dd>
            </div>
            <div>
              <dt>{t("stageTelemetry.usage.output")}</dt>
              <dd>{formatNumber(usage.outputTokens)}</dd>
            </div>
            <div>
              <dt>{t("stageTelemetry.usage.cost")}</dt>
              <dd>{formatMicros(usage.costMicros)}</dd>
            </div>
          </>
        )}
      </dl>
      {usage.truncated && (
        <p className="muted">{t("stageTelemetry.usage.truncatedNote")}</p>
      )}
      {unconfirmedZero && (
        <p className="warning">
          {t("stageTelemetry.usage.zeroUnmeasuredNote")}
        </p>
      )}
      {usage.coverage !== "KNOWN" && usage.coverage !== "NOT_APPLICABLE" && (
        <p className="muted">{t("stageTelemetry.usage.partialNote")}</p>
      )}
    </div>
  );
}

export function StageTelemetryUsage({
  stages,
}: {
  stages: StageTelemetryRow[];
}) {
  const { t, formatMicros, formatNumber } = useI18n();
  const usageId = useId();
  const observed = stages.filter(
    (stage) =>
      stage.usage.attribution !== "PROVIDER_FREE" || stage.usage.calls > 0,
  );
  return (
    <section className="stage-telemetry__usage" aria-labelledby={usageId}>
      <div className="section-heading">
        <h3 id={usageId}>{t("stageTelemetry.usage.title")}</h3>
      </div>
      <p className="muted">{t("stageTelemetry.usage.measuredSubtotalNote")}</p>
      {observed.length === 0 ? (
        <p className="muted">{t("stageTelemetry.usage.noProviderStages")}</p>
      ) : (
        <div className="table-responsive">
          <table>
            <thead>
              <tr>
                <th>{t("stageTelemetry.stageName")}</th>
                <th>{t("stageTelemetry.usage.attribution")}</th>
                <th>{t("stageTelemetry.usage.coverageLabel")}</th>
                <th>{t("stageTelemetry.usage.calls")}</th>
                <th>{t("stageTelemetry.usage.measured")}</th>
                <th>{t("stageTelemetry.usage.input")}</th>
                <th>{t("stageTelemetry.usage.output")}</th>
                <th>{t("stageTelemetry.usage.cost")}</th>
              </tr>
            </thead>
            <tbody>
              {observed.map((stage) => {
                const unconfirmedZero =
                  stage.usage.calls === 0 &&
                  stage.usage.coverage !== "KNOWN" &&
                  stage.usage.coverage !== "NOT_APPLICABLE";
                const unknownSubtotal =
                  (stage.usage.calls > 0 && stage.usage.measuredCalls === 0) ||
                  unconfirmedZero;
                const measuredText = (value: number) =>
                  stage.usage.coverage === "NOT_APPLICABLE"
                    ? t("stageTelemetry.usage.notApplicable")
                    : unknownSubtotal
                      ? t("common.unknown")
                      : formatNumber(value);
                return (
                  <tr key={stage.stage}>
                    <td data-label={t("stageTelemetry.stageName")}>
                      <code>{stage.stage}</code>
                    </td>
                    <td data-label={t("stageTelemetry.usage.attribution")}>
                      {t(ATTRIBUTION_KEYS[stage.usage.attribution])}
                    </td>
                    <td data-label={t("stageTelemetry.usage.coverageLabel")}>
                      <Badge tone={usageTone(stage.usage.coverage)}>
                        {t(USAGE_COVERAGE_KEYS[stage.usage.coverage])}
                      </Badge>
                    </td>
                    <td data-label={t("stageTelemetry.usage.calls")}>
                      {formatNumber(stage.usage.calls)}
                    </td>
                    <td data-label={t("stageTelemetry.usage.measured")}>
                      {formatNumber(stage.usage.measuredCalls)}
                    </td>
                    <td data-label={t("stageTelemetry.usage.input")}>
                      {measuredText(stage.usage.inputTokens)}
                    </td>
                    <td data-label={t("stageTelemetry.usage.output")}>
                      {measuredText(stage.usage.outputTokens)}
                    </td>
                    <td data-label={t("stageTelemetry.usage.cost")}>
                      {stage.usage.coverage === "NOT_APPLICABLE"
                        ? t("stageTelemetry.usage.notApplicable")
                        : unknownSubtotal
                          ? t("common.unknown")
                          : formatMicros(stage.usage.costMicros)}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {stages.some(
        (stage) =>
          stage.usage.calls === 0 &&
          stage.usage.coverage !== "KNOWN" &&
          stage.usage.coverage !== "NOT_APPLICABLE",
      ) && (
        <p className="warning">
          {t("stageTelemetry.usage.zeroUnmeasuredNote")}
        </p>
      )}
      {stages.some((stage) => stage.usage.truncated) && (
        <p className="muted">{t("stageTelemetry.usage.truncatedNote")}</p>
      )}
    </section>
  );
}

function CoverageNotice({
  coverage,
  reasons,
  truncated = false,
}: {
  coverage: TelemetryCoverage;
  reasons: CoverageReason[];
  truncated?: boolean;
}) {
  const { t } = useI18n();
  const truncatedOnly = truncated && coverage === "COMPLETE";
  return (
    <div className="ui-callout ui-callout--attention" role="status">
      <p>
        <strong>
          {t(
            truncatedOnly
              ? "stageTelemetry.truncatedTitle"
              : "stageTelemetry.coverageIncomplete",
          )}
        </strong>{" "}
        {!truncatedOnly && t(COVERAGE_KEYS[coverage])}
      </p>
      <p>
        {t(
          truncatedOnly
            ? "stageTelemetry.truncatedBody"
            : "stageTelemetry.coverageIncompleteBody",
        )}
      </p>
      {truncated && !truncatedOnly && (
        <p>{t("stageTelemetry.truncatedBody")}</p>
      )}
      {reasons.length > 0 && (
        <ul aria-label={t("stageTelemetry.coverageReasons")}>
          {reasons.map((reason) => (
            <li key={reason}>
              <code>{reason}</code> {t(COVERAGE_REASON_KEYS[reason])}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function RecoverySummary({ recovery }: { recovery: RecoveryTelemetry }) {
  const { t, formatDate, formatNumber } = useI18n();
  const recoveryId = useId();
  return (
    <section className="stage-telemetry__recovery" aria-labelledby={recoveryId}>
      <h3 id={recoveryId}>{t("stageTelemetry.recovery.title")}</h3>
      <dl className="stage-telemetry__facts">
        <div>
          <dt>{t("stageTelemetry.recovery.openHolds")}</dt>
          <dd>{formatNumber(recovery.openHolds)}</dd>
        </div>
        <div>
          <dt>{t("stageTelemetry.recovery.stagnant")}</dt>
          <dd>{formatNumber(recovery.stagnantCheckpoints)}</dd>
        </div>
        <div>
          <dt>{t("stageTelemetry.recovery.diagnose")}</dt>
          <dd>{formatNumber(recovery.diagnoseDecisions)}</dd>
        </div>
        <div>
          <dt>{t("stageTelemetry.recovery.replan")}</dt>
          <dd>{formatNumber(recovery.replanDecisions)}</dd>
        </div>
        <div>
          <dt>{t("stageTelemetry.recovery.escalate")}</dt>
          <dd>{formatNumber(recovery.escalateDecisions)}</dd>
        </div>
        <div>
          <dt>{t("stageTelemetry.recovery.awaitingAuthorization")}</dt>
          <dd>{formatNumber(recovery.awaitingAuthorization)}</dd>
        </div>
        <div>
          <dt>{t("stageTelemetry.recovery.awaitingReconciliation")}</dt>
          <dd>{formatNumber(recovery.awaitingReconciliation)}</dd>
        </div>
        {recovery.latestCheckpointAt && (
          <div>
            <dt>{t("stageTelemetry.recovery.latestCheckpoint")}</dt>
            <dd>{formatDate(recovery.latestCheckpointAt)}</dd>
          </div>
        )}
      </dl>
      {recovery.holds.length > 0 && (
        <>
          <h4>{t("stageTelemetry.recovery.holdsTitle")}</h4>
          <ul>
            {recovery.holds.map((hold) => (
              <li key={hold.workItemId}>
                <code>{hold.workItemId}</code> · <code>{hold.state}</code> ·{" "}
                <code>{hold.cause}</code> · {formatDate(hold.startedAt)}
              </li>
            ))}
          </ul>
        </>
      )}
      {recovery.truncated && (
        <p className="muted">{t("stageTelemetry.recovery.truncated")}</p>
      )}
    </section>
  );
}

export type { CampaignStageTelemetry };
