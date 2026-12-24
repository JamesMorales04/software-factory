import { useEffect } from "react";
import type {
  AgentDecisionDto,
  AgentFindingDto,
  AgentProposalDto,
  AgentSupervisionDto,
} from "../../coreApi";
import { formatTimestamp, shortId } from "../../format";
import { useI18n } from "../../i18n";
import { StatusBadge } from "../office/StatusBadge";
import { Badge } from "../ui/Badge";
import { Button } from "../ui/Button";
import { Textarea } from "../ui/Field";
import { EmptyState, Panel } from "../ui/Surface";
import { DECIDABLE_PROPOSAL_STATES } from "./agentRuntimeFormat";

function Findings({ findings }: { findings: AgentFindingDto[] }) {
  const { t, locale } = useI18n();
  if (findings.length === 0) {
    return <p className="muted">{t("agentRuntime.supervision.noFindings")}</p>;
  }
  return (
    <div className="table-responsive">
      <table>
        <caption className="ui-visually-hidden">
          {t("agentRuntime.supervision.findingsCaption")}
        </caption>
        <thead>
          <tr>
            <th>{t("agentRuntime.supervision.finding")}</th>
            <th>{t("agentRuntime.supervision.trigger")}</th>
            <th>{t("agentRuntime.supervision.severity")}</th>
            <th>{t("agentRuntime.supervision.summary")}</th>
            <th>{t("agentRuntime.supervision.confidence")}</th>
            <th>{t("agentRuntime.supervision.policyRevision")}</th>
            <th>{t("agentRuntime.supervision.createdAt")}</th>
          </tr>
        </thead>
        <tbody>
          {findings.map((finding) => (
            <tr key={finding.findingId}>
              <td data-label={t("agentRuntime.supervision.finding")}>
                <code>{shortId(finding.findingId)}</code>
                <span className="agent-runtime-note">
                  {t("agentRuntime.supervision.supervisorSession", {
                    session: shortId(finding.supervisorSessionId),
                  })}
                </span>
              </td>
              <td data-label={t("agentRuntime.supervision.trigger")}>
                {finding.trigger}
                <span className="agent-runtime-note">{finding.category}</span>
              </td>
              <td data-label={t("agentRuntime.supervision.severity")}>
                <Badge
                  tone={
                    finding.severity === "HIGH" ||
                    finding.severity === "CRITICAL"
                      ? "danger"
                      : "attention"
                  }
                >
                  {finding.severity}
                </Badge>
              </td>
              <td data-label={t("agentRuntime.supervision.summary")}>
                {finding.summary}
              </td>
              <td data-label={t("agentRuntime.supervision.confidence")}>
                {finding.confidence}
              </td>
              <td data-label={t("agentRuntime.supervision.policyRevision")}>
                {finding.policyRevision}
              </td>
              <td
                className="muted"
                data-label={t("agentRuntime.supervision.createdAt")}
              >
                {formatTimestamp(finding.createdAt, locale)}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Proposals({
  proposals,
  decisionTarget,
  decisionReason,
  decisionBusy,
  decisionError,
  notice,
  onRequestDecision,
  onDecisionReason,
  onConfirmDecision,
  onDismissDecision,
}: {
  proposals: AgentProposalDto[];
  decisionTarget: string | null;
  decisionReason: string;
  decisionBusy: boolean;
  decisionError: string | null;
  notice: string | null;
  onRequestDecision: (proposalId: string) => void;
  onDecisionReason: (value: string) => void;
  onConfirmDecision: () => void;
  onDismissDecision: () => void;
}) {
  const { t, locale } = useI18n();
  const target = proposals.find(
    (proposal) => proposal.proposalId === decisionTarget,
  );

  useEffect(() => {
    if (!decisionTarget) return;
    document.getElementById("agent-runtime-decision-reason")?.focus();
  }, [decisionTarget]);

  return (
    <>
      {notice && (
        <p className="ui-callout ui-callout--success" role="status">
          {notice}
        </p>
      )}
      {decisionError && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {decisionError}
        </p>
      )}
      {target && (
        <section
          className="ui-callout ui-callout--attention agent-runtime-confirm"
          aria-label={t("agentRuntime.supervision.confirmTitle")}
        >
          <h3>{t("agentRuntime.supervision.confirmTitle")}</h3>
          <p>
            {t("agentRuntime.supervision.confirmBody", {
              proposal: shortId(target.proposalId),
              decision: target.decision,
              state: target.state,
            })}
          </p>
          <p className="muted">{t("agentRuntime.supervision.ownerOnly")}</p>
          <p className="muted">{t("agentRuntime.supervision.confirmEffect")}</p>
          <Textarea
            id="agent-runtime-decision-reason"
            label={t("agentRuntime.supervision.decisionReason")}
            help={t("agentRuntime.supervision.reasonHelp")}
            value={decisionReason}
            maxLength={4096}
            rows={3}
            onChange={(event) => onDecisionReason(event.target.value)}
          />
          {decisionReason.trim() === "" && (
            <p className="muted">
              {t("agentRuntime.supervision.reasonRequired")}
            </p>
          )}
          <div className="row">
            <Button
              variant="primary"
              busy={decisionBusy}
              disabled={decisionBusy || decisionReason.trim() === ""}
              onClick={onConfirmDecision}
            >
              {decisionBusy
                ? t("agentRuntime.supervision.deciding")
                : t("agentRuntime.supervision.confirmAction")}
            </Button>
            <Button disabled={decisionBusy} onClick={onDismissDecision}>
              {t("agentRuntime.common.cancel")}
            </Button>
          </div>
        </section>
      )}
      {proposals.length === 0 ? (
        <p className="muted">{t("agentRuntime.supervision.noProposals")}</p>
      ) : (
        <div className="table-responsive">
          <table>
            <caption className="ui-visually-hidden">
              {t("agentRuntime.supervision.proposalsCaption")}
            </caption>
            <thead>
              <tr>
                <th>{t("agentRuntime.supervision.proposal")}</th>
                <th>{t("agentRuntime.supervision.decision")}</th>
                <th>{t("agentRuntime.supervision.targetRole")}</th>
                <th>{t("agentRuntime.supervision.reason")}</th>
                <th>{t("agentRuntime.supervision.risk")}</th>
                <th>{t("agentRuntime.supervision.owner")}</th>
                <th>{t("agentRuntime.supervision.state")}</th>
                <th>{t("agentRuntime.supervision.expiresAt")}</th>
                <th>{t("agentRuntime.supervision.actions")}</th>
              </tr>
            </thead>
            <tbody>
              {proposals.map((proposal) => {
                const decidable = DECIDABLE_PROPOSAL_STATES.has(
                  proposal.state.toUpperCase(),
                );
                return (
                  <tr key={proposal.proposalId}>
                    <td data-label={t("agentRuntime.supervision.proposal")}>
                      <code>{shortId(proposal.proposalId)}</code>
                      <span className="agent-runtime-note">
                        {t("agentRuntime.supervision.findingRef", {
                          id: shortId(proposal.findingId),
                        })}
                      </span>
                    </td>
                    <td data-label={t("agentRuntime.supervision.decision")}>
                      <Badge tone="accent">{proposal.decision}</Badge>
                    </td>
                    <td data-label={t("agentRuntime.supervision.targetRole")}>
                      {proposal.targetRole}
                    </td>
                    <td data-label={t("agentRuntime.supervision.reason")}>
                      {proposal.reason}
                    </td>
                    <td data-label={t("agentRuntime.supervision.risk")}>
                      {proposal.risk}
                    </td>
                    <td data-label={t("agentRuntime.supervision.owner")}>
                      <Badge
                        tone={proposal.requiresOwner ? "attention" : "info"}
                      >
                        {proposal.requiresOwner
                          ? t("agentRuntime.supervision.ownerRequired")
                          : t("agentRuntime.supervision.corePermitted")}
                      </Badge>
                    </td>
                    <td data-label={t("agentRuntime.supervision.state")}>
                      <StatusBadge status={proposal.state} />
                    </td>
                    <td
                      className="muted"
                      data-label={t("agentRuntime.supervision.expiresAt")}
                    >
                      {formatTimestamp(proposal.expiresAt, locale)}
                    </td>
                    <td data-label={t("agentRuntime.supervision.actions")}>
                      {decidable ? (
                        <Button
                          size="sm"
                          disabled={decisionBusy}
                          onClick={() => onRequestDecision(proposal.proposalId)}
                        >
                          {t("agentRuntime.supervision.decide")}
                        </Button>
                      ) : (
                        <span className="agent-runtime-note">
                          {t("agentRuntime.supervision.noAction", {
                            state: proposal.state,
                          })}
                        </span>
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}

function Decisions({ decisions }: { decisions: AgentDecisionDto[] }) {
  const { t, locale } = useI18n();
  if (decisions.length === 0) {
    return <p className="muted">{t("agentRuntime.supervision.noDecisions")}</p>;
  }
  return (
    <div className="table-responsive">
      <table>
        <caption className="ui-visually-hidden">
          {t("agentRuntime.supervision.decisionsCaption")}
        </caption>
        <thead>
          <tr>
            <th>{t("agentRuntime.supervision.decision")}</th>
            <th>{t("agentRuntime.supervision.proposal")}</th>
            <th>{t("agentRuntime.supervision.disposition")}</th>
            <th>{t("agentRuntime.supervision.appliedTransition")}</th>
            <th>{t("agentRuntime.supervision.actor")}</th>
            <th>{t("agentRuntime.supervision.reason")}</th>
            <th>{t("agentRuntime.supervision.createdAt")}</th>
          </tr>
        </thead>
        <tbody>
          {decisions.map((decision) => (
            <tr key={decision.decisionId}>
              <td data-label={t("agentRuntime.supervision.decision")}>
                <code>{shortId(decision.decisionId)}</code>
                <span className="agent-runtime-note">
                  {t("agentRuntime.supervision.policyRevision")}:{" "}
                  {decision.policyRevision}
                </span>
              </td>
              <td data-label={t("agentRuntime.supervision.proposal")}>
                <code>{shortId(decision.proposalId)}</code>
              </td>
              <td data-label={t("agentRuntime.supervision.disposition")}>
                <StatusBadge status={decision.disposition} />
              </td>
              <td data-label={t("agentRuntime.supervision.appliedTransition")}>
                {decision.appliedTransition}
              </td>
              <td data-label={t("agentRuntime.supervision.actor")}>
                {decision.actor}
              </td>
              <td data-label={t("agentRuntime.supervision.reason")}>
                {decision.reason}
              </td>
              <td
                className="muted"
                data-label={t("agentRuntime.supervision.createdAt")}
              >
                {formatTimestamp(decision.createdAt, locale)}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function AgentRuntimeSupervision({
  supervision,
  sectionError,
  ...actions
}: {
  supervision: AgentSupervisionDto;
  sectionError: string | null;
  decisionTarget: string | null;
  decisionReason: string;
  decisionBusy: boolean;
  decisionError: string | null;
  notice: string | null;
  onRequestDecision: (proposalId: string) => void;
  onDecisionReason: (value: string) => void;
  onConfirmDecision: () => void;
  onDismissDecision: () => void;
}) {
  const { t } = useI18n();
  const empty =
    supervision.findings.length === 0 &&
    supervision.proposals.length === 0 &&
    supervision.decisions.length === 0;
  return (
    <Panel>
      <div className="section-heading">
        <h2>{t("agentRuntime.supervision.title")}</h2>
        <span className="muted">{t("agentRuntime.supervision.hint")}</span>
      </div>
      {sectionError && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {sectionError}
        </p>
      )}
      {empty ? (
        <EmptyState
          title={t("agentRuntime.supervision.emptyTitle")}
          description={t("agentRuntime.supervision.emptyDescription")}
        />
      ) : (
        <>
          <h3>
            {t("agentRuntime.supervision.findings", {
              count: supervision.findings.length,
            })}
          </h3>
          <Findings findings={supervision.findings} />
          <h3>
            {t("agentRuntime.supervision.proposals", {
              count: supervision.proposals.length,
            })}
          </h3>
          <Proposals proposals={supervision.proposals} {...actions} />
          <h3>
            {t("agentRuntime.supervision.decisions", {
              count: supervision.decisions.length,
            })}
          </h3>
          <Decisions decisions={supervision.decisions} />
        </>
      )}
    </Panel>
  );
}
