import type {
  ConsistencyFindingCategory,
  PlanConsistencyReview,
  PlanConsistencyReviewStatus,
  PlanConsistencyVerdict,
} from "../../coreApi";
import { type MessageKey, useI18n } from "../../i18n";
import { Badge, type BadgeTone } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Panel } from "../ui/Surface";

const STATUS_KEYS: Record<PlanConsistencyReviewStatus, MessageKey> = {
  COMPLETED: "request.consistency.status.COMPLETED",
  MODEL_FAILED: "request.consistency.status.MODEL_FAILED",
  OUTPUT_INVALID: "request.consistency.status.OUTPUT_INVALID",
  NOT_TESTED: "request.consistency.status.NOT_TESTED",
};

const VERDICT_KEYS: Record<PlanConsistencyVerdict, MessageKey> = {
  CONSISTENT: "request.consistency.verdict.CONSISTENT",
  CHANGES_REQUIRED: "request.consistency.verdict.CHANGES_REQUIRED",
  REJECTED: "request.consistency.verdict.REJECTED",
};

const CATEGORY_KEYS: Record<ConsistencyFindingCategory, MessageKey> = {
  OBJECTIVE_MISMATCH: "request.consistency.category.OBJECTIVE_MISMATCH",
  SUMMARY_MISMATCH: "request.consistency.category.SUMMARY_MISMATCH",
  SCOPE: "request.consistency.category.SCOPE",
  VERIFICATION: "request.consistency.category.VERIFICATION",
  RISK: "request.consistency.category.RISK",
  EXTERNAL_EFFECT: "request.consistency.category.EXTERNAL_EFFECT",
  BUDGET: "request.consistency.category.BUDGET",
  DOCUMENTATION: "request.consistency.category.DOCUMENTATION",
  DEPENDENCY: "request.consistency.category.DEPENDENCY",
  OTHER: "request.consistency.category.OTHER",
};

function statusTone(
  status: PlanConsistencyReviewStatus,
  blockingCount: number,
): BadgeTone {
  if (status === "COMPLETED") {
    return blockingCount > 0 ? "danger" : "success";
  }
  if (status === "NOT_TESTED") return "attention";
  return "danger";
}

export function PlanConsistencyPanel({
  review,
  current,
  requiresOwner,
  busy,
  error,
  canRun,
  offline,
  onRun,
}: {
  review: PlanConsistencyReview | null;
  current: boolean;
  requiresOwner: boolean;
  busy: boolean;
  error: string | null;
  canRun: boolean;
  offline: boolean;
  onRun: () => void;
}) {
  const { t, formatDate } = useI18n();
  const blocking = review?.blockingCount ?? 0;

  return (
    <Panel
      className="request-panel request-consistency"
      data-testid="plan-consistency-panel"
    >
      <div className="section-heading">
        <h2>{t("request.consistency.title")}</h2>
        {review && (
          <Badge tone={statusTone(review.status, blocking)}>
            {t(STATUS_KEYS[review.status])}
          </Badge>
        )}
      </div>
      <p className="muted">{t("request.consistency.description")}</p>

      {error && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {t("request.consistency.error")} {error}
        </p>
      )}

      {review === null ? (
        <p className="muted">{t("request.consistency.empty")}</p>
      ) : (
        <>
          <dl className="request-facts">
            <div>
              <dt>{t("request.consistency.planRevision")}</dt>
              <dd>{review.planRevision}</dd>
            </div>
            <div>
              <dt>{t("request.consistency.verdictLabel")}</dt>
              <dd>
                {review.verdict
                  ? t(VERDICT_KEYS[review.verdict])
                  : t("request.consistency.verdictNone")}
              </dd>
            </div>
            <div>
              <dt>{t("request.consistency.blocking")}</dt>
              <dd>{blocking}</dd>
            </div>
            <div>
              <dt>{t("request.consistency.roleRoute")}</dt>
              <dd>
                <code>
                  {review.provider}/{review.model}
                </code>{" "}
                ·{" "}
                {t("request.consistency.routeRevision", {
                  revision: review.routeRevision,
                })}
              </dd>
            </div>
            <div>
              <dt>{t("request.consistency.digest")}</dt>
              <dd>
                <code title={review.digest}>{review.digest}</code>
              </dd>
            </div>
            <div>
              <dt>{t("request.consistency.recordedAt")}</dt>
              <dd>{formatDate(review.createdAt)}</dd>
            </div>
          </dl>
          <p>{review.summary}</p>
          {review.status === "NOT_TESTED" && (
            <p className="ui-callout ui-callout--attention" role="status">
              {t("request.consistency.notTested")}
            </p>
          )}
          {(review.status === "MODEL_FAILED" ||
            review.status === "OUTPUT_INVALID") && (
            <p className="ui-callout ui-callout--danger" role="alert">
              {t("request.consistency.failed")}
            </p>
          )}
          {!current && (
            <p className="ui-callout ui-callout--attention" role="status">
              {t("request.consistency.stale")}
            </p>
          )}
          {current && requiresOwner && (
            <p className="ui-callout ui-callout--attention" role="status">
              {t("request.consistency.requiresOwner")}
            </p>
          )}
          {review.status === "COMPLETED" && (
            <div className="request-consistency-findings">
              <h3>{t("request.consistency.findings")}</h3>
              {review.findings.length === 0 ? (
                <p className="muted">
                  {t("request.consistency.findingsEmpty")}
                </p>
              ) : (
                <ul aria-label={t("request.consistency.findings")}>
                  {review.findings.map((finding) => (
                    <li key={finding.id}>
                      <div className="section-heading">
                        <code>{finding.id}</code>
                        <Badge
                          tone={
                            finding.severity === "BLOCKING"
                              ? "danger"
                              : "attention"
                          }
                        >
                          {t(
                            finding.severity === "BLOCKING"
                              ? "request.consistency.severity.BLOCKING"
                              : "request.consistency.severity.WARNING",
                          )}
                        </Badge>
                        <span className="muted">
                          {t(CATEGORY_KEYS[finding.category])}
                        </span>
                      </div>
                      <p>{finding.message}</p>
                      {finding.evidenceRefs.length > 0 && (
                        <p className="muted">
                          {t("request.consistency.evidence")}:{" "}
                          <code>{finding.evidenceRefs.join(", ")}</code>
                        </p>
                      )}
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}
        </>
      )}

      <div className="request-form-actions">
        <Button
          variant={
            review === null || !current || requiresOwner
              ? "primary"
              : "secondary"
          }
          busy={busy}
          disabled={busy || offline || !canRun}
          onClick={onRun}
        >
          {busy
            ? t("request.consistency.running")
            : t("request.consistency.run")}
        </Button>
        {!canRun && (
          <span className="muted">
            {t("request.consistency.runUnavailable")}
          </span>
        )}
      </div>
    </Panel>
  );
}
