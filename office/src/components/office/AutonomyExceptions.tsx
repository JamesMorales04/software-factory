import { Link } from "react-router-dom";
import type {
  AutonomyExceptionRecord,
  AutonomyExceptionStatus,
} from "../../coreApi";
import { shortId } from "../../format";
import { type MessageKey, useI18n } from "../../i18n";
import { Badge, type BadgeTone } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Textarea } from "../ui/Field";
import { Panel } from "../ui/Surface";

const STATUS_TONE: Record<AutonomyExceptionStatus, BadgeTone> = {
  PENDING: "attention",
  APPROVED: "success",
  DENIED: "danger",
  EXPIRED: "muted",
  CANCELLED: "muted",
};

const KIND_KEYS: Record<AutonomyExceptionRecord["kind"], MessageKey> = {
  RESERVED_ACTION: "autonomy.kind.RESERVED_ACTION",
  EXTERNAL_EFFECT: "autonomy.kind.EXTERNAL_EFFECT",
  OVER_BUDGET: "autonomy.kind.OVER_BUDGET",
  AMBIGUITY: "autonomy.kind.AMBIGUITY",
  POLICY_OUTSIDE_ENVELOPE: "autonomy.kind.POLICY_OUTSIDE_ENVELOPE",
};

const STATUS_KEYS: Record<AutonomyExceptionStatus, MessageKey> = {
  PENDING: "autonomy.status.PENDING",
  APPROVED: "autonomy.status.APPROVED",
  DENIED: "autonomy.status.DENIED",
  EXPIRED: "autonomy.status.EXPIRED",
  CANCELLED: "autonomy.status.CANCELLED",
};

function exceptionParameters(parameters: Record<string, string>): string {
  const entries = Object.entries(parameters).sort(([left], [right]) =>
    left.localeCompare(right),
  );
  return entries.map(([key, value]) => `${key}=${value}`).join(" · ");
}

export function AutonomyExceptionSummary({
  exception,
}: {
  exception: AutonomyExceptionRecord;
}) {
  const { t, formatDate } = useI18n();
  const parameters = exceptionParameters(exception.parameters);
  return (
    <dl className="request-facts">
      <div>
        <dt>{t("autonomy.fields.effect")}</dt>
        <dd>
          <code>{exception.effect}</code>
        </dd>
      </div>
      <div>
        <dt>{t("autonomy.fields.kind")}</dt>
        <dd>{t(KIND_KEYS[exception.kind])}</dd>
      </div>
      <div>
        <dt>{t("autonomy.fields.status")}</dt>
        <dd>
          <Badge tone={STATUS_TONE[exception.status]}>
            {t(STATUS_KEYS[exception.status])}
          </Badge>
        </dd>
      </div>
      <div>
        <dt>{t("autonomy.fields.risk")}</dt>
        <dd>
          {exception.riskClass}
          {exception.external ? ` · ${t("autonomy.fields.external")}` : ""}
        </dd>
      </div>
      <div>
        <dt>{t("autonomy.fields.parameters")}</dt>
        <dd>
          {parameters === "" ? (
            <span className="muted">{t("autonomy.fields.noParameters")}</span>
          ) : (
            <code>{parameters}</code>
          )}
        </dd>
      </div>
      <div>
        <dt>{t("autonomy.fields.digest")}</dt>
        <dd>
          <code title={exception.draftDigest}>{exception.draftDigest}</code>
        </dd>
      </div>
      <div>
        <dt>{t("autonomy.fields.expires")}</dt>
        <dd>
          {exception.expiresAt
            ? formatDate(exception.expiresAt)
            : t("autonomy.fields.noExpiry")}
        </dd>
      </div>
    </dl>
  );
}

/**
 * Request-bound exception history. Decisions happen only in the Decision
 * Inbox; this surface never implies approval and links to the real Core-backed
 * decision surface.
 */
export function RequestAutonomyExceptions({
  exceptions,
}: {
  exceptions: AutonomyExceptionRecord[];
}) {
  const { t } = useI18n();
  if (exceptions.length === 0) return null;
  return (
    <Panel className="request-panel" data-testid="request-autonomy-exceptions">
      <div className="section-heading">
        <h2>{t("autonomy.request.title")}</h2>
        <Link
          className="ui-button ui-button--secondary ui-button--sm"
          to="/inbox"
        >
          {t("autonomy.request.openInbox")}
        </Link>
      </div>
      <p className="muted">{t("autonomy.request.description")}</p>
      <ul className="request-autonomy-exceptions">
        {exceptions.map((exception) => (
          <li
            key={exception.id}
            data-testid={`request-autonomy-exception-${exception.id}`}
          >
            <div className="section-heading">
              <strong>{t("autonomy.fields.effect")}</strong>
              <Badge tone={STATUS_TONE[exception.status]}>
                {t(STATUS_KEYS[exception.status])}
              </Badge>
              <span className="muted">
                {exception.kind.replaceAll("_", " ").toLowerCase()}
              </span>
            </div>
            <p>
              <code>{exception.effect}</code>
              {Object.keys(exception.parameters).length > 0 && (
                <>
                  {" · "}
                  <code>{exceptionParameters(exception.parameters)}</code>
                </>
              )}
            </p>
            <p className="muted">{exception.rationale}</p>
            {exception.decisionReason && (
              <p className="muted">
                {t("autonomy.fields.decisionReason")}:{" "}
                {exception.decisionReason}
              </p>
            )}
            <p className="muted">
              {t("autonomy.fields.digest")}:{" "}
              <code title={exception.draftDigest}>
                {exception.draftDigest.slice(0, 16)}…
              </code>
            </p>
          </li>
        ))}
      </ul>
    </Panel>
  );
}

