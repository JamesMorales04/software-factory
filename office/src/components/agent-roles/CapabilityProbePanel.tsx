import { useId } from "react";
import type {
  AgentCapabilityProbeResult,
  AgentModelCapabilities,
  AgentRoleConfigView,
} from "../../coreApi";
import { formatCostMicros, formatTimestamp } from "../../format";
import { useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Panel } from "../ui/Surface";
import { CellLabel, VerificationBadge } from "./AgentRoleBadges";

export interface ProbeErrorView {
  message: string;
  status: number | null;
  code: string | null;
}

export function CapabilityProbePanel({
  role,
  capability,
  busy,
  disabled,
  result,
  error,
  onProbe,
}: {
  role: AgentRoleConfigView;
  capability: AgentModelCapabilities | null;
  busy: boolean;
  disabled: boolean;
  result: AgentCapabilityProbeResult | null;
  error: ProbeErrorView | null;
  onProbe: () => void;
}) {
  const { t, formatNumber, locale } = useI18n();
  const headingId = useId();
  const noteId = useId();
  const route = role.effectiveRoute;
  const canProbe =
    capability !== null && route.provider !== "" && route.model !== "";
  const disabledReason =
    route.provider === "" || route.model === ""
      ? t("agentRoles.probe.configureRoute")
      : capability === null
        ? t("agentRoles.probe.noCapability")
        : null;

  return (
    <Panel
      className="agent-role-capability"
      data-testid="agent-role-capability"
    >
      <div className="section-heading">
        <div>
          <h3 id={headingId}>{t("agentRoles.probe.title")}</h3>
          <p className="muted">{t("agentRoles.probe.description")}</p>
        </div>
        <Button
          type="button"
          size="sm"
          variant="primary"
          busy={busy}
          disabled={!canProbe || busy || disabled}
          aria-describedby={noteId}
          onClick={onProbe}
        >
          {busy ? t("agentRoles.probe.running") : t("agentRoles.probe.run")}
        </Button>
      </div>

      <p className="muted" id={noteId}>
        {t("agentRoles.probe.savedRouteNote", {
          provider: route.provider || "—",
          model: route.model || "—",
        })}
        {disabledReason && <span> {disabledReason}</span>}
      </p>

      {capability === null ? (
        <div className="ui-callout ui-callout--attention" role="status">
          <p>{t("agentRoles.probe.noCapability")}</p>
        </div>
      ) : (
        <div className="agent-role-capability-body">
          <div className="agent-role-capability-state">
            <VerificationBadge state={capability.verificationState} />
            <span className="muted">
              {t("agentRoles.probe.target", {
                provider: capability.provider,
                model: capability.model,
              })}
            </span>
            {capability.lastProbeAt && (
              <span className="muted">
                {t("agentRoles.probe.lastProbe", {
                  date: formatTimestamp(capability.lastProbeAt, locale),
                })}
              </span>
            )}
          </div>
          <table className="agent-role-capability-table">
            <caption className="ui-visually-hidden">
              {t("agentRoles.probe.capabilityTable", {
                role: role.definition.displayName,
              })}
            </caption>
            <thead>
              <tr>
                <th scope="col">{t("agentRoles.probe.capability")}</th>
                <th scope="col">{t("agentRoles.probe.declared")}</th>
                <th scope="col">{t("agentRoles.probe.verified")}</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <th scope="row">{t("agentRoles.probe.structuredOutput")}</th>
                <td>
                  <CellLabel compact>
                    {t("agentRoles.probe.declared")}
                  </CellLabel>
                  {yesNo(capability.declaredSupportsStructuredOutput, t)}
                </td>
                <td>
                  <CellLabel compact>
                    {t("agentRoles.probe.verified")}
                  </CellLabel>
                  {yesNo(capability.verifiedSupportsStructuredOutput, t)}
                </td>
              </tr>
              <tr>
                <th scope="row">{t("agentRoles.probe.toolCalls")}</th>
                <td>
                  <CellLabel compact>
                    {t("agentRoles.probe.declared")}
                  </CellLabel>
                  {yesNo(capability.declaredSupportsToolCalls, t)}
                </td>
                <td>
                  <CellLabel compact>
                    {t("agentRoles.probe.verified")}
                  </CellLabel>
                  {yesNo(capability.verifiedSupportsToolCalls, t)}
                </td>
              </tr>
              <tr>
                <th scope="row">{t("agentRoles.probe.contextTokens")}</th>
                <td>
                  <CellLabel compact>
                    {t("agentRoles.probe.declared")}
                  </CellLabel>
                  {formatNumber(capability.declaredMaxContextTokens)}
                </td>
                <td>
                  <CellLabel compact>
                    {t("agentRoles.probe.verified")}
                  </CellLabel>
                  {t("agentRoles.probe.verifiedValueOnly")}
                </td>
              </tr>
              <tr>
                <th scope="row">{t("agentRoles.probe.maxOutputTokens")}</th>
                <td>
                  <CellLabel compact>
                    {t("agentRoles.probe.declared")}
                  </CellLabel>
                  {formatNumber(capability.declaredMaxOutputTokens)}
                </td>
                <td>
                  <CellLabel compact>
                    {t("agentRoles.probe.verified")}
                  </CellLabel>
                  {t("agentRoles.probe.verifiedValueOnly")}
                </td>
              </tr>
              <tr>
                <th scope="row">{t("agentRoles.probe.declarationSource")}</th>
                <td colSpan={2}>
                  <CellLabel compact>
                    {t("agentRoles.probe.declarationSource")}
                  </CellLabel>
                  <code>{capability.declarationSource}</code>
                </td>
              </tr>
              <tr>
                <th scope="row">{t("agentRoles.probe.verificationSource")}</th>
                <td colSpan={2}>
                  <CellLabel compact>
                    {t("agentRoles.probe.verificationSource")}
                  </CellLabel>
                  {capability.verificationSource === "" ? (
                    <span className="muted">
                      {t("agentRoles.probe.notVerified")}
                    </span>
                  ) : (
                    <>
                      <code>{capability.verificationSource}</code>
                      {capability.verifiedAt !== "" && (
                        <span className="muted">
                          {" "}
                          · {formatTimestamp(capability.verifiedAt, locale)}
                        </span>
                      )}
                    </>
                  )}
                </td>
              </tr>
              <tr>
                <th scope="row">{t("agentRoles.probe.evidenceRef")}</th>
                <td colSpan={2}>
                  <CellLabel compact>
                    {t("agentRoles.probe.evidenceRef")}
                  </CellLabel>
                  {capability.evidenceRef === "" ? (
                    <span className="muted">
                      {t("agentRoles.probe.noEvidence")}
                    </span>
                  ) : (
                    <code>{capability.evidenceRef}</code>
                  )}
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      )}

      {error && (
        <div className="ui-callout ui-callout--danger" role="alert">
          <p>
            {t("agentRoles.probe.error", {
              status: error.status ?? "—",
              code: error.code ?? "—",
              message: error.message,
            })}
          </p>
        </div>
      )}

      {result && (
        <section
          className="agent-role-probe-result"
          aria-live="polite"
          aria-label={t("agentRoles.probe.resultAria")}
        >
          <div className="agent-role-probe-head">
            <Badge
              tone={
                result.probe.status === "PASSED"
                  ? "success"
                  : result.probe.status === "FAILED"
                    ? "danger"
                    : "attention"
              }
            >
              {t("agentRoles.probe.status", { status: result.probe.status })}
            </Badge>
            <Badge tone={result.probe.applied ? "success" : "attention"}>
              {result.probe.applied
                ? t("agentRoles.probe.applied")
                : t("agentRoles.probe.notApplied")}
            </Badge>
            <span className="muted">
              {t("agentRoles.probe.completed", {
                date: formatTimestamp(result.probe.completedAt, locale),
              })}
            </span>
          </div>
          <p>{result.probe.detail}</p>
          <div className="agent-role-probe-grid">
            <div>
              <h4>{t("agentRoles.probe.authorization")}</h4>
              <dl>
                <dt>{t("agentRoles.probe.maxCalls")}</dt>
                <dd>{formatNumber(result.authorization.maxCalls)}</dd>
                <dt>{t("agentRoles.probe.maxInputTokens")}</dt>
                <dd>{formatNumber(result.authorization.maxInputTokens)}</dd>
                <dt>{t("agentRoles.probe.maxOutputTokens")}</dt>
                <dd>{formatNumber(result.authorization.maxOutputTokens)}</dd>
                <dt>{t("agentRoles.probe.maxCost")}</dt>
                <dd>
                  {formatCostMicros(result.authorization.maxCostMicros, locale)}
                </dd>
                <dt>{t("agentRoles.probe.issued")}</dt>
                <dd>
                  {formatTimestamp(result.authorization.issuedAt, locale)}
                </dd>
                <dt>{t("agentRoles.probe.expires")}</dt>
                <dd>
                  {formatTimestamp(result.authorization.expiresAt, locale)}
                </dd>
              </dl>
            </div>
            <div>
              <h4>{t("agentRoles.probe.usage")}</h4>
              <dl>
                <dt>{t("agentRoles.probe.calls")}</dt>
                <dd>{formatNumber(result.probe.calls)}</dd>
                <dt>{t("agentRoles.probe.inputTokens")}</dt>
                <dd>{formatNumber(result.probe.inputTokens)}</dd>
                <dt>{t("agentRoles.probe.outputTokens")}</dt>
                <dd>{formatNumber(result.probe.outputTokens)}</dd>
                <dt>{t("agentRoles.probe.cost")}</dt>
                <dd>{formatCostMicros(result.probe.costMicros, locale)}</dd>
                <dt>{t("agentRoles.probe.usageKnown")}</dt>
                <dd>
                  {result.probe.usageKnown ? t("common.yes") : t("common.no")}
                </dd>
                <dt>{t("agentRoles.probe.actor")}</dt>
                <dd>{result.probe.actor}</dd>
              </dl>
            </div>
          </div>
          <p className="muted">{t("agentRoles.probe.redaction")}</p>
        </section>
      )}
    </Panel>
  );
}

function yesNo(value: boolean, t: ReturnType<typeof useI18n>["t"]): string {
  return value ? t("common.yes") : t("common.no");
}
