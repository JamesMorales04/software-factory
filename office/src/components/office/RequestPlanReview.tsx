import { useState } from "react";
import {
  CoreApiError,
  coreApi,
  type PlanReviewRecord,
  recordedPlanReview,
} from "../../coreApi";
import { useI18n } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { Button } from "../ui/Button";
import { Textarea } from "../ui/Field";
import { Panel } from "../ui/Surface";

/**
 * Owner plan-review decision rendered beside the request's planning status so
 * the blocker and the action live in the same workspace. Core remains the
 * authority: the decision binds the exact revision and hash, and Office only
 * acknowledges it when Core confirms the recorded review.
 */
export function RequestPlanReview({
  requestId,
  review,
  materialsReady,
  revisitable,
  onChanged,
}: {
  requestId: string;
  review: PlanReviewRecord;
  materialsReady: boolean;
  revisitable: boolean;
  onChanged: () => void;
}) {
  const { t } = useI18n();
  const [rationale, setRationale] = useState("");
  const [busy, setBusy] = useState<
    "APPROVE" | "CHANGES_REQUESTED" | "REJECT" | null
  >(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  async function decide(decision: "APPROVE" | "CHANGES_REQUESTED" | "REJECT") {
    if (rationale.trim() === "") {
      setError(t("director.planning.rationaleRequired"));
      return;
    }
    const planRevision = review.planRevision;
    setBusy(decision);
    setError(null);
    setNotice(null);
    try {
      const outcome = await coreApi.reviewAgenticPlan(requestId, {
        planRevision,
        planSha256: review.planSha256,
        decision,
        rationale: rationale.trim(),
      });
      const confirmed =
        outcome.reviewRecorded === true &&
        outcome.review?.planRevision === planRevision;
      if (!confirmed) {
        onChanged();
        setNotice(t("director.planning.reviewNotConfirmed"));
        return;
      }
      setRationale("");
      onChanged();
      setNotice(
        outcome.environmentBlocked === true
          ? t("director.planning.reviewRecordedEnvironmentBlocked")
          : t("director.planning.reviewSuccess"),
      );
    } catch (cause) {
      const recorded = recordedPlanReview(cause);
      if (recorded !== null && recorded.reviewRevision === planRevision) {
        setRationale("");
        onChanged();
        setNotice(
          t("director.planning.reviewRecordedPreparationPending", {
            detail: recorded.message,
          }),
        );
        return;
      }
      const code = cause instanceof CoreApiError ? cause.code : null;
      if (
        code === "PLAN_REVIEW_STALE" ||
        code === "PLAN_NOT_READY" ||
        code === "INTAKE_WITHDRAWN"
      ) {
        onChanged();
      }
      setError(errorMessage(cause, t("director.planning.reviewError")));
    } finally {
      setBusy(null);
    }
  }

  return (
    <Panel
      className="request-panel request-plan-review"
      data-testid="request-plan-review"
    >
      <div className="section-heading">
        <h2>{t("director.planning.title")}</h2>
        <span className="muted">
          {t("director.planning.revision")}: {review.planRevision}
        </span>
      </div>
      <p className="muted">
        {revisitable
          ? t("director.planning.reviewRevisit", {
              status: review.status,
            })
          : t("director.planning.reviewPending")}
      </p>
      <p className="muted">{review.rationale}</p>
      {error && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {error}
        </p>
      )}
      {notice && (
        <p className="notice" role="status">
          {notice}
        </p>
      )}
      <div className="request-plan-review-form">
        <Textarea
          label={t("director.planning.reviewRationale")}
          value={rationale}
          onChange={(event) => setRationale(event.target.value)}
          help={
            revisitable
              ? t("director.planning.revisitRationaleHelp")
              : undefined
          }
          disabled={busy !== null}
          rows={2}
        />
        <div className="request-form-actions">
          <Button
            size="sm"
            busy={busy === "APPROVE"}
            disabled={busy !== null || !materialsReady}
            onClick={() => void decide("APPROVE")}
          >
            {t("director.planning.approve")}
          </Button>
          <Button
            size="sm"
            variant="secondary"
            busy={busy === "CHANGES_REQUESTED"}
            disabled={busy !== null}
            onClick={() => void decide("CHANGES_REQUESTED")}
          >
            {t("director.planning.requestChanges")}
          </Button>
          <Button
            size="sm"
            variant="danger"
            busy={busy === "REJECT"}
            disabled={busy !== null}
            onClick={() => void decide("REJECT")}
          >
            {t("director.planning.reject")}
          </Button>
        </div>
      </div>
    </Panel>
  );
}
