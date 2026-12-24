import type { AgentRoleUsageDto } from "../../coreApi";
import { formatCostMicros, formatTimestamp, shortId } from "../../format";
import { useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { EmptyState, Panel } from "../ui/Surface";
import { mapSummary, summarizeUsage } from "./agentRuntimeFormat";

export function AgentRuntimeUsage({ usage }: { usage: AgentRoleUsageDto[] }) {
  const { t, locale, formatNumber } = useI18n();
  const summaries = summarizeUsage(usage);

  return (
    <Panel>
      <div className="section-heading">
        <h2>{t("agentRuntime.usage.title")}</h2>
        <span className="muted">{t("agentRuntime.usage.hint")}</span>
      </div>
      <p className="muted">{t("agentRuntime.usage.knownOnly")}</p>
      {usage.length === 0 ? (
        <EmptyState
          title={t("agentRuntime.usage.emptyTitle")}
          description={t("agentRuntime.usage.emptyDescription")}
        />
      ) : (
        <>
          <div className="agent-runtime-usage-grid">
            {summaries.map((summary) => (
              <section
                className="agent-runtime-usage-card"
                key={summary.role}
                aria-label={t("agentRuntime.usage.roleSummary", {
                  role: summary.role,
                })}
              >
                <h3>{summary.role}</h3>
                <Badge
                  tone={
                    summary.measuredCalls === summary.calls
                      ? "success"
                      : "attention"
                  }
                >
                  {summary.measuredCalls === summary.calls
                    ? t("agentRuntime.usage.measured")
                    : t("agentRuntime.usage.partial", {
                        measured: summary.measuredCalls,
                        total: summary.calls,
                      })}
                </Badge>
                <dl className="agent-runtime-facts agent-runtime-facts--compact">
                  <div>
                    <dt>{t("agentRuntime.usage.calls")}</dt>
                    <dd>{summary.calls}</dd>
                  </div>
                  <div>
                    <dt>{t("agentRuntime.usage.inputTokens")}</dt>
                    <dd>{formatNumber(summary.inputTokens)}</dd>
                  </div>
                  <div>
                    <dt>{t("agentRuntime.usage.outputTokens")}</dt>
                    <dd>{formatNumber(summary.outputTokens)}</dd>
                  </div>
                  <div>
                    <dt>{t("agentRuntime.usage.cost")}</dt>
                    <dd>{formatCostMicros(summary.costMicros, locale)}</dd>
                  </div>
                  <div>
                    <dt>{t("agentRuntime.usage.latency")}</dt>
                    <dd>
                      {t("agentRuntime.usage.latencyValue", {
                        value: formatNumber(summary.latencyMs),
                      })}
                    </dd>
                  </div>
                  <div>
                    <dt>{t("agentRuntime.usage.outcomes")}</dt>
                    <dd>{mapSummary(summary.outcomes)}</dd>
                  </div>
                </dl>
              </section>
            ))}
          </div>
          <div className="table-responsive">
            <table>
              <caption className="ui-visually-hidden">
                {t("agentRuntime.usage.caption")}
              </caption>
              <thead>
                <tr>
                  <th>{t("agentRuntime.usage.role")}</th>
                  <th>{t("agentRuntime.usage.route")}</th>
                  <th>{t("agentRuntime.usage.purpose")}</th>
                  <th>{t("agentRuntime.usage.tokens")}</th>
                  <th>{t("agentRuntime.usage.cost")}</th>
                  <th>{t("agentRuntime.usage.latency")}</th>
                  <th>{t("agentRuntime.usage.measured")}</th>
                  <th>{t("agentRuntime.usage.outcome")}</th>
                  <th>{t("agentRuntime.usage.session")}</th>
                  <th>{t("agentRuntime.usage.createdAt")}</th>
                </tr>
              </thead>
              <tbody>
                {usage.map((entry, index) => (
                  // biome-ignore lint/suspicious/noArrayIndexKey: AgentRoleUsageDto has no stable id; the ledger is append-only and not reordered.
                  <tr key={`${entry.role}:${entry.createdAt}:${index}`}>
                    <td data-label={t("agentRuntime.usage.role")}>
                      <strong>{entry.role}</strong>
                      <span className="agent-runtime-note">
                        {t("agentRuntime.usage.routeRevision", {
                          revision: entry.routeRevision,
                        })}
                      </span>
                      <span className="agent-runtime-note">
                        {t("agentRuntime.usage.definitionRevision", {
                          revision: entry.roleDefinitionRevision,
                        })}
                      </span>
                      <span className="agent-runtime-note">
                        {t("agentRuntime.sessions.promptBundle", {
                          revision:
                            entry.promptBundleRevision ??
                            t("agentRuntime.value.notRecorded"),
                          hash: entry.promptBundleSha256
                            ? shortId(entry.promptBundleSha256, 12)
                            : t("agentRuntime.value.notRecorded"),
                        })}
                      </span>
                      <span className="agent-runtime-note">
                        {t("agentRuntime.sessions.outputSchema", {
                          schema:
                            entry.schemaId ??
                            t("agentRuntime.value.notRecorded"),
                          hash: entry.schemaSha256
                            ? shortId(entry.schemaSha256, 12)
                            : t("agentRuntime.value.notRecorded"),
                        })}
                      </span>
                      <span className="agent-runtime-note">
                        {t("agentRuntime.sessions.skills", {
                          skills:
                            entry.skillRevisions.length === 0
                              ? t("agentRuntime.value.none")
                              : entry.skillRevisions
                                  .map(
                                    (skill) =>
                                      `${skill.skillId}@${skill.revisionId.slice(0, 8)}`,
                                  )
                                  .join(", "),
                        })}
                      </span>
                      <span className="agent-runtime-note">
                        {t("agentRuntime.sessions.reviewer", {
                          reviewer:
                            entry.reviewerMode || entry.reviewerSpecialization
                              ? `${entry.reviewerMode ?? "—"}${
                                  entry.reviewerSpecialization
                                    ? ` · ${entry.reviewerSpecialization}`
                                    : ""
                                }`
                              : t("agentRuntime.value.notRecorded"),
                        })}
                      </span>
                    </td>
                    <td data-label={t("agentRuntime.usage.route")}>
                      <code>
                        {entry.provider}/{entry.model}
                      </code>
                    </td>
                    <td data-label={t("agentRuntime.usage.purpose")}>
                      {entry.purpose || t("agentRuntime.value.notRecorded")}
                    </td>
                    <td data-label={t("agentRuntime.usage.tokens")}>
                      {entry.usageKnown
                        ? t("agentRuntime.usage.tokenValue", {
                            input: formatNumber(entry.inputTokens),
                            output: formatNumber(entry.outputTokens),
                          })
                        : "—"}
                    </td>
                    <td data-label={t("agentRuntime.usage.cost")}>
                      {entry.usageKnown
                        ? formatCostMicros(entry.costMicros, locale)
                        : "—"}
                    </td>
                    <td data-label={t("agentRuntime.usage.latency")}>
                      {entry.usageKnown
                        ? t("agentRuntime.usage.latencyValue", {
                            value: formatNumber(entry.latencyMs),
                          })
                        : "—"}
                    </td>
                    <td data-label={t("agentRuntime.usage.measured")}>
                      <Badge tone={entry.usageKnown ? "success" : "attention"}>
                        {entry.usageKnown
                          ? t("agentRuntime.usage.measured")
                          : t("agentRuntime.usage.unmeasured")}
                      </Badge>
                    </td>
                    <td data-label={t("agentRuntime.usage.outcome")}>
                      {entry.outcome}
                    </td>
                    <td data-label={t("agentRuntime.usage.session")}>
                      {entry.sessionId ? (
                        <code>{shortId(entry.sessionId)}</code>
                      ) : (
                        t("agentRuntime.value.none")
                      )}
                      {entry.handoffId && (
                        <span className="agent-runtime-note">
                          {t("agentRuntime.usage.handoff", {
                            id: shortId(entry.handoffId),
                          })}
                        </span>
                      )}
                    </td>
                    <td
                      className="muted"
                      data-label={t("agentRuntime.usage.createdAt")}
                    >
                      {formatTimestamp(entry.createdAt, locale)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
      <p className="muted">{t("agentRuntime.usage.notCap")}</p>
    </Panel>
  );
}
