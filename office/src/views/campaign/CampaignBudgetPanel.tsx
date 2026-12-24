import type { CampaignStageTelemetryController } from "../../components/office/StageTelemetryPanel";
import { StageTelemetryUsagePanel } from "../../components/office/StageTelemetryPanel";
import { StatusBadge } from "../../components/office/StatusBadge";
import { EmptyState, Panel } from "../../components/ui/Surface";
import type {
  CampaignAuthorization,
  CampaignDetail as CampaignDetailData,
  LeadRequestProjection,
  ProviderSession,
} from "../../coreApi";
import { formatCostMicros, formatTimestamp, shortId } from "../../format";
import { useI18n } from "../../i18n";
import {
  BudgetRow,
  executionModeLabel,
  formatStringList,
} from "./campaignTabs";

export function CampaignBudgetPanel({
  authorization,
  detail,
  sessions,
  lead,
  turnRecords,
  totalInput,
  totalOutput,
  unmeasuredSessions,
  stageTelemetry,
}: {
  authorization: CampaignAuthorization | null;
  detail: CampaignDetailData;
  sessions: ProviderSession[];
  lead: LeadRequestProjection | null;
  turnRecords: number;
  totalInput: number;
  totalOutput: number;
  unmeasuredSessions: ProviderSession[];
  stageTelemetry: CampaignStageTelemetryController;
}) {
  const { t, locale, formatNumber } = useI18n();
  return (
    <>
      <StageTelemetryUsagePanel
        state={stageTelemetry.state}
        refreshing={stageTelemetry.refreshing}
        onRefresh={stageTelemetry.refresh}
      />
      <Panel>
        <div className="section-heading">
          <h2>{t("campaignDetail.budget.title")}</h2>
          <span className="muted">{t("campaignDetail.budget.hint")}</span>
        </div>
        {authorization ? (
          <>
            <p>
              {authorization.authorizationId} · {authorization.riskClass} ·{" "}
              {executionModeLabel(authorization.executionMode, t)} ·{" "}
              {t("campaignDetail.budget.actor", {
                actor: authorization.actor,
              })}
            </p>
            <p className="muted">{authorization.rationale}</p>
            <dl className="detail">
              <BudgetRow
                label={t("campaignDetail.budget.execution")}
                value={executionModeLabel(authorization.executionMode, t)}
              />
              <BudgetRow
                label={t("campaignDetail.budget.schemaVersion")}
                value={String(authorization.schemaVersion)}
              />
              <BudgetRow
                label={t("campaignDetail.budget.route")}
                value={
                  authorization.executionMode === "FIXTURE"
                    ? authorization.provider || authorization.model
                      ? t("campaignDetail.budget.fixtureRoute", {
                          provider: authorization.provider,
                          model: authorization.model,
                          mode:
                            authorization.providerMode ||
                            t("campaignDetail.budget.modeNotSet"),
                        })
                      : t("campaignDetail.budget.fixtureNoProvider")
                    : authorization.provider || authorization.model
                      ? t("campaignDetail.budget.providerRoute", {
                          provider: authorization.provider,
                          model: authorization.model,
                          mode:
                            authorization.providerMode ||
                            t("campaignDetail.budget.modeNotSet"),
                        })
                      : t("campaignDetail.budget.providerNoRoute")
                }
              />
              <BudgetRow
                label={t("campaignDetail.budget.delegation")}
                value={authorization.delegationId || t("common.notSet")}
              />
              <BudgetRow
                label={t("campaignDetail.budget.authorizedPaths")}
                value={formatStringList(authorization.authorizedPaths, t)}
              />
              <BudgetRow
                label={t("campaignDetail.budget.allowedTools")}
                value={formatStringList(authorization.allowedTools, t)}
              />
              {authorization.policy && (
                <>
                  <BudgetRow
                    label={t("campaignDetail.budget.policyId")}
                    value={authorization.policy.policyId}
                  />
                  {authorization.policy.monetaryEnvelopeId !==
                    "urn:factory:no-billable-inference" && (
                    <BudgetRow
                      label={t("campaignDetail.budget.monetaryEnvelope")}
                      value={authorization.policy.monetaryEnvelopeId}
                    />
                  )}
                  <BudgetRow
                    label={t("campaignDetail.budget.scopeHash")}
                    value={shortId(authorization.policy.scopeSha256, 16)}
                  />
                </>
              )}
              <BudgetRow
                label={t("campaignDetail.budget.attempts")}
                value={t("campaignDetail.budget.observedAttempts", {
                  count: detail.attempts.length,
                })}
              />
              <BudgetRow
                label={t("campaignDetail.budget.sessions")}
                value={t("campaignDetail.budget.observedSessions", {
                  count: sessions.length,
                })}
              />
              <BudgetRow
                label={t("campaignDetail.budget.turnRecords")}
                value={t("campaignDetail.budget.turnRecordsObserved", {
                  count: turnRecords,
                })}
              />
              <BudgetRow
                label={t("campaignDetail.budget.inputTokens")}
                value={t("campaignDetail.budget.tokensMeasured", {
                  count: formatNumber(totalInput),
                })}
              />
              <BudgetRow
                label={t("campaignDetail.budget.outputTokens")}
                value={t("campaignDetail.budget.tokensMeasured", {
                  count: formatNumber(totalOutput),
                })}
              />
              <BudgetRow
                label={t("campaignDetail.budget.unmeasuredSessions")}
                value={t("campaignDetail.budget.unmeasuredOf", {
                  count: unmeasuredSessions.length,
                  total: sessions.length,
                })}
              />
            </dl>
            {authorization.schemaVersion === 2 && authorization.policy && (
              <section aria-label={t("campaignDetail.budget.progressTitle")}>
                <h3>{t("campaignDetail.budget.progressTitle")}</h3>
                <dl className="detail">
                  <BudgetRow
                    label={t("campaignDetail.budget.progressEnabled")}
                    value={
                      authorization.policy.progress.enabled
                        ? t("campaignDetail.budget.autonomyEnabled")
                        : t("campaignDetail.budget.autonomyDisabled")
                    }
                  />
                  <BudgetRow
                    label={t("campaignDetail.budget.identicalFailure")}
                    value={String(
                      authorization.policy.progress.identicalFailureThreshold,
                    )}
                  />
                  <BudgetRow
                    label={t("campaignDetail.budget.noDelta")}
                    value={String(
                      authorization.policy.progress.noDeltaThreshold,
                    )}
                  />
                  <BudgetRow
                    label={t("campaignDetail.budget.progressAction")}
                    value={authorization.policy.progress.action}
                  />
                  <BudgetRow
                    label={t("campaignDetail.budget.autonomyTitle")}
                    value={
                      authorization.policy.progress.autonomy?.enabled
                        ? t("campaignDetail.budget.autonomyEnabled")
                        : t("campaignDetail.budget.autonomyDisabled")
                    }
                  />
                  {authorization.policy.progress.autonomy?.enabled && (
                    <>
                      <BudgetRow
                        label="R0"
                        value={t("campaignDetail.budget.autonomyR0", {
                          points:
                            authorization.policy.progress.autonomy
                              .repairPointBudgets[0],
                          cycles:
                            authorization.policy.progress.autonomy
                              .repairCycleBudgets[0],
                        })}
                      />
                      <BudgetRow
                        label="R1"
                        value={t("campaignDetail.budget.autonomyR1", {
                          points:
                            authorization.policy.progress.autonomy
                              .repairPointBudgets[1],
                          cycles:
                            authorization.policy.progress.autonomy
                              .repairCycleBudgets[1],
                        })}
                      />
                    </>
                  )}
                </dl>
              </section>
            )}
            {authorization.schemaVersion === 2 && !authorization.policy && (
              <p className="warning">
                {t("campaignDetail.budget.missingPolicy")}
              </p>
            )}
            <p className="muted">{t("campaignDetail.budget.note")}</p>
          </>
        ) : (
          <p className="muted">{t("campaignDetail.budget.noAuthorization")}</p>
        )}
      </Panel>
      <Panel>
        <div className="section-heading">
          <h2>{t("campaignDetail.budget.leadReservationsTitle")}</h2>
          <span className="muted">
            {t("campaignDetail.budget.leadReservationsHint")}
          </span>
        </div>
        {!lead || lead.model_calls.length === 0 ? (
          <EmptyState
            title={t("campaignDetail.budget.noLeadCallsTitle")}
            description={t("campaignDetail.budget.noLeadCallsDescription")}
          />
        ) : (
          <div className="table-responsive">
            <table>
              <thead>
                <tr>
                  <th>{t("campaignDetail.budget.table.reservation")}</th>
                  <th>{t("campaignDetail.budget.table.role")}</th>
                  <th>{t("campaignDetail.budget.table.route")}</th>
                  <th>{t("campaignDetail.budget.table.state")}</th>
                  <th>{t("campaignDetail.budget.table.usage")}</th>
                  <th>{t("campaignDetail.budget.table.updated")}</th>
                </tr>
              </thead>
              <tbody>
                {lead.model_calls.map((call) => (
                  <tr key={call.reservation_id}>
                    <td
                      data-label={t("campaignDetail.budget.table.reservation")}
                    >
                      <code>{shortId(call.reservation_id)}</code>
                    </td>
                    <td data-label={t("campaignDetail.budget.table.role")}>
                      {call.role}
                    </td>
                    <td data-label={t("campaignDetail.budget.table.route")}>
                      {call.provider}/{call.model}
                    </td>
                    <td data-label={t("campaignDetail.budget.table.state")}>
                      <StatusBadge status={call.state} />
                    </td>
                    <td data-label={t("campaignDetail.budget.table.usage")}>
                      {call.usage_known
                        ? t("campaignDetail.budget.callUsage", {
                            tokens: formatNumber(call.total_tokens),
                            cost: formatCostMicros(call.cost_micros, locale),
                          })
                        : "UNMEASURED"}
                    </td>
                    <td
                      className="muted"
                      data-label={t("campaignDetail.budget.table.updated")}
                    >
                      {formatTimestamp(call.updated_at, locale)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Panel>
    </>
  );
}
