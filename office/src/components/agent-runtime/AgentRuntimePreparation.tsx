import { useEffect, useRef } from "react";
import type { AgentFactsDto, AgentRuntimeStateDto } from "../../coreApi";
import { formatTimestamp } from "../../format";
import { type MessageKey, useI18n } from "../../i18n";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Panel } from "../ui/Surface";

const STAGE_KEYS: Record<string, MessageKey> = {
  INTAKE: "agentRuntime.stage.INTAKE",
  TRIAGE: "agentRuntime.stage.TRIAGE",
  PLANNING: "agentRuntime.stage.PLANNING",
  SPECIFICATION: "agentRuntime.stage.SPECIFICATION",
  IMPLEMENTATION: "agentRuntime.stage.IMPLEMENTATION",
  REVIEW: "agentRuntime.stage.REVIEW",
  SUPERVISION: "agentRuntime.stage.SUPERVISION",
  DELIVERY: "agentRuntime.stage.DELIVERY",
  TERMINAL: "agentRuntime.stage.TERMINAL",
};

function stageLabel(stage: string, t: ReturnType<typeof useI18n>["t"]): string {
  const key = STAGE_KEYS[stage];
  return key ? t(key) : stage.replaceAll("_", " ");
}

export function AgentRuntimePreparation({
  campaignId,
  campaignStatus,
  facts,
  state,
  openHandoffCount,
  blockedReason,
  confirming,
  busy,
  error,
  notice,
  onRequestPrepare,
  onConfirmPrepare,
  onCancelPrepare,
}: {
  campaignId: string;
  campaignStatus: string;
  facts: AgentFactsDto | null;
  state: AgentRuntimeStateDto | null;
  openHandoffCount: number;
  blockedReason: string | null;
  confirming: boolean;
  busy: boolean;
  error: string | null;
  notice: string | null;
  onRequestPrepare: () => void;
  onConfirmPrepare: () => void;
  onCancelPrepare: () => void;
}) {
  const { t, locale } = useI18n();
  const confirmRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!confirming) return;
    confirmRef.current?.focus();
  }, [confirming]);

  const stage = state?.stage ?? "NOT_RECORDED";
  return (
    <Panel className="agent-runtime-preparation">
      <div className="section-heading">
        <h2>{t("agentRuntime.prepare.title")}</h2>
        <span className="muted">
          {t("agentRuntime.prepare.openHandoffCount", {
            count: openHandoffCount,
          })}
        </span>
      </div>
      <dl className="agent-runtime-facts agent-runtime-facts--compact">
        <div>
          <dt>{t("agentRuntime.prepare.campaignStatus")}</dt>
          <dd>
            <Badge tone={campaignStatus === "AUTHORIZED" ? "info" : "neutral"}>
              {campaignStatus}
            </Badge>
          </dd>
        </div>
        <div>
          <dt>{t("agentRuntime.prepare.stage")}</dt>
          <dd>
            <Badge tone={stage === "IMPLEMENTATION" ? "success" : "accent"}>
              {stageLabel(stage, t)}
            </Badge>
          </dd>
        </div>
        <div>
          <dt>{t("agentRuntime.prepare.facts")}</dt>
          <dd>
            {facts ? (
              <span>
                {t("agentRuntime.prepare.factsFrozenAt", {
                  date: formatTimestamp(
                    facts.preparedAt ?? facts.createdAt,
                    locale,
                  ),
                })}
              </span>
            ) : (
              <span>
                <span className="muted">
                  {t("agentRuntime.prepare.factsNotFrozen")}
                </span>
                <span className="agent-runtime-note">
                  {t("agentRuntime.prepare.factsWillFreeze")}
                </span>
              </span>
            )}
          </dd>
        </div>
        <div>
          <dt>{t("agentRuntime.prepare.runtime")}</dt>
          <dd>
            {state ? (
              <span className="agent-runtime-badge-row">
                <Badge tone={state.paused ? "attention" : "success"}>
                  {state.paused
                    ? t("agentRuntime.prepare.paused")
                    : t("agentRuntime.prepare.running")}
                </Badge>
                {state.hardStop && (
                  <Badge tone="danger">
                    {t("agentRuntime.prepare.hardStop")}
                  </Badge>
                )}
                <span className="muted">
                  {t("agentRuntime.prepare.updatedAt", {
                    date: formatTimestamp(state.updatedAt, locale),
                  })}
                </span>
              </span>
            ) : (
              <span className="muted">
                {t("agentRuntime.prepare.stateMissing")}
              </span>
            )}
          </dd>
        </div>
      </dl>

      {state?.pauseReason ? (
        <p className="warning">
          {t("agentRuntime.prepare.pauseReason", {
            reason: state.pauseReason,
          })}
        </p>
      ) : null}

      {notice && (
        <p className="ui-callout ui-callout--success" role="status">
          {notice}
        </p>
      )}
      {error && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {error}
        </p>
      )}

      {confirming ? (
        <section
          className="ui-callout ui-callout--attention agent-runtime-confirm"
          aria-label={t("agentRuntime.prepare.confirmTitle")}
        >
          <h3>{t("agentRuntime.prepare.confirmTitle")}</h3>
          <p>
            {t("agentRuntime.prepare.confirmCampaign", {
              campaignId,
            })}
          </p>
          <p>{t("agentRuntime.prepare.confirmBody")}</p>
          <p className="muted">{t("agentRuntime.prepare.confirmCost")}</p>
          <p className="muted">{t("agentRuntime.prepare.confirmGates")}</p>
          <p className="muted">
            {t("agentRuntime.prepare.confirmNoAuthority")}
          </p>
          <div className="row">
            <Button
              ref={confirmRef}
              variant="primary"
              busy={busy}
              disabled={busy}
              onClick={onConfirmPrepare}
            >
              {busy
                ? t("agentRuntime.prepare.busy")
                : t("agentRuntime.prepare.confirmAction")}
            </Button>
            <Button disabled={busy} onClick={onCancelPrepare}>
              {t("agentRuntime.common.cancel")}
            </Button>
          </div>
        </section>
      ) : (
        <div className="agent-runtime-action">
          <Button
            variant="primary"
            busy={busy}
            disabled={busy || blockedReason !== null}
            aria-describedby={
              blockedReason ? "agent-runtime-prepare-reason" : undefined
            }
            onClick={onRequestPrepare}
          >
            {busy
              ? t("agentRuntime.prepare.busy")
              : t("agentRuntime.prepare.button")}
          </Button>
          {blockedReason && (
            <p className="muted" id="agent-runtime-prepare-reason">
              {blockedReason}
            </p>
          )}
        </div>
      )}
    </Panel>
  );
}