/**
 * Operator decision list for pending exceptions. Each form submits the exact
 * loaded draft digest and a reason; Core's decision is digest-bound, one-way
 * and idempotent. A stale/expired/already-decided conflict reloads the list and
 * shows a typed status instead of silently retrying.
 */
export function PendingAutonomyExceptions({
  exceptions,
  loading,
  error,
  busyId,
  notices,
  reasons,
  reasonErrors,
  onReasonChange,
  onDecide,
  onRetry,
}: {
  exceptions: AutonomyExceptionRecord[];
  loading: boolean;
  error: string | null;
  busyId: string | null;
  notices: Record<string, string>;
  reasons: Record<string, string>;
  reasonErrors: Record<string, string | undefined>;
  onReasonChange: (id: string, value: string) => void;
  onDecide: (
    exception: AutonomyExceptionRecord,
    decision: "APPROVE" | "DENY",
  ) => void;
  onRetry: () => void;
}) {
  const { t } = useI18n();
  return (
    <Panel className="decision-section" data-testid="autonomy-exceptions-panel">
      <div className="section-heading">
        <h2>{t("autonomy.inbox.title")}</h2>
        <span className="muted">{t("autonomy.inbox.hint")}</span>
      </div>
      <p className="muted">{t("autonomy.inbox.description")}</p>
      {error && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{error}</p>
          <Button size="sm" variant="secondary" onClick={onRetry}>
            {t("common.retry")}
          </Button>
        </div>
      )}
      {loading && exceptions.length === 0 ? (
        <p className="muted" role="status">
          {t("autonomy.inbox.loading")}
        </p>
      ) : exceptions.length === 0 ? (
        <p className="muted" role="status">
          {t("autonomy.inbox.empty")}
        </p>
      ) : (
        <div className="decision-list">
          {exceptions.map((exception) => {
            const reasonId = `autonomy-reason-${exception.id}`;
            const busy = busyId === exception.id;
            const canonicalDigest = exception.draftDigest.slice(0, 16);
            return (
              <article
                key={exception.id}
                className="ui-panel decision-card"
                data-testid={`autonomy-exception-${exception.id}`}
              >
                <div className="section-heading">
                  <h3>
                    {t(KIND_KEYS[exception.kind])} ·{" "}
                    <code>{exception.effect}</code>
                  </h3>
                  <Badge tone="attention">{t("autonomy.status.PENDING")}</Badge>
                </div>
                <p className="muted">
                  {t("autonomy.inbox.projectRequest", {
                    project: shortId(exception.projectId),
                    request: exception.requestId
                      ? shortId(exception.requestId)
                      : t("autonomy.fields.projectScoped"),
                  })}
                </p>
                <AutonomyExceptionSummary exception={exception} />
                <div className="ui-callout ui-callout--attention" role="note">
                  <p>{exception.rationale}</p>
                  <p>
                    {t("autonomy.inbox.exactDigestNote", {
                      digest: canonicalDigest,
                    })}
                  </p>
                </div>
                {exception.forbiddenEffect && (
                  <p className="ui-callout ui-callout--danger" role="alert">
                    {t("autonomy.inbox.forbidden")}
                  </p>
                )}
                <Textarea
                  id={reasonId}
                  label={t("autonomy.fields.decisionReason")}
                  value={reasons[exception.id] ?? ""}
                  onChange={(event) =>
                    onReasonChange(exception.id, event.target.value)
                  }
                  placeholder={t("autonomy.inbox.reasonPlaceholder")}
                  error={reasonErrors[exception.id] ?? null}
                  rows={2}
                  disabled={busy || exception.forbiddenEffect}
                />
                <div className="request-form-actions">
                  <Button
                    variant="primary"
                    busy={busy}
                    disabled={busy || exception.forbiddenEffect}
                    onClick={() => onDecide(exception, "APPROVE")}
                  >
                    {busy
                      ? t("autonomy.inbox.submitting")
                      : t("autonomy.inbox.approve")}
                  </Button>
                  <Button
                    variant="secondary"
                    busy={busy}
                    disabled={busy || exception.forbiddenEffect}
                    onClick={() => onDecide(exception, "DENY")}
                  >
                    {t("autonomy.inbox.deny")}
                  </Button>
                </div>
                {notices[exception.id] && (
                  <p className="notice" role="status" aria-live="polite">
                    {notices[exception.id]}
                  </p>
                )}
              </article>
            );
          })}
        </div>
      )}
    </Panel>
  );
}
