import type { ReactNode } from "react";
import type {
  AgentCapabilityVerificationState,
  AgentConcurrencyLimitSource,
  AgentConfigAuditEntry,
  AgentValueSource,
} from "../../coreApi";
import { formatTimestamp } from "../../format";
import { type MessageKey, useI18n } from "../../i18n";
import { Badge, type BadgeTone } from "../ui/Badge";
import { Button } from "../ui/Button";

const SOURCE_KEYS: Record<AgentValueSource, MessageKey> = {
  EXPLICIT: "agentRoles.source.EXPLICIT",
  DEFAULT: "agentRoles.source.DEFAULT",
  SEEDED_DEFAULT: "agentRoles.source.SEEDED_DEFAULT",
  POLICY_CEILING: "agentRoles.source.POLICY_CEILING",
  MODEL_CAPABILITY: "agentRoles.source.MODEL_CAPABILITY",
  ROLE_DEFINITION: "agentRoles.source.ROLE_DEFINITION",
};

const SOURCE_TONES: Record<AgentValueSource, BadgeTone> = {
  EXPLICIT: "accent",
  DEFAULT: "info",
  SEEDED_DEFAULT: "neutral",
  POLICY_CEILING: "attention",
  MODEL_CAPABILITY: "attention",
  ROLE_DEFINITION: "neutral",
};

export function CellLabel({
  children,
  compact = false,
}: {
  children: ReactNode;
  compact?: boolean;
}) {
  return (
    <span
      className={
        compact ? "agent-role-cell-label-compact" : "agent-role-cell-label"
      }
    >
      {children}
    </span>
  );
}

export function SourceBadge({ source }: { source: AgentValueSource }) {
  const { t } = useI18n();
  return <Badge tone={SOURCE_TONES[source]}>{t(SOURCE_KEYS[source])}</Badge>;
}

export function VerificationBadge({
  state,
}: {
  state: AgentCapabilityVerificationState;
}) {
  const { t } = useI18n();
  const tone: BadgeTone =
    state === "VERIFIED"
      ? "success"
      : state === "FAILED"
        ? "danger"
        : state === "PARTIAL"
          ? "attention"
          : "neutral";
  const key: MessageKey =
    state === "VERIFIED"
      ? "agentRoles.capability.VERIFIED"
      : state === "FAILED"
        ? "agentRoles.capability.FAILED"
        : state === "PARTIAL"
          ? "agentRoles.capability.PARTIAL"
          : "agentRoles.capability.UNVERIFIED";
  return <Badge tone={tone}>{t(key)}</Badge>;
}

export function ConcurrencySourceLabel({
  source,
}: {
  source: AgentConcurrencyLimitSource;
}) {
  const { t } = useI18n();
  const key: MessageKey =
    source === "ROLE"
      ? "agentRoles.concurrency.ROLE"
      : source === "IMPLEMENTER_POLICY"
        ? "agentRoles.concurrency.IMPLEMENTER_POLICY"
        : "agentRoles.concurrency.REVIEWER_POLICY";
  return <span className="muted">{t(key)}</span>;
}

export function RoleFieldMeta({
  source,
  effective,
}: {
  source: AgentValueSource;
  effective?: ReactNode;
}) {
  return (
    <span className="agent-role-field-meta">
      <SourceBadge source={source} />
      {effective !== undefined && <span className="muted">{effective}</span>}
    </span>
  );
}

export function AuditList({
  title,
  entries,
  error,
  loading,
  onRetry,
}: {
  title: string;
  entries: AgentConfigAuditEntry[] | null;
  error: string | null;
  loading: boolean;
  onRetry: () => void;
}) {
  const { t, locale } = useI18n();
  return (
    <details className="agent-role-audit">
      <summary>
        {entries === null
          ? title
          : t("agentRoles.audit.title", {
              title,
              count: entries.length,
            })}
      </summary>
      {loading && (
        <p className="muted" role="status">
          {t("agentRoles.audit.loading")}
        </p>
      )}
      {error && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>{t("agentRoles.audit.error", { error })}</p>
          <Button size="sm" onClick={onRetry}>
            {t("common.retry")}
          </Button>
        </div>
      )}
      {!loading && !error && entries !== null && entries.length === 0 && (
        <p className="muted">{t("agentRoles.audit.empty")}</p>
      )}
      {!loading && !error && entries !== null && entries.length > 0 && (
        <div className="agent-role-audit-table">
          <table>
            <caption className="ui-visually-hidden">{title}</caption>
            <thead>
              <tr>
                <th scope="col">{t("agentRoles.audit.action")}</th>
                <th scope="col">{t("agentRoles.audit.actor")}</th>
                <th scope="col">{t("agentRoles.audit.detail")}</th>
                <th scope="col">{t("agentRoles.audit.subject")}</th>
                <th scope="col">{t("agentRoles.audit.time")}</th>
              </tr>
            </thead>
            <tbody>
              {entries.map((entry) => (
                <tr key={entry.auditId}>
                  <td>
                    <CellLabel>{t("agentRoles.audit.action")}</CellLabel>
                    {entry.action}
                  </td>
                  <td>
                    <CellLabel>{t("agentRoles.audit.actor")}</CellLabel>
                    {entry.actor}
                  </td>
                  <td>
                    <CellLabel>{t("agentRoles.audit.detail")}</CellLabel>
                    {entry.detail}
                  </td>
                  <td>
                    <CellLabel>{t("agentRoles.audit.subject")}</CellLabel>
                    {entry.role ?? entry.policy ?? entry.subject}
                  </td>
                  <td className="muted">
                    <CellLabel>{t("agentRoles.audit.time")}</CellLabel>
                    {formatTimestamp(entry.createdAt, locale)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </details>
  );
}

export function RoleBlockerList({
  blockers,
}: {
  blockers: Array<{ code: string; field: string; message: string }>;
}) {
  const { t } = useI18n();
  if (blockers.length === 0) return null;
  return (
    <div className="ui-callout ui-callout--attention" role="status">
      <p>{t("agentRoles.blockers.title")}</p>
      <ul className="agent-role-blockers">
        {blockers.map((blocker) => (
          <li key={`${blocker.code}:${blocker.field}`}>
            <code>{blocker.code}</code> <span>{blocker.field}</span>
            <span className="muted"> — {blocker.message}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}
